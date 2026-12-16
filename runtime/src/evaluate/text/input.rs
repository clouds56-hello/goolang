//! A bounded window in a text or binary buffer. Searches and character
//! tests can examine a view directly using its original owner.

use super::super::byte_len;
use super::load;
use crate::{TextSource, character::CharacterTest};
use std::ops::Range;

pub(super) struct Input {
  pub(super) data: u32,
  pub(super) start: usize,
  pub(super) len: usize,
  pub(super) unicode: bool,
}

impl Input {
  pub(super) fn new(ptr: u32, source: TextSource) -> Option<Self> {
    let len = byte_len(ptr)?;
    let (owner, start) = if source == TextSource::View {
      let owner = load(ptr + 4);
      let start = load(ptr + 8) as usize;
      if start > byte_len(owner)?.checked_sub(len)? {
        return None;
      }
      (owner, start)
    } else {
      (ptr, 0)
    };
    Some(Self {
      data: owner + 4,
      start,
      len,
      unicode: source == TextSource::Str,
    })
  }

  pub(super) fn address(&self) -> u32 {
    self.data + self.start as u32
  }

  // Copy aligned words. A match must lie within the requested byte
  // interval, even when the first or last word contains extra data.
  pub(super) fn read<'a>(&self, range: Range<usize>, buf: &'a mut Vec<u8>) -> &'a [u8] {
    let skip = range.start % 4;
    buf.clear();
    for pos in (range.start - skip..range.end).step_by(4) {
      buf.extend(load(self.data + pos as u32).to_le_bytes());
    }
    &buf[skip..skip + range.len()]
  }

  fn classify(&self, test: CharacterTest) -> Option<bool> {
    if self.len == 0 {
      return Some(test.accepts_empty());
    }
    let limit = self.start + self.len;
    let block = self.len.min(8192);
    let mut buffer = Vec::with_capacity(block + 6);
    let mut pos = self.start;
    while pos < limit {
      let mut end = limit.min(pos + block);
      // A block may end in the middle of a scalar. Keep the complete
      // scalar for the next block. Valid UTF-8 has at most three tails.
      if self.unicode && end < limit {
        let boundary = end;
        while super::super::byte(self.data + end as u32) & 0xc0 == 0x80 {
          end -= 1;
          if boundary - end > 3 {
            return None;
          }
        }
      }
      let bytes = self.read(pos..end, &mut buffer);
      let passes = if self.unicode {
        test.text(str::from_utf8(bytes).ok()?)
      } else {
        test.binary(bytes)
      };
      if !passes {
        return Some(false);
      }
      pos = end;
    }
    Some(true)
  }
}

pub(in crate::evaluate) fn classify(
  test: CharacterTest,
  source: TextSource,
  ptr: u32,
) -> Option<u32> {
  Input::new(ptr, source)?.classify(test).map(u32::from)
}
