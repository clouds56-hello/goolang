//! A translation visits original input only. A long host value can
//! shrink below the scalar limit, so validate the result as we append.

use super::super::{byte, table::integer_values};
use super::{append_buffer, bytes, extend, heap, input::Input, load};
use crate::TextSource;
use crate::translation::{ByteTranslation, byte_table};
use std::collections::BTreeMap;

pub(in crate::evaluate) fn byte_map(from: u32, to: u32) -> Option<u32> {
  let octets = |ptr| {
    let input = Input::host(ptr, TextSource::Bytes)?;
    let first = input.address();
    Some((first..first + input.len as u32).map(byte))
  };
  let table = byte_table(octets(from)?, octets(to)?).ok()?;
  Some(heap::buffer(&table))
}

// The two inputs may advance at different byte rates. Decode one
// complete scalar from each without collecting either string.
fn scalars(ptr: u32) -> Option<impl Iterator<Item = Option<char>>> {
  let data = Input::host(ptr, TextSource::Str)?;
  let mut next = data.address();
  let end = next + data.len as u32;
  Some(std::iter::from_fn(move || {
    if next == end {
      return None;
    }
    let first = byte(next);
    next += 1;
    if first.is_ascii() {
      return Some(Some(char::from(first)));
    }
    let width = first.leading_ones();
    if !(2..=4).contains(&width) || width - 1 > end - next {
      return Some(None);
    }
    let mut raw = [first; 4];
    for slot in &mut raw[1..width as usize] {
      *slot = byte(next);
      next += 1;
    }
    Some(
      str::from_utf8(&raw[..width as usize])
        .ok()
        .and_then(|s| s.chars().next()),
    )
  }))
}

pub(in crate::evaluate) fn text_map(from: u32, to: u32, delete: u32) -> Option<u32> {
  let mut slots = BTreeMap::new();
  let mut entries = Vec::new();
  let mut set = |key, value| {
    let index = slots.entry(key).or_insert_with(|| {
      let index = entries.len() as u32;
      entries.push((key, value));
      index
    });
    entries[*index as usize].1 = value;
  };
  let mut output = scalars(to)?;
  for key in scalars(from)? {
    set(key?, Some(output.next()??));
  }
  if output.next().is_some() {
    return None;
  }
  if delete != 0 {
    for key in scalars(delete)? {
      set(key?, None);
    }
  }
  Some(heap::text_map(entries, slots.into_values()))
}

fn translate_text(input: &Input, table: u32) -> Option<u32> {
  let lookup = integer_values(table);
  // Common letters recur within and across blocks. Keep a small cache
  // of hits and misses without copying the entire translation table.
  let mut cache = [(u32::MAX, None); 128];
  let mut result = Vec::new();
  input.blocks(|block| {
    let mut start = 0;
    for (offset, c) in str::from_utf8(block).ok()?.char_indices() {
      let slot = &mut cache[c as usize % 128];
      if slot.0 != c as u32 {
        *slot = (c as u32, lookup(c as i32));
      }
      if let Some(replacement) = slot.1 {
        extend(&mut result, &block[start..offset])?;
        append_buffer(&mut result, replacement)?;
        start = offset + c.len_utf8();
      }
    }
    extend(&mut result, &block[start..])
  })?;
  Some(heap::buffer(&result))
}

pub(super) fn translate(source: TextSource, data: u32, table: u32, delete: u32) -> Option<u32> {
  let input = Input::host(data, source)?;
  if input.unicode {
    return translate_text(&input, table);
  }
  let mapping = if table == 0 {
    None
  } else if load(table) == 256 {
    Some(bytes(table)?)
  } else {
    return None;
  };
  let mut map = ByteTranslation::new(mapping.as_deref()).ok()?;
  if delete != 0 {
    Input::host(delete, TextSource::Bytes)?.blocks(|chunk| {
      map.delete(chunk);
      Some(())
    })?;
  }
  let mut result = Vec::new();
  input.blocks(|chunk| map.append(&mut result, chunk).ok())?;
  Some(heap::buffer(&result))
}
