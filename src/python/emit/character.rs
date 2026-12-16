//! Compile only the character classes used in the program. Earlier
//! interpreters need Unicode 16 tables. A contiguous view can be
//! matched as a byte buffer without making a snapshot on any version.

use super::*;
use goo_runtime::character::{CharacterTest, TESTS};

fn matcher(test: CharacterTest, unicode: bool) -> String {
  let kind = if unicode { "str" } else { "view" };
  format!("$match_{kind}_{}", test.name)
}

impl Builder {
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
        let mut pattern = casing::class(&test.ranges(unicode));
        pattern.push(if test.accepts_empty() { '*' } else { '+' });
        self.callable(|m| {
          m.int(0);
          m.literal(Literal::None);
          let re = m.name("re");
          m.asm.op(ImportName, re);
          m.attr("compile");
        });
        if unicode {
          self.text(&pattern);
        } else {
          self.literal(Literal::Bytes(pattern.into_bytes()));
        }
        self.asm.op(Call, 1);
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
