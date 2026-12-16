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

fn split(raw: &[u8], unicode: bool, separator: u32, cuts: u32) -> Option<u32> {
  let mut parts = Vec::new();
  let cuts = cuts as usize;
  if separator == 0 {
    let mut start = None;
    for (pos, c) in elements(raw, unicode)? {
      if whitespace(c, unicode) {
        if let Some(begin) = start.take() {
          parts.push(&raw[begin..pos]);
        }
      } else if start.is_none() {
        start = Some(pos);
        if parts.len() == cuts {
          break;
        }
      }
    }
    if let Some(begin) = start {
      parts.push(&raw[begin..]);
    }
  } else {
    let sep = bytes(separator)?;
    if sep.is_empty() {
      return None;
    }
    let mut begin = 0;
    for pos in memmem::find_iter(raw, &sep).take(cuts) {
      parts.push(&raw[begin..pos]);
      begin = pos + sep.len();
    }
    parts.push(&raw[begin..]);
  }
  (parts.len() <= MAX_SPLIT_PARTS).then(|| heap::split_list(&parts))
}

fn extend(out: &mut Vec<u8>, part: &[u8]) -> Option<()> {
  if part.len() > MAX_BYTES - out.len() {
    return None;
  }
  out.extend_from_slice(part);
  Some(())
}

fn replace(raw: &[u8], unicode: bool, old: &[u8], new: &[u8]) -> Option<u32> {
  let mut out = Vec::new();
  let mut begin = 0;
  let mut insert = |pos: usize| {
    extend(&mut out, &raw[begin..pos])?;
    extend(&mut out, new)?;
    begin = pos + old.len();
    Some(())
  };
  if old.is_empty() {
    for (pos, _) in elements(raw, unicode)? {
      insert(pos)?;
    }
    insert(raw.len())?;
  } else {
    for pos in memmem::find_iter(raw, old) {
      insert(pos)?;
    }
  }
  extend(&mut out, &raw[begin..])?;
  Some(heap::buffer(&out))
}

pub(super) fn join(sep: &[u8], list: u32) -> Option<u32> {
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

pub(super) fn evaluate(op: Text, a: u32, b: u32, c: u32) -> Option<u32> {
  let raw = bytes(a)?;
  match op.method {
    Join => return join(&raw, b),
    Split => return split(&raw, op.unicode, b, c),
    Strip | LStrip | RStrip => return strip(op, &raw, b),
    _ => (),
  }
  let arg = bytes(b)?;
  Some(match op.method {
    StartsWith => u32::from(raw.starts_with(&arg)),
    EndsWith => u32::from(raw.ends_with(&arg)),
    Find | RFind => {
      let search = if op.method == Find {
        memmem::find
      } else {
        memmem::rfind
      };
      match search(&raw, &arg) {
        Some(offset) => position(&raw, op.unicode, offset)?,
        None => u32::MAX,
      }
    }
    Count if arg.is_empty() => position(&raw, op.unicode, raw.len())? + 1,
    Count => memmem::find_iter(&raw, &arg).count() as u32,
    RemovePrefix => heap::buffer(raw.strip_prefix(arg.as_slice()).unwrap_or(&raw)),
    RemoveSuffix => heap::buffer(raw.strip_suffix(arg.as_slice()).unwrap_or(&raw)),
    Replace => return replace(&raw, op.unicode, &arg, &bytes(c)?),
    _ => unreachable!(),
  })
}
