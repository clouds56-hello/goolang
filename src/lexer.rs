use crate::{Diagnostic, Span, Spanned};
use goo_runtime::Scalar;
use unicode_ident::{is_xid_continue, is_xid_start};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token<'s> {
  Text(&'s str),
  Int(i64),
  Literal(Scalar),
  Str(String),
  FormatStart,
  FormatSpec(String),
  FormatEnd,
  End,
}

impl<'s> Token<'s> {
  pub fn text(&self) -> &'s str {
    match self {
      Self::Text(s) => s,
      _ => "",
    }
  }
}

pub(crate) fn lex(source: &str, file: usize) -> Result<Vec<Spanned<Token<'_>>>, Diagnostic> {
  let mut lexer = Lexer {
    source,
    offset: 0,
    file,
  };
  let mut tokens: Vec<Spanned<Token<'_>>> = Vec::new();
  // A field suspends the enclosing literal. Lex its expression with the
  // ordinary rules, so braces in comments and nested strings are inert.
  let mut fields = Vec::<Field>::new();
  while let Some(ch) = lexer.peek() {
    let start = lexer.offset;
    let token = match ch {
      c if c.is_whitespace() => {
        lexer.bump();
        continue;
      }
      '/' if lexer.consume("//") => {
        while lexer.peek().is_some_and(|ch| ch != '\n') {
          lexer.bump();
        }
        continue;
      }
      '/' if lexer.consume("/*") => {
        let mut depth = 1;
        while depth > 0 {
          if lexer.consume("/*") {
            depth += 1;
          } else if lexer.consume("*/") {
            depth -= 1;
          } else if lexer.bump().is_none() {
            return Err(lexer.from(start).error("unterminated block comment"));
          }
        }
        continue;
      }
      'f' if lexer.consume("f\"") => {
        tokens.push(lexer.from(start).at(Token::FormatStart));
        fields.extend(lexer.format_part(start, &mut tokens)?);
        continue;
      }
      '}' if fields.last().is_some_and(|f| f.depth == 0) => {
        lexer.bump();
        tokens.push(lexer.from(start).at(Token::Text("}")));
        let field = fields.pop().unwrap();
        fields.extend(lexer.format_part(field.literal, &mut tokens)?);
        continue;
      }
      ':'
        if fields.last().is_some_and(Field::accepts_spec)
          && !source[start..].starts_with("::")
          && !tokens
            .last()
            .is_some_and(|t| t.value.text().starts_with('\'')) =>
      {
        lexer.bump();
        Token::FormatSpec(lexer.format_spec(start)?)
      }
      'b' if source[start..].starts_with("b\"") => {
        lexer.bump();
        let text = lexer.string(start, true, fields.last())?;
        Token::Literal(Scalar::Bytes(text.chars().map(|c| c as u8).collect()))
      }
      '"' => Token::Str(lexer.string(start, false, fields.last())?),
      '0'..='9' => {
        let field = tokens.last().is_some_and(|t| t.value.text() == ".");
        lexer.number(start, field)?
      }
      '.'
        if source
          .as_bytes()
          .get(start + 1)
          .is_some_and(u8::is_ascii_digit)
          && permits_leading_dot(tokens.last().map(|t| &t.value)) =>
      {
        lexer.number(start, false)?
      }
      c if is_ident_start(c) || c == '\'' => {
        lexer.bump();
        if c == '\'' && !lexer.peek().is_some_and(is_ident_start) {
          return Err(
            lexer
              .from(start)
              .error("expected a loop label after the apostrophe"),
          );
        }
        while lexer.peek().is_some_and(is_xid_continue) {
          lexer.bump();
        }
        Token::Text(&source[start..lexer.offset])
      }
      // A type can end immediately before a comparison or match arm.
      // Leave the two characters of == and => together in that case.
      '>' if source[start..].starts_with(">==") || source[start..].starts_with(">=>") => {
        lexer.bump();
        Token::Text(">")
      }
      '|' if lexer.consume("|>") => {
        return Err(
          lexer
            .from(start)
            .error("the pipe operator `|>` has been removed")
            .help("Use `value.f(args)` or `f(value, args)`."),
        );
      }
      // A new positional argument cannot start with an open range.
      // Read its three dots together even before a decimal digit.
      '.'
        if source[start..].starts_with("...")
          && (matches!(tokens.last().map(|t| t.value.text()), Some("(" | ","))
            || !source
              .as_bytes()
              .get(start + 3)
              .is_some_and(u8::is_ascii_digit)) =>
      {
        lexer.consume("...");
        Token::Text("...")
      }
      _ => {
        const LONG: &[&str] = &[
          "..=", "->", "=>", "::", "==", "!=", ">=", "<=", "&&", "||", "..", "+=", "-=", "**",
          "*=", "/=", "%=", "<<", ">>", "&=", "|=", "^=",
        ];
        if !LONG.iter().any(|s| lexer.consume(s)) {
          lexer.bump();
          if !"(){}[];:,.=<>+-*/%!&|^~?#@$".contains(ch) {
            return Err(
              lexer
                .from(start)
                .error(format!("unexpected character {ch:?}")),
            );
          }
        }
        Token::Text(&source[start..lexer.offset])
      }
    };
    if let Some(field) = fields.last_mut() {
      match token {
        Token::Text("{") => field.depth += 1,
        Token::Text("}") => field.depth -= 1,
        Token::Text("(" | "[") => field.groups += 1,
        Token::Text(")" | "]") => field.groups = field.groups.saturating_sub(1),
        // An if-let pattern can carry a type at the field's outer level.
        Token::Text("let") if field.outer() => field.pattern = true,
        // The parser splits >= into a closing angle and a binding
        // equals sign after an odd number of nested type arguments.
        Token::Text("=" | ">=") if field.outer() => field.pattern = false,
        _ => (),
      }
    }
    tokens.push(lexer.from(start).at(token));
  }
  if let Some(field) = fields.last() {
    return Err(field.unclosed());
  }
  tokens.push(lexer.from(source.len()).at(Token::End));
  Ok(tokens)
}

// A decimal point can start a number at the beginning of an expression.
// After a value, the same dot selects a tuple field.
fn permits_leading_dot(previous: Option<&Token<'_>>) -> bool {
  match previous {
    None => true,
    Some(Token::Text("return" | "break" | "if" | "else" | "in" | "while" | "match")) => true,
    Some(Token::Text(word)) => {
      !matches!(*word, ")" | "]" | "}" | "!" | "?")
        && !word.chars().next().is_some_and(is_ident_start)
    }
    _ => false,
  }
}

// After an integer, a trailing dot may introduce an exponent or an
// imaginary suffix. Keep ranges and method calls such as 1.e2() separate.
fn decimal_point(after: &str) -> bool {
  if !after.starts_with(is_ident_start) {
    return !after.starts_with(['.', '#']);
  }
  let suffix = if let Some(exponent) = after.strip_prefix(['e', 'E']) {
    let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    if !digits.starts_with(|c: char| c.is_ascii_digit()) {
      return false;
    }
    digits.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_')
  } else {
    after
  };
  let rest = suffix.strip_prefix(['j', 'J']).unwrap_or(suffix);
  !rest.starts_with(is_xid_continue) && !rest.trim_start().starts_with('(')
}

pub(crate) fn is_ident_start(c: char) -> bool {
  c == '_' || is_xid_start(c)
}

struct Field {
  literal: usize,
  open: Span,
  depth: usize,
  groups: usize,
  pattern: bool,
}

impl Field {
  fn outer(&self) -> bool {
    self.depth == 0 && self.groups == 0
  }

  fn accepts_spec(&self) -> bool {
    self.outer() && !self.pattern
  }

  fn unclosed(&self) -> Diagnostic {
    self
      .open
      .error("unterminated interpolation field")
      .help("Close the expression with `}` or use `{{` for a literal brace.")
  }
}

struct Lexer<'s> {
  file: usize,
  source: &'s str,
  offset: usize,
}

impl<'s> Lexer<'s> {
  fn from(&self, start: usize) -> Span {
    Span {
      file: self.file,
      start,
      end: self.offset,
      expansion: 0,
    }
  }

  fn peek(&self) -> Option<char> {
    self.source[self.offset..].chars().next()
  }

  fn bump(&mut self) -> Option<char> {
    let c = self.peek()?;
    self.offset += c.len_utf8();
    Some(c)
  }

  fn consume(&mut self, s: &str) -> bool {
    if self.source[self.offset..].starts_with(s) {
      self.offset += s.len();
      true
    } else {
      false
    }
  }

  fn digits(&mut self, start: usize, radix: u32) -> Result<(), Diagnostic> {
    let first = self.offset;
    while self.peek().is_some_and(|c| c.is_digit(radix) || c == '_') {
      self.bump();
    }
    let raw = &self.source[first..self.offset];
    if raw.is_empty() || raw.starts_with('_') || raw.ends_with('_') || raw.contains("__") {
      return Err(
        self
          .from(start)
          .error(format!("invalid base-{radix} integer or digit group"))
          .help("Use underscores only between digits."),
      );
    }
    Ok(())
  }

  fn number(&mut self, start: usize, field: bool) -> Result<Token<'s>, Diagnostic> {
    let radix = if self.consume("0x") || self.consume("0X") {
      16
    } else if self.consume("0b") || self.consume("0B") {
      2
    } else if self.consume("0o") || self.consume("0O") {
      8
    } else {
      10
    };
    let first = self.offset;
    if self.peek() != Some('.') || radix != 10 {
      self.digits(start, radix)?;
    }
    let mut decimal = false;
    if radix == 10 && !field {
      let after_dot = self.source[self.offset..].strip_prefix('.');
      if after_dot.is_some_and(decimal_point) {
        self.bump();
        decimal = true;
        if self.peek().is_some_and(|c| c.is_ascii_digit()) {
          self.digits(start, 10)?;
        }
      }
      if self.consume("e") || self.consume("E") {
        decimal = true;
        if matches!(self.peek(), Some('+' | '-')) {
          self.bump();
        }
        self.digits(start, 10)?;
      }
    }
    let raw = self.source[first..self.offset].replace('_', "");
    let imaginary = radix == 10 && (self.consume("j") || self.consume("J"));
    let explicit = !decimal && !imaginary && self.consume("n");
    if self.peek().is_some_and(is_xid_continue) {
      while self.peek().is_some_and(is_xid_continue) {
        self.bump();
      }
      return Err(self.from(start).error("invalid numeric literal or suffix"));
    }
    if imaginary || decimal {
      let value = raw
        .parse::<f64>()
        .map_err(|_| self.from(start).error("invalid float literal"))?;
      Ok(Token::Literal(if imaginary {
        Scalar::complex(0.0, value)
      } else {
        Scalar::float(value)
      }))
    } else if !explicit && let Ok(n) = i64::from_str_radix(&raw, radix) {
      Ok(Token::Int(n))
    } else {
      let n = Scalar::parse_int(&raw, radix)
        .ok_or_else(|| self.from(start).error("invalid integer literal"))?;
      Ok(Token::Literal(n))
    }
  }

  fn format_part(
    &mut self,
    literal: usize,
    tokens: &mut Vec<Spanned<Token<'s>>>,
  ) -> Result<Option<Field>, Diagnostic> {
    let start = self.offset;
    let mut value = String::new();
    loop {
      let pos = self.offset;
      match self.peek() {
        Some('{') if self.consume("{{") => value.push('{'),
        Some('}') if self.consume("}}") => value.push('}'),
        Some('"') | Some('{') => {
          if !value.is_empty() {
            tokens.push(self.from(start).at(Token::Str(value)));
          }
          if self.bump() == Some('"') {
            tokens.push(self.from(pos).at(Token::FormatEnd));
            return Ok(None);
          }
          let open = self.from(pos);
          tokens.push(open.at(Token::Text("{")));
          return Ok(Some(Field {
            literal,
            open,
            depth: 0,
            groups: 0,
            pattern: false,
          }));
        }
        Some('}') => {
          self.bump();
          return Err(
            self
              .from(pos)
              .error("unmatched `}` in interpolated string")
              .help("Use `}}` to insert a literal closing brace."),
          );
        }
        Some('\\') => {
          self.bump();
          value.push(self.escape(false)?);
        }
        Some(c) => {
          self.bump();
          value.push(c);
        }
        None => return Err(self.from(literal).error("unterminated interpolated string")),
      }
    }
  }

  // Whitespace, a leading zero and punctuation are significant here.
  // Leave the closing brace for the normal field-resumption path.
  fn format_spec(&mut self, start: usize) -> Result<String, Diagnostic> {
    let mut spec = String::new();
    loop {
      match self.peek() {
        Some('}') => return Ok(spec),
        Some('{') => {
          let open = self.offset;
          self.bump();
          return Err(
            self
              .from(open)
              .error("nested format fields are unsupported"),
          );
        }
        None | Some('"') => {
          return Err(self.from(start).error("unterminated format specification"));
        }
        Some('\\') => {
          self.bump();
          spec.push(self.escape(false)?);
        }
        Some(ch) => {
          self.bump();
          spec.push(ch);
        }
      }
    }
  }

  fn escape(&mut self, bytes: bool) -> Result<char, Diagnostic> {
    let escape = self.offset - 1;
    Ok(match self.bump() {
      Some('\\') => '\\',
      Some('"') => '"',
      Some('n') => '\n',
      Some('t') => '\t',
      Some('r') => '\r',
      Some('0') => '\0',
      Some('\'') => '\'',
      Some('x') => {
        let mut n = 0;
        for _ in 0..2 {
          let Some(d) = self.bump().and_then(|c| c.to_digit(16)) else {
            return Err(
              self
                .from(escape)
                .error("expected two hexadecimal digits after \\x"),
            );
          };
          n = n * 16 + d;
        }
        char::from(n as u8)
      }
      Some('u') if !bytes && self.consume("{") => {
        let digits = self.offset;
        while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
          self.bump();
        }
        let raw = &self.source[digits..self.offset];
        let scalar = u32::from_str_radix(raw, 16).ok().and_then(char::from_u32);
        let Some(scalar) = scalar.filter(|_| raw.len() <= 6 && self.consume("}")) else {
          return Err(self.from(escape).error("invalid Unicode scalar escape"));
        };
        scalar
      }
      None => return Err(self.from(escape).error("unterminated string literal")),
      _ => return Err(self.from(escape).error("invalid string escape")),
    })
  }

  fn string(
    &mut self,
    start: usize,
    bytes: bool,
    field: Option<&Field>,
  ) -> Result<String, Diagnostic> {
    self.bump();
    let mut value = String::new();
    while let Some(c) = self.bump() {
      match c {
        '"' => return Ok(value),
        '\\' => {
          value.push(self.escape(bytes)?);
        }
        _ if bytes && !c.is_ascii() => {
          return Err(
            self
              .from(start)
              .error("byte literals require ASCII characters")
              .help("Use \\xHH for an octet or encode a Unicode string with .encode()."),
          );
        }
        _ => value.push(c),
      }
    }
    Err(match field {
      Some(field) => field.unclosed(),
      None => self.from(start).error("unterminated string literal"),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn specifications_start_only_at_a_complete_field_boundary() {
    let source = r#"f"{pair(item: Foo::new({ "a": 1 }), f: (x: i32) => x):0>5}
      {if let n: i32 = x { n } else { 0 }:+04d}
      {'outer: loop { break 'outer 42; }:#06x}
      {f"{n: 5}":\u{1f319}^8}""#;
    let specs: Vec<_> = lex(source, 0)
      .unwrap()
      .into_iter()
      .filter_map(|t| match t.value {
        Token::FormatSpec(spec) => Some(spec),
        _ => None,
      })
      .collect();
    assert_eq!(specs, ["0>5", "+04d", "#06x", " 5", "🌙^8"]);
  }

  #[test]
  fn unicode_comments_and_numbers() {
    let tokens = lex(
      "/* /* nested */ ok */ 0xFF 0b10 0o7 1_000 // ->\n 谁 @ 值 | \"🌟\\u{1F600}\"",
      0,
    )
    .unwrap();
    let values: Vec<_> = tokens.into_iter().map(|t| t.value).collect();
    assert_eq!(
      values,
      [
        Token::Int(255),
        Token::Int(2),
        Token::Int(7),
        Token::Int(1000),
        Token::Text("谁"),
        Token::Text("@"),
        Token::Text("值"),
        Token::Text("|"),
        Token::Str("🌟😀".into()),
        Token::End
      ]
    );
  }

  #[test]
  fn removed_pipe_only_fails_in_expressions() {
    let source = r#"f"{values |> sum}""#;
    let diagnostic = lex(source, 0).unwrap_err();
    assert!(diagnostic.message.contains("`|>` has been removed"));
    let rendered = diagnostic.render("demo.goo", source);
    assert!(rendered.contains("demo.goo:1:11"), "{rendered}");
    assert!(rendered.contains("value.f(args)"), "{rendered}");
    lex(r#""|>" /* |> */ f"{x:|>10}" // |>"#, 0).unwrap();
  }

  #[test]
  fn malformed_tokens_are_diagnostics() {
    for bad in [
      "/*",
      "\"hi",
      "\"\\z\"",
      "\"\\u{d800}\"",
      "0x",
      "0b2",
      "12k",
      "3__0",
      "4_",
      "\\",
    ] {
      assert!(lex(bad, 0).is_err(), "{bad}");
    }
  }
}
