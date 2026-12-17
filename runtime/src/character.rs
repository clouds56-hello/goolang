//! Character predicates for Goolang text and binary values. Text uses
//! Unicode 16.0. Binary tests examine ASCII octets directly.

pub(crate) mod flags;
use crate::{
  Kind,
  Operation::{self, *},
};
use flags::*;

#[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
const CHANGES: &[u32] = include!(concat!(env!("OUT_DIR"), "/properties.rs"));

#[cfg_attr(not(target_arch = "wasm32"), derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharacterTest {
  pub op: Operation,
  pub name: &'static str,
  mask: u16,
}

const fn test(op: Operation, name: &'static str, mask: u16) -> CharacterTest {
  CharacterTest { op, name, mask }
}

pub const TESTS: &[CharacterTest] = &[
  test(IsAscii, "isascii", 0),
  test(IsSpace, "isspace", 0),
  test(IsAlpha, "isalpha", LETTER),
  test(IsAlnum, "isalnum", LETTER | NUMERIC),
  test(IsDecimal, "isdecimal", DECIMAL),
  test(IsDigit, "isdigit", DIGIT),
  test(IsNumeric, "isnumeric", NUMERIC),
  test(IsPrintable, "isprintable", PRINTABLE),
  test(IsLower, "islower", LOWERCASE),
  test(IsUpper, "isupper", UPPERCASE),
  test(IsTitle, "istitle", UPPERCASE | TITLECASE),
  test(IsIdentifier, "isidentifier", IDENT_START),
];

impl Operation {
  pub fn character_test(self) -> Option<CharacterTest> {
    TESTS.iter().find(|test| test.op == self).copied()
  }
}

pub(crate) fn whitespace(ch: char, unicode: bool) -> bool {
  if unicode {
    ch.is_whitespace() || matches!(ch, '\u{1c}'..='\u{1f}')
  } else {
    matches!(ch, '\t'..='\r' | ' ')
  }
}

impl CharacterTest {
  pub fn accepts(self, kind: Kind) -> bool {
    kind == Kind::Str
      || (kind == Kind::Bytes
        && !matches!(self.op, IsPrintable | IsDecimal | IsNumeric | IsIdentifier))
  }

  pub fn accepts_empty(self) -> bool {
    matches!(self.op, IsAscii | IsPrintable)
  }

  pub fn needs_table(self) -> bool {
    self.mask != 0
  }

  fn ascii(self, b: u8) -> bool {
    match self.op {
      IsAscii => b.is_ascii(),
      IsSpace => whitespace(char::from(b), false),
      IsAlpha => b.is_ascii_alphabetic(),
      IsAlnum => b.is_ascii_alphanumeric(),
      IsDigit | IsDecimal | IsNumeric => b.is_ascii_digit(),
      IsPrintable => matches!(b, b' '..=b'~'),
      IsLower | IsUpper | IsTitle => ascii_case(b) & self.mask != 0,
      _ => unreachable!(),
    }
  }

  pub fn tests_case(self) -> bool {
    matches!(self.op, IsLower | IsUpper | IsTitle)
  }

  pub(crate) fn scan(self) -> Scan {
    Scan {
      test: self,
      seen: false,
      previous_cased: false,
    }
  }

  pub(crate) fn binary(self, bytes: &[u8]) -> bool {
    let mut scan = self.scan();
    scan.binary(bytes) && scan.finish()
  }

  pub(crate) fn text(self, text: &str) -> bool {
    let mut scan = self.scan();
    scan.text(text) && scan.finish()
  }

  /// Intervals for CPython's string and byte matchers. For title
  /// checks this gives the valid first element of a cased run.
  #[cfg(not(target_arch = "wasm32"))]
  pub fn ranges(self, unicode: bool) -> Vec<(char, char)> {
    if unicode {
      debug_assert!(self.needs_table());
      ranges(self.mask)
    } else {
      debug_assert!(self.accepts(Kind::Bytes));
      intervals((0..=128).map(|b| (u32::from(b), self.ascii(b))))
    }
  }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn cased_ranges(unicode: bool) -> Vec<(char, char)> {
  if unicode {
    ranges(CASED)
  } else {
    vec![('A', 'Z'), ('a', 'z')]
  }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn identifier_continuations() -> Vec<(char, char)> {
  ranges(IDENT_CONTINUE)
}

#[cfg(not(target_arch = "wasm32"))]
fn ranges(mask: u16) -> Vec<(char, char)> {
  intervals(
    CHANGES
      .iter()
      .map(|&word| (word >> FLAG_BITS, word as u16 & mask != 0)),
  )
}

#[cfg(not(target_arch = "wasm32"))]
fn intervals(changes: impl Iterator<Item = (u32, bool)>) -> Vec<(char, char)> {
  let mut result = Vec::new();
  let mut start = None;
  for (point, accepted) in changes {
    if accepted {
      start.get_or_insert_with(|| char::from_u32(point).unwrap());
    } else if let Some(first) = start.take() {
      result.push((first, char::from_u32(point - 1).unwrap()));
    }
  }
  debug_assert!(start.is_none());
  result
}

/// Keep the position and previous element's case across Wasm blocks.
/// The start of each new call resets both flags, including on a view.
pub(crate) struct Scan {
  test: CharacterTest,
  seen: bool,
  previous_cased: bool,
}

impl Scan {
  pub(crate) fn finish(self) -> bool {
    self.seen || self.test.accepts_empty()
  }

  pub(crate) fn binary(&mut self, bytes: &[u8]) -> bool {
    if self.test.tests_case() {
      return bytes.iter().all(|&b| self.check_case(ascii_case(b)));
    }
    self.seen |= !bytes.is_empty();
    bytes.iter().all(|&b| self.test.ascii(b))
  }

  pub(crate) fn text(&mut self, text: &str) -> bool {
    if self.test.tests_case() {
      return text.chars().all(|ch| self.check_case(case(ch)));
    }
    if self.test.op == IsIdentifier {
      return text.chars().all(|ch| {
        let first = !self.seen;
        self.seen = true;
        if ch.is_ascii() {
          ch == '_' || ch.is_ascii_alphabetic() || (!first && ch.is_ascii_digit())
        } else {
          let mask = if first { IDENT_START } else { IDENT_CONTINUE };
          properties(ch) & mask != 0
        }
      });
    }
    self.seen |= !text.is_empty();
    match self.test.op {
      IsAscii => text.is_ascii(),
      IsSpace => text.chars().all(|ch| whitespace(ch, true)),
      _ => text.chars().all(|ch| {
        if ch.is_ascii() {
          self.test.ascii(ch as u8)
        } else {
          properties(ch) & self.test.mask != 0
        }
      }),
    }
  }

  fn check_case(&mut self, current: u16) -> bool {
    if current == 0 {
      self.previous_cased = false;
      return true;
    }
    self.seen = true;
    let required = if self.test.op == IsTitle && self.previous_cased {
      LOWERCASE
    } else {
      self.test.mask
    };
    self.previous_cased = true;
    current & required != 0
  }
}

pub(crate) fn ascii_case(b: u8) -> u16 {
  match b {
    b'a'..=b'z' => LOWERCASE,
    b'A'..=b'Z' => UPPERCASE,
    _ => 0,
  }
}

pub(crate) fn case(ch: char) -> u16 {
  if ch.is_ascii() {
    ascii_case(ch as u8)
  } else {
    properties(ch) & CASED
  }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
fn properties(ch: char) -> u16 {
  // Each change records a start point in the high bits and properties
  // in the low bits. There is always an entry at U+0000.
  let end = CHANGES.partition_point(|&word| word >> FLAG_BITS <= ch as u32);
  CHANGES[end - 1] as u16 & ((1 << FLAG_BITS) - 1)
}

#[cfg(all(target_arch = "wasm32", not(feature = "unicode")))]
fn properties(_: char) -> u16 {
  unreachable!("Unicode properties require the Unicode runtime")
}

pub(crate) fn convert_ascii(bytes: &mut [u8], op: Operation) {
  match op {
    Upper => bytes.make_ascii_uppercase(),
    Lower | CaseFold => bytes.make_ascii_lowercase(),
    Capitalize => {
      if let Some((first, rest)) = bytes.split_first_mut() {
        first.make_ascii_uppercase();
        rest.make_ascii_lowercase();
      }
    }
    Title => {
      let mut previous_cased = false;
      for b in bytes {
        if previous_cased {
          b.make_ascii_lowercase();
        } else {
          b.make_ascii_uppercase();
        }
        previous_cased = b.is_ascii_alphabetic();
      }
    }
    SwapCase => {
      for b in bytes {
        if b.is_ascii_lowercase() {
          b.make_ascii_uppercase();
        } else {
          b.make_ascii_lowercase();
        }
      }
    }
    _ => unreachable!(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::TextSource::{Bytes, Str, View};

  #[test]
  fn character_codes_preserve_the_test_and_buffer_layout() {
    for &test in TESTS {
      for source in [Bytes, View, Str] {
        let decoded = CharacterTest::from_code(test.encode(source));
        let valid = source == Str || test.accepts(Kind::Bytes);
        assert_eq!(decoded, valid.then_some((test, source)));
      }
    }
  }

  #[test]
  fn identifier_positions_agree_with_the_unicode_16_reference() {
    // FNV-1a of CPython 3.14's ch.isidentifier() and
    // ("a" + ch).isidentifier() for each Unicode scalar in order.
    let test = IsIdentifier.character_test().unwrap();
    let mut hashes = [0xcbf2_9ce4_8422_2325u64; 2];
    for ch in '\0'..=char::MAX {
      let mut buf = [0; 4];
      let text = ch.encode_utf8(&mut buf);
      let mut scan = test.scan();
      assert!(scan.text("a"));
      for (hash, accepted) in hashes.iter_mut().zip([test.text(text), scan.text(text)]) {
        *hash = (*hash ^ u64::from(accepted)).wrapping_mul(0x100_0000_01b3);
      }
    }
    assert_eq!(hashes, [0x84cf_0f4b_ff11_6a36, 0xde8f_4076_19d5_4821]);
  }

  #[test]
  fn every_scalar_matches_the_unicode_16_reference() {
    // FNV-1a for the two groups of CPython 3.14 results in fixture
    // bit order, from U+0000 through U+10FFFF with surrogates skipped.
    let mut hashes = [0xcbf2_9ce4_8422_2325u64; 2];
    for c in '\0'..=char::MAX {
      let mut buf = [0; 4];
      let text = c.encode_utf8(&mut buf);
      for (hash, tests) in hashes.iter_mut().zip([&TESTS[..8], &TESTS[8..11]]) {
        let mut bits = 0;
        for (i, test) in tests.iter().enumerate() {
          bits |= u64::from(test.text(text)) << i;
        }
        *hash = (*hash ^ bits).wrapping_mul(0x100_0000_01b3);
      }
    }
    assert_eq!(hashes, [0xee01_40ef_ceab_a9db, 0xadb9_e413_86ff_ca36]);
  }
}
