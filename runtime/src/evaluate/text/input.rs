//! A bounded window in a text or binary buffer. Searches and character
//! tests can examine a view directly using its original owner.

use super::super::{byte, byte_len};
use super::{heap, load};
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
    Self::window(ptr, source, byte_len)
  }

  pub(super) fn host(ptr: u32, source: TextSource) -> Option<Self> {
    Self::window(ptr, source, |p| usize::try_from(load(p) as i32).ok())
  }

  fn window(ptr: u32, source: TextSource, length: fn(u32) -> Option<usize>) -> Option<Self> {
    let len = length(ptr)?;
    let (owner, start) = if source == TextSource::View {
      let owner = load(ptr + 4);
      let start = load(ptr + 8) as usize;
      if start > length(owner)?.checked_sub(len)? {
        return None;
      }
      (owner, start)
    } else {
      (ptr, 0)
    };
    let data = owner.checked_add(4)?;
    data.checked_add((start + len) as u32)?;
    Some(Self {
      data,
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
    let address = self.data + (range.start - skip) as u32;
    super::super::copy_words(address, skip + range.len(), buf);
    &buf[skip..skip + range.len()]
  }

  pub(super) fn blocks(&self, mut visit: impl FnMut(&[u8]) -> Option<()>) -> Option<()> {
    self.blocks_while(|block| visit(block).map(|()| true))?;
    Some(())
  }

  fn blocks_while(&self, mut visit: impl FnMut(&[u8]) -> Option<bool>) -> Option<bool> {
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
        while byte(self.data + end as u32) & 0xc0 == 0x80 {
          end -= 1;
          if boundary - end > 3 {
            return None;
          }
        }
      }
      if !visit(self.read(pos..end, &mut buffer))? {
        return Some(false);
      }
      pos = end;
    }
    Some(true)
  }

  fn classify(&self, test: CharacterTest) -> Option<bool> {
    let mut scan = test.scan();
    let passes = self.blocks_while(|bytes| {
      Some(if self.unicode {
        scan.text(str::from_utf8(bytes).ok()?)
      } else {
        scan.binary(bytes)
      })
    })?;
    Some(passes && scan.finish())
  }
}

// The caller has already checked for an empty source. Stop at the
// first block containing the most extreme possible octet.
pub(in crate::evaluate) fn byte_extreme(ptr: u32, kind: TextSource, minimum: bool) -> Option<u32> {
  let input = Input::host(ptr, kind)?;
  if input.len == 0 {
    return None;
  }
  let mut best = if minimum { u8::MAX } else { 0 };
  input.blocks_while(|block| {
    if minimum {
      best = best.min(*block.iter().min()?);
      Some(best != 0)
    } else {
      best = best.max(*block.iter().max()?);
      Some(best != u8::MAX)
    }
  })?;
  Some(u32::from(best))
}

// Precision counts scalars in the output. A host can supply a much
// longer string, so stop at the selected boundary in the final block.
pub(in crate::evaluate) fn field_prefix(ptr: u32, mut remaining: usize) -> Option<crate::Scalar> {
  let input = Input::host(ptr, TextSource::Str)?;
  let mut result = String::with_capacity(input.len.min(remaining));
  if remaining != 0 {
    input.blocks_while(|block| {
      let text = str::from_utf8(block).ok()?;
      let mut len = text.len();
      for (i, _) in text.char_indices() {
        if remaining == 0 {
          len = i;
          break;
        }
        remaining -= 1;
      }
      if result.len() + len > super::MAX_BYTES {
        return None;
      }
      result.push_str(&text[..len]);
      Some(remaining != 0)
    })?;
  }
  Some(crate::Scalar::Str(result))
}

// Removing tabs can bring a long host input back under the result
// limit. Read complete scalars in blocks instead of copying the input.
pub(super) fn without_tabs(ptr: u32, source: TextSource) -> Option<u32> {
  let input = Input::host(ptr, source)?;
  let mut result = Vec::new();
  input.blocks(|block| {
    if input.unicode {
      str::from_utf8(block).ok()?;
    }
    for &byte in block {
      if byte != b'\t' {
        if result.len() == super::MAX_BYTES {
          return None;
        }
        result.push(byte);
      }
    }
    Some(())
  })?;
  Some(heap::buffer(&result))
}

pub(in crate::evaluate) fn classify(
  test: CharacterTest,
  source: TextSource,
  ptr: u32,
) -> Option<u32> {
  Input::new(ptr, source)?.classify(test).map(u32::from)
}

pub(in crate::evaluate) fn hex(
  op: crate::Hex,
  ptr: u32,
  separator: u32,
  group: i32,
) -> Option<u32> {
  use crate::hex::{Decoder, Encoder};

  // A legal decoded value may come from a host buffer over twice the
  // scalar limit. Read it incrementally and bound the result instead.
  let input = Input::host(ptr, op.source)?;
  let output = if op.output == crate::HexOutput::Text {
    let sep = if separator == 0 {
      None
    } else if load(separator) == 1 {
      Some([byte(separator + 4)])
    } else {
      return None;
    };
    let mut encoder = Encoder::new(input.len, sep.as_ref().map(|s| s.as_slice()), group).ok()?;
    input.blocks(|block| {
      encoder.push(block);
      Some(())
    })?;
    encoder.finish()
  } else {
    let mut decoder = Decoder::default();
    input.blocks(|block| decoder.push(block).ok())?;
    decoder.finish().ok()?
  };
  Some(heap::buffer(&output))
}

pub(in crate::evaluate) fn parse_digits(
  ptr: u32,
  unicode: bool,
  base: crate::Scalar,
  kind: crate::Kind,
  error: &mut crate::ExceptionKind,
) -> Option<crate::Scalar> {
  let source = if unicode {
    TextSource::Str
  } else {
    TextSource::Bytes
  };
  let input = Input::host(ptr, source)?;
  let mut reader = crate::scalar::radix::Reader::new(base, kind).ok()?;
  input.blocks(|block| {
    reader
      .push(block, unicode)
      .inspect_err(|reason| *error = crate::evaluate::scalar_error(reason))
      .ok()
  })?;
  reader
    .finish()
    .inspect_err(|reason| *error = crate::evaluate::scalar_error(reason))
    .ok()
}

pub(in crate::evaluate) fn parse_integer(
  ptr: u32,
  view: bool,
  format: crate::IntegerFormat,
) -> Option<crate::Scalar> {
  let source = if view {
    TextSource::View
  } else {
    TextSource::Bytes
  };
  let mut input = Input::host(ptr, source)?;
  // An extra high byte allows a positive sign or the sign extension of a
  // negative magnitude. Any further bytes must continue the same sign.
  let keep = crate::MAX_SCALAR_BYTES + 1;
  if input.len > keep {
    let excess = input.len - keep;
    let (start, high) = if format.little {
      (input.start, input.start + keep - 1)
    } else {
      (input.start + excess, input.start + excess)
    };
    let pad = format.extension(byte(input.data + high as u32));
    if format.little {
      input.start += keep;
    }
    input.len = excess;
    input.blocks(|block| block.iter().all(|&b| b == pad).then_some(()))?;
    input.start = start;
    input.len = keep;
  }
  let mut scratch = Vec::with_capacity(input.len + 6);
  let data = input.read(input.start..input.start + input.len, &mut scratch);
  format.decode(data).ok()
}
