//! Search a window without materializing the whole receiver. Offsets
//! within a block are bytes. Public string positions count scalars.

use super::super::{byte, byte_len, read};
use super::{Text, bytes, load, memmem};
use crate::TextMethod::{self, *};
use crate::{Kind, Scalar, TextPattern};
use std::ops::Range;

struct Input {
  data: u32,
  len: usize,
  unicode: bool,
}

// A UTF-8 continuation byte begins with 10. Set the high bit
// for every other byte, marking the beginning of each scalar.
fn scalar_marks(word: u32) -> u32 {
  (!word | (word << 1)) & 0x8080_8080
}

impl Input {
  // Mask out neighbours and final padding in partial words.
  fn marked(
    &self,
    range: Range<usize>,
    mark: impl Fn(u32) -> u32,
  ) -> impl DoubleEndedIterator<Item = (usize, u32)> {
    (range.start & !3..range.end).step_by(4).map(move |pos| {
      let word = load(self.data + pos as u32);
      let mut marks = mark(word);
      if pos < range.start {
        marks &= u32::MAX << (8 * (range.start - pos));
      }
      if pos + 4 > range.end {
        marks &= u32::MAX >> (8 * (pos + 4 - range.end));
      }
      (pos, marks)
    })
  }

  fn width(&self, range: Range<usize>) -> u32 {
    if !self.unicode {
      return range.len() as u32;
    }
    self.count(range, scalar_marks)
  }

  fn count(&self, range: Range<usize>, mark: impl Fn(u32) -> u32 + Copy) -> u32 {
    let start = range.start.next_multiple_of(4);
    let end = range.end & !3;
    let partial = |part| {
      self
        .marked(part, mark)
        .map(|(_, bits)| bits.count_ones())
        .sum::<u32>()
    };
    if start >= end {
      return partial(range);
    }
    // Leave masking out of the inner loop for complete words.
    let mut n = partial(range.start..start) + partial(end..range.end);
    for pos in (start..end).step_by(4) {
      n += mark(load(self.data + pos as u32)).count_ones();
    }
    n
  }

  // A past-the-end start must remain distinct from the end itself.
  // Negative bounds can advance directly from the final word.
  fn offset(&self, start: usize, index: i32) -> Option<usize> {
    let reverse = index < 0;
    let n = index.unsigned_abs() as usize;
    if reverse && n >= self.len {
      return Some(0);
    }
    if !reverse && n > self.len - start {
      return None;
    }
    if !self.unicode || n == 0 {
      return Some(if reverse { self.len - n } else { start + n });
    }
    let mut blocks = self.marked(start..self.len, scalar_marks);
    let mut remaining = n - usize::from(reverse);
    while let Some((pos, mut marks)) = if reverse {
      blocks.next_back()
    } else {
      blocks.next()
    } {
      let count = marks.count_ones() as usize;
      if remaining < count {
        let rank = if reverse {
          count - 1 - remaining
        } else {
          remaining
        };
        for _ in 0..rank {
          marks &= marks - 1;
        }
        return Some(pos + marks.trailing_zeros() as usize / 8);
      }
      remaining -= count;
    }
    if reverse {
      Some(0)
    } else {
      (remaining == 0).then_some(self.len)
    }
  }

  // Wasm permits unaligned loads. Compare full words inside the
  // interval, then just the trailing bytes, ignoring both paddings.
  fn matches(&self, start: usize, other: u32, len: usize) -> bool {
    let data = self.data + start as u32;
    let complete = len as u32 & !3;
    (0..complete)
      .step_by(4)
      .all(|i| load(data + i) == load(other + i))
      && (complete..len as u32).all(|i| byte(data + i) == byte(other + i))
  }

  // A zero byte after XOR denotes a match. Add 127 to each low
  // seven bits to flag nonzero values without carry between bytes.
  fn octet(&self, range: Range<usize>, value: u8, method: TextMethod) -> Option<usize> {
    let pattern = u32::from_ne_bytes([value; 4]);
    let mark = |word: u32| {
      let diff = word ^ pattern;
      let low = (diff & 0x7f7f_7f7f) + 0x7f7f_7f7f;
      !(low | diff) & 0x8080_8080
    };
    if method == Count {
      return Some(self.count(range, mark) as usize);
    }
    let mut words = self.marked(range, mark);
    let matched = |&(_, marks): &(usize, u32)| marks != 0;
    if matches!(method, RIndex | RFind) {
      let (pos, marks) = words.rfind(matched)?;
      Some(pos + 3 - marks.leading_zeros() as usize / 8)
    } else {
      let (pos, marks) = words.find(matched)?;
      Some(pos + marks.trailing_zeros() as usize / 8)
    }
  }

  // Walk tiny windows directly. Limiting the entire interval bounds
  // the work even for repeated prefixes in a missing pattern.
  fn small(&self, range: Range<usize>, pat: u32, len: usize, method: TextMethod) -> Option<usize> {
    let mut positions = range.start..=range.end - len;
    let equal = |pos: &usize| self.matches(*pos, pat, len);
    match method {
      RFind | RIndex => positions.rfind(equal),
      Count => {
        let mut count = 0;
        let mut next = range.start;
        while let Some(pos) = (next..=range.end - len).find(equal) {
          count += 1;
          next = pos + len;
        }
        Some(count)
      }
      _ => positions.find(equal),
    }
  }

  // Copy aligned words. A match must lie within the requested byte
  // interval, even when the first or last word contains extra data.
  fn read<'a>(&self, range: Range<usize>, buf: &'a mut Vec<u8>) -> &'a [u8] {
    let skip = range.start % 4;
    buf.clear();
    for pos in (range.start - skip..range.end).step_by(4) {
      buf.extend(load(self.data + pos as u32).to_le_bytes());
    }
    &buf[skip..skip + range.len()]
  }

  // Consecutive blocks overlap by pattern length minus one. That
  // assigns each possible match start to exactly one block. Keeping
  // the block at least twice the pattern length gives linear progress.
  fn scan(&self, mut range: Range<usize>, pat: &[u8], method: TextMethod) -> Option<usize> {
    debug_assert!(!pat.is_empty());
    let reverse = matches!(method, RFind | RIndex);
    let block = range.len().min((64 * 1024).max(2 * pat.len()));
    let mut buf = Vec::with_capacity(block + 6);
    let mut count = 0;
    while range.len() >= pat.len() {
      let width = block.min(range.len());
      if reverse {
        let start = range.end - width;
        let bytes = self.read(start..range.end, &mut buf);
        if let Some(pos) = memmem::rfind(bytes, pat) {
          return Some(start + pos);
        }
        range.end = start + pat.len() - 1;
      } else {
        let end = range.start + width;
        let bytes = self.read(range.start..end, &mut buf);
        let mut next = end - pat.len() + 1;
        if method == Count {
          for pos in memmem::find_iter(bytes, pat) {
            count += 1;
            // Exclude starts that overlap the last accepted match.
            next = next.max(range.start + pos + pat.len());
          }
        } else if let Some(pos) = memmem::find(bytes, pat) {
          return Some(range.start + pos);
        }
        range.start = next;
      }
    }
    (method == Count).then_some(count)
  }
}

pub(super) fn evaluate(op: Text, a: u32, b: u32, first: i32, end: i32) -> Option<u32> {
  let source = Input {
    data: a + 4,
    len: byte_len(a)?,
    unicode: op.unicode,
  };
  // Check integer patterns even if no match could fit the bounds.
  let octet = match op.pattern {
    TextPattern::I32 => Some(Scalar::I32(b as i32).into_octet().ok()?),
    TextPattern::Int => Some(read(Kind::Int, b)?.into_octet().ok()?),
    _ => None,
  };
  let size = match op.pattern {
    TextPattern::Sequence => byte_len(b)?,
    TextPattern::Tuple(_) => 0,
    _ => 1,
  };
  let miss = match op.method {
    Find | RFind => Some(u32::MAX),
    Index | RIndex => None,
    _ => Some(0),
  };
  if size > source.len || (first >= 0 && end >= 0 && first > end) {
    return miss;
  }
  let Some(lo) = source.offset(0, first) else {
    return miss;
  };
  // The scalar count cannot exceed the byte length.
  let upper = if end >= source.len as i32 {
    None
  } else if first >= 0 && end >= 0 {
    // Continue from the lower endpoint without rescanning its prefix.
    source.offset(lo, end - first)
  } else {
    source.offset(0, end)
  };
  let hi = upper.unwrap_or(source.len);
  if lo > hi || size > hi - lo {
    return miss;
  }
  if op.method.affix() {
    let matches = |pat, size| {
      if size > hi - lo {
        return false;
      }
      let start = if op.method == EndsWith { hi - size } else { lo };
      source.matches(start, pat + 4, size)
    };
    if let TextPattern::Tuple(len) = op.pattern {
      for i in 0..u32::from(len) {
        let candidate = load(b + 4 * i);
        if matches(candidate, byte_len(candidate)?) {
          return Some(1);
        }
      }
      return Some(0);
    }
    return Some(u32::from(matches(b, size)));
  }
  let found = if size == 0 {
    match op.method {
      Count => return Some(source.width(lo..hi) + 1),
      RFind | RIndex => hi,
      _ => lo,
    }
  } else if size > 1 && size == hi - lo {
    if !source.matches(lo, b + 4, size) {
      return miss;
    }
    if op.method == Count {
      return Some(1);
    }
    lo
  } else {
    let result = if size == 1 {
      source.octet(lo..hi, octet.unwrap_or_else(|| byte(b + 4)), op.method)
    } else if hi - lo <= 32 {
      source.small(lo..hi, b + 4, size, op.method)
    } else {
      source.scan(lo..hi, &bytes(b)?, op.method)
    };
    let Some(pos) = result else {
      return miss;
    };
    if op.method == Count {
      return Some(pos as u32);
    }
    pos
  };
  // Reuse a known absolute position. A negative start and a
  // positive end can otherwise require counting the whole prefix twice.
  Some(if first >= 0 {
    first as u32 + source.width(lo..found)
  } else if end >= 0 && upper.is_some() {
    end as u32 - source.width(found..hi)
  } else {
    source.width(0..found)
  })
}
