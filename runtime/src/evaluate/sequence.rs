//! Constant-space ranges and GC-managed buffers. Input words refer to
//! roots in the calling frame. Views store their original owner directly,
//! so slicing a slice never needs to follow a chain of view descriptors.

use super::{Sequence, byte, goo_read_word as load, heap};

fn packed(len: u32, read: impl Fn(u32) -> u8) -> Vec<u32> {
  let mut words = Vec::with_capacity(1 + (len as usize).div_ceil(4));
  words.push(len);
  for i in (0..len).step_by(4) {
    let mut octets = [0; 4];
    for j in 0..4.min(len - i) {
      octets[j as usize] = read(i + j);
    }
    words.push(u32::from_ne_bytes(octets));
  }
  words
}

// Wasm permits unaligned word loads. Read complete words from the
// selected interval and assemble the last bytes without overreading.
#[cfg(target_arch = "wasm32")]
fn copy_buffer(start: u32, len: u32) -> Vec<u32> {
  let mut words = Vec::with_capacity(1 + (len as usize).div_ceil(4));
  words.push(len);
  let complete = len & !3;
  for i in (0..complete).step_by(4) {
    words.push(load(start + i));
  }
  if complete != len {
    let mut tail = 0;
    for i in complete..len {
      tail |= u32::from(byte(start + i)) << (8 * (i - complete));
    }
    words.push(tail);
  }
  words
}

#[cfg(not(target_arch = "wasm32"))]
use heap::native::copy_buffer;

fn buffer(start: u32, len: u32, update: Option<(u32, u8)>) -> u32 {
  let mut words = copy_buffer(start, len);
  if let Some((i, value)) = update {
    let element = &mut words[1 + (i / 4) as usize];
    let mut bytes = element.to_ne_bytes();
    bytes[(i % 4) as usize] = value;
    *element = u32::from_ne_bytes(bytes);
  }
  heap::atomic(words)
}

fn items(source: u32, start: u32, end: u32) -> impl Iterator<Item = u32> {
  (start..end).map(move |i| load(source + 4 + 4 * i))
}

// Copy the outer list only. The traced words keep shared elements alive.
fn list(source: u32, start: u32, end: u32) -> Vec<u32> {
  let len = end - start;
  let mut data = Vec::with_capacity(1 + len as usize);
  data.push(len);
  data.extend(items(source, start, end));
  data
}

// Both inputs stay rooted in the caller, even for an overlapping view.
// Build the complete result before registering it with the collector.
fn splice(op: Sequence, source: u32, start: u32, end: u32, insert: u32) -> Option<u32> {
  let old = load(source);
  if start > end || end > old {
    return None;
  }
  let added = load(insert);
  let len = (old - (end - start)).checked_add(added)?;
  if op == Sequence::SpliceList {
    let capacity = (len as usize).checked_add(1)?;
    if capacity > isize::MAX as usize / size_of::<u32>() {
      return None;
    }
    let mut data = Vec::with_capacity(capacity);
    data.push(len);
    data.extend(items(source, 0, start));
    data.extend(items(insert, 0, added));
    data.extend(items(source, end, old));
    return Some(heap::traced(data, vec![]));
  }
  if len as usize > super::MAX_BYTES {
    return None;
  }
  let from = if op == Sequence::SpliceFromView {
    load(insert + 4) + 4 + load(insert + 8)
  } else {
    insert + 4
  };
  Some(heap::atomic(packed(len, |i| {
    if i < start {
      byte(source + 4 + i)
    } else if i < start + added {
      byte(from + (i - start))
    } else {
      byte(source + 4 + end + (i - start - added))
    }
  })))
}

fn range(start: i32, stop: i32, step: i32) -> Option<u32> {
  if step == 0 {
    return None;
  }
  let distance = i64::from(stop) - i64::from(start);
  let n = if distance.signum() != i64::from(step.signum()) {
    0
  } else {
    distance
      .unsigned_abs()
      .div_ceil(u64::from(step.unsigned_abs()))
  };
  let len = i32::try_from(n).ok()?;
  Some(heap::atomic(vec![
    len as u32,
    start as u32,
    stop as u32,
    step as u32,
  ]))
}

fn scalar_offset(text: u32, pos: u32) -> Option<u32> {
  let mut start = text + 4;
  let end = start + load(text);
  for _ in 0..pos {
    if start >= end {
      return None;
    }
    start += match byte(start) {
      0..=127 => 1,
      192..=223 => 2,
      224..=239 => 3,
      _ => 4,
    };
  }
  (start <= end).then_some(start)
}

pub(super) fn evaluate(op: Sequence, a: u32, b: u32, c: u32, d: u32) -> Option<u32> {
  use Sequence::*;
  if op == Range {
    return range(a as i32, b as i32, c as i32);
  }
  let len = load(a);
  Some(match op {
    Range => unreachable!(),
    TextMap => return super::text::text_map(a, b, c),
    ByteMap => return super::text::byte_map(a, b),
    RangeText => {
      let start = load(a + 4) as i32;
      let stop = load(a + 8) as i32;
      let step = load(a + 12) as i32;
      let text = if step == 1 {
        format!("range({start}, {stop})")
      } else {
        format!("range({start}, {stop}, {step})")
      };
      return super::store(super::S::Str(text));
    }
    FloatRatio => {
      let value = f64::from_bits(super::words(a));
      let (n, d) = num_rational::BigRational::from_float(value)?.into_raw();
      // A boxed int uses the same layout as a byte string. Register
      // the pair and both fields together before collection can run.
      heap::buffer_tuple([&n.to_signed_bytes_le(), &d.to_signed_bytes_le()])
    }
    ByteMin | ByteMax | ViewMin | ViewMax => {
      let source = if matches!(op, ViewMin | ViewMax) {
        crate::TextSource::View
      } else {
        crate::TextSource::Bytes
      };
      return super::text::byte_extreme(a, source, matches!(op, ByteMin | ViewMin));
    }
    Utf8Size => len,
    Start => load(a + 4),
    Stop => load(a + 8),
    Step => load(a + 12),
    RangeIndex if b < len => load(a + 4).wrapping_add(b.wrapping_mul(load(a + 12))),
    RangeContains | RangePosition => {
      // The two ends of a progression may be more than i32::MAX apart.
      // Its length fits i32, so -1 always denotes a missing position.
      let delta = i64::from(b as i32) - i64::from(load(a + 4) as i32);
      let step = i64::from(load(a + 12) as i32);
      let found = step != 0 && delta % step == 0 && (0..i64::from(len)).contains(&(delta / step));
      if op == RangeContains {
        u32::from(found)
      } else if found {
        (delta / step) as u32
      } else {
        u32::MAX
      }
    }
    RangeEqual => u32::from(
      len == load(b)
        && (len == 0 || (load(a + 4) == load(b + 4) && (len == 1 || load(a + 12) == load(b + 12)))),
    ),
    Array | Freeze => buffer(a + 4, len, None),
    Replace if b < len => buffer(a + 4, len, Some((b, c.try_into().ok()?))),
    View => heap::traced(vec![len, a, 0, b], vec![]),
    ReadOnly => load(a + 12),
    ViewIndex if b < len => u32::from(byte(load(a + 4) + 4 + load(a + 8) + b)),
    ViewBytes => buffer(load(a + 4) + 4 + load(a + 8), len, None),
    SliceView if b <= c && c <= len => heap::traced(
      vec![c - b, load(a + 4), load(a + 8) + b, load(a + 12)],
      vec![],
    ),
    SliceBytes if b <= c && c <= len => buffer(a + 4 + b, c - b, None),
    SliceStr if b <= c => {
      let begin = scalar_offset(a, b)?;
      let end = scalar_offset(a, c)?;
      buffer(begin, end - begin, None)
    }
    SliceList if b <= c && c <= len => heap::traced(list(a, b, c), vec![]),
    ReplaceList if b < len => {
      let mut data = list(a, 0, len);
      data[1 + b as usize] = c;
      heap::traced(data, vec![])
    }
    SpliceList | SpliceBytes | SpliceFromView => return splice(op, a, b, c, d),
    _ => return None,
  })
}
