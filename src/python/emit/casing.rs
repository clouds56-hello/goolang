//! CPython 3.12 and 3.13 predate Unicode 16.0. Use the same pinned tables
//! as the constant evaluator for those targets. CPython 3.14 can use its
//! own string methods. Byte sequences use native ASCII operations throughout.

use super::*;
use goo_runtime::casing::{CASED, IGNORABLE, LOWER, Mapping, UPPER};
use std::fmt::Write;

const UPPER_TABLE: &str = "$upper_table";
const LOWER_TABLE: &str = "$lower_table";
const SIGMA: &str = "$final_sigma";

impl Builder {
  pub(in crate::python) fn link_case_tables(&mut self, caller: &Self) -> Result<()> {
    for (name, mapping) in [(UPPER_TABLE, &UPPER), (LOWER_TABLE, &LOWER)] {
      if caller.names.contains_key(name) && !self.names.contains_key(name) {
        self.case_table(name, mapping);
      }
    }
    if caller.names.contains_key(SIGMA) && !self.names.contains_key(SIGMA) {
      self.define(SIGMA, final_sigma(self.asm.version)?);
    }
    Ok(())
  }

  fn case_table(&mut self, name: &str, mapping: &Mapping) {
    // Two parallel strings encode all one-to-one mappings compactly.
    let (source, target): (String, String) = mapping.simple().unzip();
    self.callable(|m| {
      m.load_name("$str");
      m.attr("maketrans");
    });
    self.text(&source);
    self.text(&target);
    self.asm.op(Call, 2);
    self.store_name(name);

    self.callable(|m| {
      m.load_name(name);
      m.attr("update");
    });
    for &(ch, replacement) in mapping.expansions {
      self.int(i64::from(ch as u32));
      self.text(replacement);
      self.asm.op(BuildTuple, 2);
    }
    self.asm.op(BuildTuple, mapping.expansions.len() as u32);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
  }

  pub(super) fn unicode_case(&mut self, source: Reg, upper: bool) {
    self.callable(|f| {
      if upper {
        f.load(source);
      } else {
        f.global(SIGMA, true);
        f.load(source);
        f.asm.op(Call, 1);
      }
      f.attr("translate");
    });
    self.global(if upper { UPPER_TABLE } else { LOWER_TABLE }, false);
    self.asm.op(Call, 1);
  }
}

// Build disjoint classes from Unicode 16.0 data. Escape every ASCII code
// point so punctuation never acquires a special meaning inside a class.
pub(super) fn class(ranges: &[(char, char)]) -> String {
  fn append(out: &mut String, ch: char) {
    if ch.is_ascii() {
      write!(out, "\\x{:02x}", ch as u32).unwrap();
    } else {
      out.push(ch);
    }
  }

  let mut out = String::from("[");
  for &(first, last) in ranges {
    append(&mut out, first);
    if first != last {
      out.push('-');
      append(&mut out, last);
    }
  }
  out.push(']');
  out
}

fn final_sigma(version: Version) -> Result<Code> {
  let mut f = Builder::new(version, SIGMA, 1, 1, false);
  let unchanged = f.asm.label();
  f.callable(|f| {
    f.load(0);
    f.attr("__contains__");
  });
  f.text("Σ");
  f.asm.op(Call, 1);
  f.asm.jump(PopJumpIfFalse, unchanged);

  // Only import the standard library matcher when the string contains Σ.
  // A final sigma cannot be the cased prefix of another final sigma.
  // Each run of ignorable characters is scanned at most once per side.
  let cased = class(CASED);
  let ignore = class(IGNORABLE);
  f.callable(|f| {
    f.int(0);
    f.literal(Literal::None);
    let re = f.name("re");
    f.asm.op(ImportName, re);
    f.attr("sub");
  });
  f.text(&format!("({cased}{ignore}*)Σ(?!{ignore}*{cased})"));
  f.text(r"\g<1>ς");
  f.load(0);
  f.asm.op(Call, 3);
  f.asm.op(ReturnValue, 0);
  f.asm.mark(unchanged);
  f.load(0);
  f.asm.op(ReturnValue, 0);
  f.finish()
}
