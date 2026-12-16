//! Pattern matches use exact byte sequences. Only positions, empty
//! patterns and character sets require Unicode scalar boundaries.

use super::{MAX_BYTES, bytes, goo_read_word as load, heap};
use crate::{MAX_SPLIT_PARTS, Text, TextMethod::*};
use memchr::memmem;
use std::collections::BTreeSet;

fn elements(
  raw: &[u8],
  unicode: bool,
) -> Option<impl DoubleEndedIterator<Item = (usize, char)> + '_> {
  let (text, octets) = if unicode {
    (str::from_utf8(raw).ok()?, &[][..])
  } else {
    ("", raw)
  };
  Some(
    text.char_indices().chain(
      octets
        .iter()
        .enumerate()
        .map(|(pos, &byte)| (pos, char::from(byte))),
    ),
  )
}

fn position(raw: &[u8], unicode: bool, offset: usize) -> Option<u32> {
  Some(if unicode {
    str::from_utf8(&raw[..offset]).ok()?.chars().count() as u32
  } else {
    offset as u32
  })
}

fn bound(index: i32, len: usize) -> usize {
  if index < 0 {
    len.saturating_sub(index.unsigned_abs() as usize)
  } else {
    index as usize
  }
}

// The bounds already have known scalar positions. Approach each one
// from the nearer end, avoiding a second scan for a short suffix.
fn byte_offset(s: &str, len: usize, index: usize) -> usize {
  if index == len {
    return s.len();
  }
  let mut chars = s.char_indices();
  if index <= len / 2 {
    chars.nth(index)
  } else {
    chars.nth_back(len - index - 1)
  }
  .unwrap()
  .0
}

fn search(raw: &[u8], op: Text, pat: &[u8], start: i32, end: i32) -> Option<u32> {
  let miss = match op.method {
    Find | RFind => Some(u32::MAX),
    Index | RIndex => None,
    _ => Some(0),
  };
  let (base, window) = if start == 0 && end == i32::MAX {
    (0, raw)
  } else {
    let text = if op.unicode && !raw.is_ascii() {
      Some(str::from_utf8(raw).ok()?)
    } else {
      None
    };
    let len = text.map_or(raw.len(), |s| s.chars().count());
    // Only clamp the upper endpoint. An empty pattern may match at
    // the end of the input, but never beyond it.
    let start = bound(start, len);
    let end = bound(end, len).min(len);
    if start > end {
      return miss;
    }
    let window = if let Some(s) = text {
      let lo = byte_offset(s, len, start);
      let hi = lo + byte_offset(&s[lo..], len - start, end - start);
      &raw[lo..hi]
    } else {
      &raw[start..end]
    };
    (start as u32, window)
  };
  Some(match op.method {
    StartsWith => u32::from(window.starts_with(pat)),
    EndsWith => u32::from(window.ends_with(pat)),
    Count if pat.is_empty() => position(window, op.unicode, window.len())? + 1,
    Count => memmem::find_iter(window, pat).count() as u32,
    Find | RFind | Index | RIndex => {
      let find = if matches!(op.method, Find | Index) {
        memmem::find
      } else {
        memmem::rfind
      };
      let Some(offset) = find(window, pat) else {
        return miss;
      };
      base + position(window, op.unicode, offset)?
    }
    _ => unreachable!(),
  })
}

fn whitespace(ch: char, unicode: bool) -> bool {
  if unicode {
    ch.is_whitespace() || matches!(ch, '\u{1c}'..='\u{1f}')
  } else {
    matches!(ch, '\t'..='\r' | ' ')
  }
}

fn strip(op: Text, raw: &[u8], arg: u32) -> Option<u32> {
  let set = if arg == 0 {
    None
  } else {
    Some(
      elements(&bytes(arg)?, op.unicode)?
        .map(|(_, c)| c)
        .collect::<BTreeSet<_>>(),
    )
  };
  let trim = |c| match &set {
    Some(chars) => chars.contains(&c),
    None => whitespace(c, op.unicode),
  };
  let mut chars = elements(raw, op.unicode)?;
  let (mut start, mut end) = (0, raw.len());
  if op.method != RStrip {
    for (pos, c) in chars.by_ref() {
      if !trim(c) {
        break;
      }
      start = pos + if op.unicode { c.len_utf8() } else { 1 };
    }
  }
  if op.method != LStrip {
    for (pos, c) in chars.rev() {
      if !trim(c) {
        break;
      }
      end = pos;
    }
  }
  Some(heap::buffer(&raw[start..end]))
}

fn split(raw: &[u8], op: Text, separator: u32, cuts: u32) -> Option<u32> {
  let mut parts = Vec::new();
  let cuts = (cuts as usize).min(MAX_SPLIT_PARTS);
  let reverse = op.method == RSplit;
  if separator == 0 {
    let mut chars = elements(raw, op.unicode)?;
    let mut start = None;
    while let Some((pos, c)) = if reverse {
      chars.next_back()
    } else {
      chars.next()
    } {
      // Use the edge first reached in the scanning direction. On a
      // right split the first non-space fixes the end of a field.
      let edge = if reverse {
        pos + if op.unicode { c.len_utf8() } else { 1 }
      } else {
        pos
      };
      if whitespace(c, op.unicode) {
        if let Some(begin) = start.take() {
          parts.push(if reverse {
            &raw[edge..begin]
          } else {
            &raw[begin..edge]
          });
        }
      } else if start.is_none() {
        start = Some(edge);
        if parts.len() == cuts {
          break;
        }
      }
    }
    if let Some(begin) = start {
      parts.push(if reverse {
        &raw[..begin]
      } else {
        &raw[begin..]
      });
    }
  } else {
    let sep = bytes(separator)?;
    if sep.is_empty() {
      return None;
    }
    if reverse {
      let mut end = raw.len();
      for pos in memmem::rfind_iter(raw, &sep).take(cuts) {
        parts.push(&raw[pos + sep.len()..end]);
        end = pos;
      }
      parts.push(&raw[..end]);
    } else {
      let mut begin = 0;
      for pos in memmem::find_iter(raw, &sep).take(cuts) {
        parts.push(&raw[begin..pos]);
        begin = pos + sep.len();
      }
      parts.push(&raw[begin..]);
    }
  }
  if reverse {
    parts.reverse();
  }
  (parts.len() <= MAX_SPLIT_PARTS).then(|| heap::split_list(&parts))
}

fn lines(raw: &[u8], unicode: bool, keep: bool) -> Option<u32> {
  let endings = crate::line_breaks(unicode);
  let mut chars = elements(raw, unicode)?.peekable();
  let mut parts = Vec::new();
  let mut begin = 0;
  while let Some((pos, c)) = chars.next() {
    if !endings.contains(&c) {
      continue;
    }
    if parts.len() == MAX_SPLIT_PARTS {
      return None;
    }
    let mut end = pos + c.len_utf8();
    if c == '\r' && chars.next_if(|&(_, next)| next == '\n').is_some() {
      end += 1;
    }
    parts.push(&raw[begin..if keep { end } else { pos }]);
    begin = end;
  }
  if begin < raw.len() {
    if parts.len() == MAX_SPLIT_PARTS {
      return None;
    }
    parts.push(&raw[begin..]);
  }
  Some(heap::split_list(&parts))
}

fn partition(raw: &[u8], sep: &[u8], reverse: bool) -> Option<u32> {
  if sep.is_empty() {
    return None;
  }
  let search = if reverse { memmem::rfind } else { memmem::find };
  Some(heap::split_tuple(match search(raw, sep) {
    Some(pos) => [&raw[..pos], sep, &raw[pos + sep.len()..]],
    None if reverse => [&[], &[], raw],
    None => [raw, &[], &[]],
  }))
}

fn extend(out: &mut Vec<u8>, part: &[u8]) -> Option<()> {
  if part.len() > MAX_BYTES - out.len() {
    return None;
  }
  out.extend_from_slice(part);
  Some(())
}

fn replace(raw: &[u8], unicode: bool, old: &[u8], new: &[u8], limit: i32) -> Option<u32> {
  let count = usize::try_from(limit).unwrap_or(usize::MAX);
  let mut out = Vec::new();
  let mut begin = 0;
  let mut insert = |pos: usize| {
    extend(&mut out, &raw[begin..pos])?;
    extend(&mut out, new)?;
    begin = pos + old.len();
    Some(())
  };
  if old.is_empty() {
    let starts = elements(raw, unicode)?.map(|(pos, _)| pos);
    for pos in starts.chain([raw.len()]).take(count) {
      insert(pos)?;
    }
  } else {
    for pos in memmem::find_iter(raw, old).take(count) {
      insert(pos)?;
    }
  }
  extend(&mut out, &raw[begin..])?;
  Some(heap::buffer(&out))
}

fn join(sep: &[u8], list: u32) -> Option<u32> {
  let mut out = Vec::new();
  for i in 0..load(list) {
    if i > 0 {
      extend(&mut out, sep)?;
    }
    let part = load(list + 4 + 4 * i);
    let len = load(part) as usize;
    if len > MAX_BYTES - out.len() {
      return None;
    }
    for j in (0..len).step_by(4) {
      let chunk = load(part + 4 + j as u32).to_le_bytes();
      out.extend_from_slice(&chunk[..4.min(len - j)]);
    }
  }
  Some(heap::buffer(&out))
}

pub(super) fn evaluate(op: Text, a: u32, b: u32, c: u32, d: i32) -> Option<u32> {
  let raw = bytes(a)?;
  match op.method {
    Join => return join(&raw, b),
    Split | RSplit => return split(&raw, op, b, c),
    SplitLines => return lines(&raw, op.unicode, b != 0),
    Strip | LStrip | RStrip => return strip(op, &raw, b),
    _ => (),
  }
  let arg = bytes(b)?;
  Some(match op.method {
    Partition | RPartition => return partition(&raw, &arg, op.method == RPartition),
    StartsWith | EndsWith | Find | RFind | Index | RIndex | Count => {
      return search(&raw, op, &arg, c as i32, d);
    }
    RemovePrefix => heap::buffer(raw.strip_prefix(arg.as_slice()).unwrap_or(&raw)),
    RemoveSuffix => heap::buffer(raw.strip_suffix(arg.as_slice()).unwrap_or(&raw)),
    Replace => return replace(&raw, op.unicode, &arg, &bytes(c)?, d),
    _ => unreachable!(),
  })
}
