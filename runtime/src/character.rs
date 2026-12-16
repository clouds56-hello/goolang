//! Character predicates for Goolang text and binary values. Text uses
//! Unicode 16.0. The five binary tests examine ASCII octets directly.

mod flags;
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
  mask: u8,
}

const fn test(op: Operation, name: &'static str, mask: u8) -> CharacterTest {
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
      || (kind == Kind::Bytes && !matches!(self.op, IsPrintable | IsDecimal | IsNumeric))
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
      _ => unreachable!(),
    }
  }

  pub(crate) fn binary(self, bytes: &[u8]) -> bool {
    (self.accepts_empty() || !bytes.is_empty()) && bytes.iter().all(|&b| self.ascii(b))
  }

  pub(crate) fn text(self, text: &str) -> bool {
    if self.op == IsAscii {
      return text.is_ascii();
    }
    if text.is_empty() {
      return self.accepts_empty();
    }
    if self.op == IsSpace {
      return text.chars().all(|c| whitespace(c, true));
    }
    text.chars().all(|ch| {
      if ch.is_ascii() {
        self.ascii(ch as u8)
      } else {
        self.matches(ch)
      }
    })
  }

  #[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
  fn matches(self, ch: char) -> bool {
    // Each change records a start point in the high bits and properties
    // in the low byte. There is always an entry at U+0000.
    let end = CHANGES.partition_point(|&word| word >> 8 <= ch as u32);
    CHANGES[end - 1] as u8 & self.mask != 0
  }

  #[cfg(all(target_arch = "wasm32", not(feature = "unicode")))]
  fn matches(self, _: char) -> bool {
    unreachable!("Unicode properties require the Unicode runtime")
  }

  /// Contiguous intervals for CPython's string and byte matchers.
  #[cfg(not(target_arch = "wasm32"))]
  pub fn ranges(self, unicode: bool) -> Vec<(char, char)> {
    let mut result = Vec::new();
    let mut start = None;
    let mut step = |point, accepted| {
      if accepted {
        start.get_or_insert_with(|| char::from_u32(point).unwrap());
      } else if let Some(first) = start.take() {
        result.push((first, char::from_u32(point - 1).unwrap()));
      }
    };
    if unicode {
      debug_assert!(self.needs_table());
      for &word in CHANGES {
        step(word >> 8, word as u8 & self.mask != 0);
      }
    } else {
      debug_assert!(self.accepts(Kind::Bytes));
      for byte in 0..=128 {
        step(u32::from(byte), self.ascii(byte));
      }
    }
    debug_assert!(start.is_none());
    result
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
  fn every_scalar_matches_the_unicode_16_reference() {
    // FNV-1a of the eight CPython 3.14 results packed in TESTS order,
    // from U+0000 through U+10FFFF with surrogates skipped.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for c in '\0'..=char::MAX {
      let mut buf = [0; 4];
      let text = c.encode_utf8(&mut buf);
      let mut bits = 0;
      for (i, test) in TESTS.iter().enumerate() {
        bits |= u64::from(test.text(text)) << i;
      }
      hash = (hash ^ bits).wrapping_mul(0x100_0000_01b3);
    }
    assert_eq!(hash, 0xee01_40ef_ceab_a9db);
  }
}
