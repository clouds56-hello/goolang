use crate::{Diagnostic, Span, Spanned};
use goo_runtime::Scalar;
use unicode_ident::{is_xid_continue, is_xid_start};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token<'s> {
  Text(&'s str),
  Int(i64),
  Literal(Scalar),
  Str(String),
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
      'b' if source[start..].starts_with("b\"") => {
        lexer.bump();
        let text = lexer.string(start, true)?;
        Token::Literal(Scalar::Bytes(text.chars().map(|c| c as u8).collect()))
      }
      '"' => Token::Str(lexer.string(start, false)?),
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
      c if is_ident_start(c) => {
        lexer.bump();
        while lexer.peek().is_some_and(is_xid_continue) {
          lexer.bump();
        }
        Token::Text(&source[start..lexer.offset])
      }
      _ => {
        const LONG: &[&str] = &[
          "..=", "->", "=>", "::", "==", "!=", ">=", "<=", "&&", "||", "|>", "..", "+=", "-=",
          "**", "*=", "/=", "%=", "<<", ">>", "&=", "|=", "^=",
        ];
        if !LONG.iter().any(|s| lexer.consume(s)) {
          lexer.bump();
          if !"(){}[];:,.=<>+-*/%!&|^~?#".contains(ch) {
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
    tokens.push(lexer.from(start).at(token));
  }
  tokens.push(lexer.from(source.len()).at(Token::End));
  Ok(tokens)
}

// A decimal point can start a number at the beginning of an expression.
// After a value, the same dot selects a tuple field.
fn permits_leading_dot(previous: Option<&Token<'_>>) -> bool {
  match previous {
    None => true,
    Some(Token::Text("return" | "if" | "else" | "in" | "while" | "match")) => true,
    Some(Token::Text(word)) => {
      !matches!(*word, ")" | "]" | "}" | "?") && !word.chars().next().is_some_and(is_ident_start)
    }
    _ => false,
  }
}

// After an integer, a trailing dot may introduce an exponent or an
// imaginary suffix. Keep ranges and method calls such as 1.e2() separate.
fn decimal_point(after: &str) -> bool {
  if !after.starts_with(is_ident_start) {
    return !after.starts_with('.');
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

  fn string(&mut self, start: usize, bytes: bool) -> Result<String, Diagnostic> {
    self.bump();
    let mut value = String::new();
    while let Some(c) = self.bump() {
      match c {
        '"' => return Ok(value),
        '\\' => {
          let escape = self.offset - 1;
          let c = match self.bump() {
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
            None => break,
            _ => return Err(self.from(escape).error("invalid string escape")),
          };
          value.push(c);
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
    Err(self.from(start).error("unterminated string literal"))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn unicode_comments_and_numbers() {
    let tokens = lex(
      "/* /* nested */ ok */ 0xFF 0b10 0o7 1_000 // ->\n 谁 |> \"🌟\\u{1F600}\"",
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
        Token::Text("|>"),
        Token::Str("🌟😀".into()),
        Token::End
      ]
    );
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
      "@",
    ] {
      assert!(lex(bad, 0).is_err(), "{bad}");
    }
  }
}
