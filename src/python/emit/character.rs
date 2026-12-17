//! Compile only the character classes used in the program. Earlier
//! interpreters need Unicode 16 tables. A contiguous view can be
//! matched as a byte buffer without making a snapshot on any version.

use super::*;
use goo_runtime::{
  Operation,
  character::{CharacterTest, TESTS, cased_ranges, identifier_continuations},
};

fn matcher(test: CharacterTest, unicode: bool) -> String {
  let kind = if unicode { "str" } else { "view" };
  format!("$match_{kind}_{}", test.name)
}

fn pattern(test: CharacterTest, unicode: bool) -> String {
  let accepted = casing::class(&test.ranges(unicode));
  if test.op == Operation::IsIdentifier {
    let rest = casing::class(&identifier_continuations());
    return format!("{accepted}{rest}*+");
  }
  if !test.tests_case() {
    let quantifier = if test.accepts_empty() { '*' } else { '+' };
    return format!("{accepted}{quantifier}");
  }

  // Each cased run must end at an uncased element or the end of input.
  // The sets are disjoint, so possessive repetitions avoid retaining
  // backtracking positions even for many short words.
  let mut uncased = casing::class(&cased_ranges(unicode));
  uncased.insert(1, '^');
  let word = if test.op == Operation::IsTitle {
    let lower = Operation::IsLower.character_test().unwrap();
    format!("{accepted}{}*+", casing::class(&lower.ranges(unicode)))
  } else {
    format!("{accepted}++")
  };
  format!(r"{uncased}*+(?:{word}(?:{uncased}++|\Z))++")
}

impl Builder {
  pub(super) fn regex_function(&mut self, name: &str) {
    self.callable(|m| {
      m.int(0);
      m.literal(Literal::None);
      let re = m.name("re");
      m.asm.op(ImportName, re);
      m.attr(name);
    });
  }

  pub(super) fn compile_pattern(&mut self, pattern: Literal) {
    self.regex_function("compile");
    self.literal(pattern);
    self.asm.op(Call, 1);
  }

  pub(in crate::python) fn link_character_tests(&mut self, caller: &Self) {
    if !caller.names.keys().any(|key| key.starts_with("$match_")) {
      return;
    }
    for &test in TESTS {
      for unicode in [false, true] {
        let name = matcher(test, unicode);
        if !caller.names.contains_key(&name) || self.names.contains_key(&name) {
          continue;
        }
        let pattern = pattern(test, unicode);
        self.compile_pattern(if unicode {
          Literal::Text(pattern)
        } else {
          Literal::Bytes(pattern.into_bytes())
        });
        self.attr("fullmatch");
        self.store_name(&name);
      }
    }
  }

  pub(super) fn character_test(&mut self, test: CharacterTest, source: TextSource, value: Reg) {
    let unicode = source == TextSource::Str;
    if source == TextSource::View
      || (unicode && test.needs_table() && self.asm.version != Version::Py314)
    {
      self.global("$bool", true);
      self.global(&matcher(test, unicode), true);
      self.load(value);
      self.asm.op(Call, 1);
      self.asm.op(Call, 1);
    } else {
      self.callable(|f| {
        f.load(value);
        f.attr(test.name);
      });
      self.asm.op(Call, 0);
    }
  }
}
