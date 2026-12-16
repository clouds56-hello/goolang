//! CPython 3.12 and 3.13 predate Unicode 16.0. Use the same pinned tables
//! as the constant evaluator for those targets. CPython 3.14 can use its
//! own string methods. Byte sequences use native ASCII operations throughout.

use super::*;
use goo_runtime::{
  Operation::{self, *},
  casing::{CASED, FOLD, IGNORABLE, LOWER, Mapping, TITLE, UPPER, opposite},
  character::cased_ranges,
};
use std::fmt::Write;

const UPPER_TABLE: &str = "$upper_table";
const LOWER_TABLE: &str = "$lower_table";
const TITLE_TABLE: &str = "$title_table";
const FOLD_TABLE: &str = "$fold_table";
const SWAP_TABLE: &str = "$swap_table";
const SIGMA: &str = "$final_sigma";
const SIGMA_BLOCK: &str = "$sigma_block";
const TITLE_TEXT: &str = "$title_text";
const TITLE_BLOCK: &str = "$title_block";
const TITLE_SUB: &str = "$title_sub";
const TITLE_WORD: &str = "$title_word";

impl Builder {
  pub(in crate::python) fn link_case_tables(&mut self, caller: &Self) -> Result<()> {
    let title = caller.names.contains_key(TITLE_TEXT);
    let tables: &[(&str, &[(Operation, &Mapping)])] = &[
      (UPPER_TABLE, &[(Upper, &UPPER)]),
      (LOWER_TABLE, &[(Lower, &LOWER)]),
      (TITLE_TABLE, &[(Title, &TITLE)]),
      (FOLD_TABLE, &[(CaseFold, &FOLD)]),
      (SWAP_TABLE, &[(Lower, &LOWER), (Upper, &UPPER)]),
    ];
    for &(name, mappings) in tables {
      let needed =
        caller.names.contains_key(name) || (title && matches!(name, TITLE_TABLE | LOWER_TABLE));
      if needed && !self.names.contains_key(name) {
        self.case_table(name, mappings);
      }
    }
    if (title || caller.names.contains_key(SIGMA)) && !self.names.contains_key(SIGMA) {
      self.define(SIGMA_BLOCK, sigma_block(self.asm.version)?);
      self.define(SIGMA, final_sigma(self.asm.version)?);
    }
    if title && !self.names.contains_key(TITLE_TEXT) {
      self.define(TITLE_WORD, title_word(self.asm.version)?);
      self.define(TITLE_BLOCK, title_block(self.asm.version)?);
      self.define(TITLE_TEXT, title_text(self.asm.version)?);
      // Title boundaries use every cased scalar, including those that
      // are ignored when determining whether a sigma is final.
      self.compile_pattern(Literal::Text(format!("{}+", class(&cased_ranges(true)))));
      self.attr("sub");
      self.store_name(TITLE_SUB);
    }
    Ok(())
  }

  fn case_table(&mut self, name: &str, mappings: &[(Operation, &Mapping)]) {
    // Two parallel strings encode all one-to-one mappings compactly.
    let mut source = String::new();
    let mut target = String::new();
    let mut expansions = Vec::new();
    for &(op, mapping) in mappings {
      let keep = |ch| name != SWAP_TABLE || (ch != 'ς' && opposite(ch) == Some(op));
      for (ch, result) in mapping.simple() {
        if keep(ch) {
          source.push(ch);
          target.push(result);
        }
      }
      expansions.extend(
        mapping
          .expansions
          .iter()
          .copied()
          .filter(|&(ch, _)| keep(ch)),
      );
    }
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
    for &(ch, replacement) in &expansions {
      self.int(i64::from(ch as u32));
      self.text(replacement);
      self.asm.op(BuildTuple, 2);
    }
    self.asm.op(BuildTuple, expansions.len() as u32);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
  }

  pub(super) fn unicode_case(&mut self, source: Reg, op: Operation) {
    let table = match op {
      Upper => UPPER_TABLE,
      Lower => LOWER_TABLE,
      CaseFold => FOLD_TABLE,
      SwapCase => SWAP_TABLE,
      Capitalize => return self.capitalize(source, true),
      Title => {
        self.global(TITLE_TEXT, true);
        self.load(source);
        self.asm.op(Call, 1);
        return;
      }
      _ => unreachable!(),
    };
    self.callable(|f| {
      if matches!(op, Lower | SwapCase) {
        f.global(SIGMA, true);
        if op == SwapCase {
          // Both small sigmas uppercase to Σ and have identical case
          // properties. Coalesce them so only a contextual ς survives
          // the swap table without being converted back to a capital.
          f.callable(|f| {
            f.load(source);
            f.attr("replace");
          });
          f.text("ς");
          f.text("σ");
          f.asm.op(Call, 2);
        } else {
          f.load(source);
        }
        f.asm.op(Call, 1);
      } else {
        f.load(source);
      }
      f.attr("translate");
    });
    self.global(table, false);
    self.asm.op(Call, 1);
  }

  fn capitalize(&mut self, source: Reg, resolve_sigma: bool) {
    for first in [true, false] {
      self.callable(|f| {
        // Resolve final sigma in the original text before slicing.
        if !first && resolve_sigma {
          f.global(SIGMA, true);
          f.load(source);
          f.asm.op(Call, 1);
        } else {
          f.load(source);
        }
        f.global("$slice", true);
        f.int(1);
        if first {
          f.asm.op(Call, 1);
        } else {
          f.literal(Literal::None);
          f.asm.op(Call, 2);
        }
        f.asm.op(BinarySubscript, 0);
        f.attr("translate");
      });
      self.global(if first { TITLE_TABLE } else { LOWER_TABLE }, false);
      self.asm.op(Call, 1);
    }
    self.asm.op(BinaryOp, ADD);
  }
}

// The matcher can retain one temporary for each replacement until
// joining the result. Bound that list by doing substitutions in blocks.
// Extend each block through the end of the current run. The next block
// always begins with an element that breaks the previous context.
fn blocks(run: &[(char, char)]) -> String {
  format!("(?s).{{1,4096}}+{}*+", class(run))
}

fn title_text(version: Version) -> Result<Code> {
  let mut f = Builder::new(version, TITLE_TEXT, 1, 1, false);
  let unicode = f.asm.label();
  f.callable(|f| {
    f.load(0);
    f.attr("isascii");
  });
  f.asm.op(Call, 0);
  f.asm.jump(PopJumpIfFalse, unicode);
  f.callable(|f| {
    f.load(0);
    f.attr("title");
  });
  f.asm.op(Call, 0);
  f.asm.op(ReturnValue, 0);

  f.asm.mark(unicode);
  f.regex_function("sub");
  f.text(&blocks(&cased_ranges(true)));
  f.global(TITLE_BLOCK, false);
  f.global(SIGMA, true);
  f.load(0);
  f.asm.op(Call, 1);
  f.asm.op(Call, 3);
  f.asm.op(ReturnValue, 0);
  f.finish()
}

fn title_block(version: Version) -> Result<Code> {
  let mut f = Builder::new(version, TITLE_BLOCK, 1, 1, false);
  f.global(TITLE_SUB, true);
  f.global(TITLE_WORD, false);
  f.field(0, 0);
  f.asm.op(Call, 2);
  f.asm.op(ReturnValue, 0);
  f.finish()
}

fn title_word(version: Version) -> Result<Code> {
  let mut f = Builder::new(version, TITLE_WORD, 1, 1, false);
  f.field(0, 0);
  f.asm.op(StoreFast, 0);
  f.capitalize(0, false);
  f.asm.op(ReturnValue, 0);
  f.finish()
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

  // Ignore punctuation and combining marks with Case_Ignorable when
  // finding a boundary. Each run can contain at most one final sigma.
  f.regex_function("sub");
  f.text(&blocks(&[CASED, IGNORABLE].concat()));
  f.global(SIGMA_BLOCK, false);
  f.load(0);
  f.asm.op(Call, 3);
  f.asm.op(ReturnValue, 0);
  f.asm.mark(unchanged);
  f.load(0);
  f.asm.op(ReturnValue, 0);
  f.finish()
}

fn sigma_block(version: Version) -> Result<Code> {
  let mut f = Builder::new(version, SIGMA_BLOCK, 1, 1, false);
  // A final sigma cannot be the cased prefix of another final sigma.
  let cased = class(CASED);
  let ignore = class(IGNORABLE);
  f.regex_function("sub");
  f.text(&format!("({cased}{ignore}*)Σ(?!{ignore}*{cased})"));
  f.text(r"\g<1>ς");
  f.field(0, 0);
  f.asm.op(Call, 3);
  f.asm.op(ReturnValue, 0);
  f.finish()
}
