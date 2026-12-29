//! Search a window without materializing the whole receiver. Offsets
//! within a block are bytes. Public string positions count scalars.

use super::super::{byte, read};
use super::{Text, input::Input, load, memmem};
use crate::TextMethod::{self, *};
use crate::{Kind, Scalar, TextPattern, TextSource};
use std::ops::Range;

// A UTF-8 continuation byte begins with 10. Set the high bit
// for every other byte, marking the beginning of each scalar.
fn scalar_marks(word: u32) -> u32 {
  (!word | (word << 1)) & 0x8080_8080
}

impl Input {
  fn affix(&self, range: &Range<usize>, part: &Input, method: TextMethod) -> bool {
    if part.len > range.len() {
      return false;
    }
    let at = if method == EndsWith {
      range.end - part.len
    } else {
      range.start
    };
    self.matches(at, part.address(), part.len)
  }

  fn search(&self, range: Range<usize>, pat: &Input, method: TextMethod) -> Option<usize> {
    match pat.len {
      0 => Some(match method {
        Count => self.width(range) as usize + 1,
        RFind | RIndex => range.end,
        _ => range.start,
      }),
      1 => self.octet(range, byte(pat.address()), method),
      n if n == range.len() => self
        .matches(range.start, pat.address(), n)
        .then_some(if method == Count { 1 } else { range.start }),
      n if range.len() <= 32 => self.small(range, pat.address(), n, method),
      n => {
        let mut buf = Vec::with_capacity(n + 6);
        let pattern = pat.read(pat.start..pat.start + n, &mut buf);
        self.scan(range, pattern, method)
      }
    }
  }

  // Mask out neighbours and final padding in partial words.
  fn marked(
    &self,
    range: Range<usize>,
    mark: impl Fn(u32) -> u32,
  ) -> impl DoubleEndedIterator<Item = (usize, u32)> {
    Self::marked_words(range, |pos| load(self.data + pos as u32), mark)
  }

  fn marked_words(
    range: Range<usize>,
    word: impl Fn(usize) -> u32,
    mark: impl Fn(u32) -> u32,
  ) -> impl DoubleEndedIterator<Item = (usize, u32)> {
    (range.start & !3..range.end).step_by(4).map(move |pos| {
      // Bit scans and range masks number bytes from the low end.
      let mut marks = mark(word(pos)).to_le();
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
    #[cfg(target_arch = "wasm32")]
    for pos in (start..end).step_by(4) {
      n += mark(load(self.data + pos as u32)).count_ones();
    }
    #[cfg(not(target_arch = "wasm32"))]
    crate::heap::native::with_words(self.data + start as u32, (end - start) / 4, |words| {
      for &word in words {
        n += mark(word).count_ones();
      }
    });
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
    let reverse = matches!(method, RIndex | RFind);
    #[cfg(target_arch = "wasm32")]
    return locate(self.marked(range, mark), reverse);
    #[cfg(not(target_arch = "wasm32"))]
    {
      // Resolve the whole interval once, even for an unaligned view.
      // marked_words masks the first and last words before testing them.
      let base = range.start & !3;
      let count = (range.end - base).div_ceil(4);
      crate::heap::native::with_words(self.data + base as u32, count, |words| {
        let word = |pos: usize| words[(pos - base) / 4];
        locate(Self::marked_words(range, word, mark), reverse)
      })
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

fn locate(
  mut words: impl DoubleEndedIterator<Item = (usize, u32)>,
  reverse: bool,
) -> Option<usize> {
  let matched = |&(_, marks): &(usize, u32)| marks != 0;
  if reverse {
    let (pos, marks) = words.rfind(matched)?;
    Some(pos + 3 - marks.leading_zeros() as usize / 8)
  } else {
    let (pos, marks) = words.find(matched)?;
    Some(pos + marks.trailing_zeros() as usize / 8)
  }
}

enum Pattern {
  Octet(u8),
  Sequence(Input),
  Tuple {
    items: u32,
    len: u32,
    views: Option<u32>,
  },
}

impl Pattern {
  fn read(kind: TextPattern, arg: u32) -> Option<Self> {
    Some(match kind {
      TextPattern::I32 => Self::Octet(Scalar::I32(arg as i32).into_octet().ok()?),
      TextPattern::Int => Self::Octet(read(Kind::Int, arg)?.into_octet().ok()?),
      TextPattern::Sequence => Self::Sequence(Input::new(arg, TextSource::Bytes)?),
      TextPattern::View => Self::Sequence(Input::new(arg, TextSource::View)?),
      TextPattern::Tuple(n) => Self::Tuple {
        items: arg,
        len: u32::from(n),
        views: None,
      },
      TextPattern::Mixed => {
        let flags = load(arg + 4);
        Self::Tuple {
          items: load(arg),
          len: load(flags),
          views: Some(flags + 4),
        }
      }
    })
  }

  fn minimum_size(&self) -> usize {
    match self {
      Self::Octet(_) => 1,
      Self::Sequence(p) => p.len,
      Self::Tuple { .. } => 0,
    }
  }
}

pub(super) fn evaluate(op: Text, a: u32, b: u32, first: i32, end: i32) -> Option<u32> {
  let source = Input::new(a, op.source)?;
  // Check integer patterns even if no match could fit the bounds.
  let pattern = Pattern::read(op.pattern, b)?;
  let size = pattern.minimum_size();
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
  // Use offsets into the owner so partial words always load from
  // aligned addresses within the backing allocation.
  let range = source.start + lo..source.start + hi;
  let found = match pattern {
    Pattern::Tuple { items, len, views } => {
      for i in 0..len {
        let kind = if views.is_some_and(|flags| byte(flags + i) != 0) {
          TextSource::View
        } else {
          TextSource::Bytes
        };
        let part = Input::new(load(items + 4 * i), kind)?;
        if source.affix(&range, &part, op.method) {
          return Some(1);
        }
      }
      return Some(0);
    }
    Pattern::Sequence(part) if op.method.affix() => {
      return Some(u32::from(source.affix(&range, &part, op.method)));
    }
    Pattern::Sequence(part) => source.search(range, &part, op.method),
    Pattern::Octet(value) => source.octet(range, value, op.method),
  };
  let Some(found) = found else {
    return miss;
  };
  if op.method == Count {
    return Some(found as u32);
  }
  if !source.unicode {
    return Some((found - source.start) as u32);
  }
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
