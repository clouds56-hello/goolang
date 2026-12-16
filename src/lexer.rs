use crate::{Diagnostic, Span, Spanned};
use unicode_ident::{is_xid_continue, is_xid_start};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token<'s> {
    Text(&'s str),
    Int(i64),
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
    let mut tokens = Vec::new();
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
            '"' => Token::Str(lexer.string(start)?),
            '0'..='9' => Token::Int(lexer.number(start)?),
            c if is_ident_start(c) => {
                lexer.bump();
                while lexer.peek().is_some_and(is_xid_continue) {
                    lexer.bump();
                }
                Token::Text(&source[start..lexer.offset])
            }
            _ => {
                const LONG: &[&str] = &[
                    "..=", "->", "=>", "::", "==", "!=", ">=", "<=", "&&", "||", "|>", "..", "+=",
                    "-=", "*=", "/=", "%=", "<<", ">>", "&=", "|=", "^=",
                ];
                if !LONG.iter().any(|s| lexer.consume(s)) {
                    lexer.bump();
                    if !"(){}[];:,.=<>+-*/%!&|^~?".contains(ch) {
                        return Err(lexer
                            .from(start)
                            .error(format!("unexpected character {ch:?}")));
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

pub(crate) fn is_ident_start(c: char) -> bool {
    c == '_' || is_xid_start(c)
}

struct Lexer<'s> {
    file: usize,
    source: &'s str,
    offset: usize,
}

impl Lexer<'_> {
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

    fn number(&mut self, start: usize) -> Result<i64, Diagnostic> {
        let radix = if self.consume("0x") {
            16
        } else if self.consume("0b") {
            2
        } else if self.consume("0o") {
            8
        } else {
            10
        };
        let first = self.offset;
        while self.peek().is_some_and(is_xid_continue) {
            self.bump();
        }
        let raw = &self.source[first..self.offset];
        let error = || {
            self.from(start)
                .error(format!("invalid base-{radix} integer"))
                .help("Use underscores only between digits.")
        };
        if raw.starts_with('_') || raw.ends_with('_') || raw.contains("__") {
            return Err(error());
        }
        i64::from_str_radix(&raw.replace('_', ""), radix).map_err(|_| error())
    }

    fn string(&mut self, start: usize) -> Result<String, Diagnostic> {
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
                        Some('u') if self.consume("{") => {
                            let digits = self.offset;
                            while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                                self.bump();
                            }
                            let raw = &self.source[digits..self.offset];
                            let scalar = u32::from_str_radix(raw, 16).ok().and_then(char::from_u32);
                            let Some(scalar) =
                                scalar.filter(|_| raw.len() <= 6 && self.consume("}"))
                            else {
                                return Err(self
                                    .from(escape)
                                    .error("invalid Unicode scalar escape"));
                            };
                            scalar
                        }
                        None => break,
                        _ => return Err(self.from(escape).error("invalid string escape")),
                    };
                    value.push(c);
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
