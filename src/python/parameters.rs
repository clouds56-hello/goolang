//! Python parameter names shared by the wrappers and generated stubs.
use crate::ir::Function;
use std::collections::BTreeSet;

/// Hard keywords in the supported CPython releases. Soft keywords such
/// as `match` can still be ordinary parameter and import names.
pub fn is_keyword(name: &str) -> bool {
  const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
  ];
  KEYWORDS.contains(&name)
}

pub(crate) struct Parameters {
  pub names: Vec<String>,
  pub positional_only: usize,
  pub required: usize,
}

impl Parameters {
  pub fn new(function: &Function) -> Self {
    if function.parameter_labels.is_empty() {
      return Self {
        names: vec![],
        positional_only: function.params.len(),
        required: function.params.len(),
      };
    }
    Self::with_labels(function, |_| true)
  }

  // Source declarations cannot spell every label accepted through **kwargs.
  // Substitute the same collision-free name as for a discarded parameter.
  pub(super) fn with_labels(function: &Function, keep: impl Fn(&str) -> bool) -> Self {
    let labels = &function.parameter_labels;
    debug_assert!(labels.is_empty() || labels.len() == function.params.len());
    let mut positional_only = function.python_positional_only();
    let used: BTreeSet<_> = labels.iter().flatten().map(String::as_str).collect();
    let names = (0..function.params.len())
      .map(|i| {
        if let Some(Some(name)) = labels.get(i) {
          if keep(name) {
            return name.clone();
          }
          positional_only = positional_only.max(i + 1);
        }
        let mut name = format!("_arg{i}");
        while used.contains(name.as_str()) {
          name.push('_');
        }
        name
      })
      .collect();
    Self {
      names,
      positional_only,
      required: function.params.len() - function.python_defaults.len(),
    }
  }

  // CPython reads a built-in's text signature from its docstring. Only
  // generate one if the parameter names fit inspect's ASCII grammar.
  pub fn text_signature(&self, name: &str) -> Option<String> {
    if !name.is_ascii()
      || is_keyword(name)
      || self.names.iter().any(|s| !s.is_ascii() || is_keyword(s))
    {
      return None;
    }
    let mut text = format!("{name}($module");
    for (slot, label) in self.names.iter().enumerate() {
      if slot == self.positional_only {
        text.push_str(", /");
      }
      text.push_str(", ");
      text.push_str(label);
      if slot >= self.required {
        text.push_str("=...");
      }
    }
    if self.positional_only == self.names.len() {
      text.push_str(", /");
    }
    text.push_str(")\n--\n\n");
    Some(text)
  }
}
