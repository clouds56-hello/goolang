use std::fmt;
use unicode_width::UnicodeWidthStr;

/// Byte offsets into the original UTF-8 source, with an exclusive end.
#[derive(serde::Serialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
  pub file: usize,
  pub start: usize,
  pub end: usize,
  /// The lexical context of a template occurrence. Zero denotes source.
  /// Location and artifact identity are independent of expansion order.
  #[serde(skip)]
  pub expansion: u32,
}

impl Span {
  pub fn through(self, last: Self) -> Self {
    Self {
      file: self.file,
      start: self.start,
      end: last.end,
      expansion: self.expansion,
    }
  }

  pub fn at<T>(self, value: T) -> Spanned<T> {
    Spanned { value, span: self }
  }

  pub(crate) fn location(&self, source: &str) -> (usize, usize) {
    let before = &source[..self.start];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
    (line, column)
  }

  pub(crate) fn error(self, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
      span: self,
      message: message.into(),
      help: None,
      previous: None,
      expansions: Vec::new(),
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spanned<T> {
  pub value: T,
  pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
  pub span: Span,
  pub message: String,
  pub help: Option<String>,
  pub previous: Option<Box<Span>>,
  /// Macro names as written, from the innermost invocation to its caller.
  pub expansions: Vec<Spanned<String>>,
}

impl Diagnostic {
  pub(crate) fn previous(mut self, span: Span) -> Self {
    self.previous = Some(Box::new(span));
    self
  }

  pub(crate) fn help(mut self, hint: impl Into<String>) -> Self {
    self.help = Some(hint.into());
    self
  }

  pub fn render(&self, filename: &str, source: &str) -> String {
    let before = &source[..self.span.start];
    let (line, column) = self.span.location(source);
    let prefix = before.rsplit('\n').next().unwrap();
    let rest = &source[self.span.start..];
    let tail = rest.split('\n').next().unwrap().trim_end_matches('\r');
    let width = source[self.span.start..self.span.end]
      .split('\n')
      .next()
      .unwrap()
      .width()
      .max(1);
    let pad = prefix
      .split('\t')
      .map(|part| " ".repeat(part.width()))
      .collect::<Vec<_>>()
      .join("\t");
    let gutter = " ".repeat(line.to_string().len());
    let mut result = format!(
      "error: {}\n{gutter} --> {filename}:{line}:{column}\n{gutter} |\n{line} | {prefix}{tail}\n{gutter} | {pad}{}",
      self.message,
      "^".repeat(width)
    );
    if let Some(help) = &self.help {
      result.push_str(&format!("\n{gutter} = help: {help}"));
    }
    result
  }
}

impl fmt::Display for Diagnostic {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.message.fmt(f)
  }
}

impl std::error::Error for Diagnostic {}
