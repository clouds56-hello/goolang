//! A table shares its public layout with a list of keys or pairs. For
//! dictionaries we append sorted row positions after the public entries.
//! This preserves iteration order while supporting binary search. A host
//! only supplies the public prefix and gets a linear lookup fallback.

use super::{S, goo_read_word as load, heap, read};
use crate::{Access, Collection, Kind, Table};
use std::{cmp::Ordering, collections::BTreeMap};

fn entry(source: u32, index: u32) -> u32 {
  load(source + 4 + 4 * index)
}

// Transform only the comparison key. Keep the actual value exactly as
// supplied, including the sign of a floating-point zero.
fn ordered(kind: Kind, word: u32) -> Option<S> {
  match read(kind, word)? {
    S::Float(bits) => {
      let x = f64::from_bits(bits);
      if x.is_nan() {
        return None;
      }
      const SIGN: u64 = 1 << 63;
      Some(S::Float(if x == 0.0 {
        SIGN
      } else if x.is_sign_negative() {
        !bits
      } else {
        bits ^ SIGN
      }))
    }
    v => Some(v),
  }
}

// Both input lists stay rooted in the caller while the traced result is
// registered. Only the original item words are copied to the new list.
pub(super) fn sort(kind: Kind, items: u32, keys: u32, reverse: bool) -> Option<u32> {
  let count = load(items);
  if count != load(keys) {
    return None;
  }
  let mut out = Vec::with_capacity(1 + count as usize);
  out.push(count);
  if matches!(kind, Kind::I32 | Kind::Bool) {
    out.extend(0..count);
    let key = |i| entry(keys, i) as i32;
    out[1..].sort_by(|&a, &b| {
      let order = key(a).cmp(&key(b));
      if reverse { order.reverse() } else { order }
    });
    for row in &mut out[1..] {
      *row = entry(items, *row);
    }
  } else {
    // Decode each distinct address once. Equal values at different
    // addresses still belong to the same group, even for signed zeros.
    let mut addresses = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let mut offsets = Vec::new();
    let mut rows = Vec::with_capacity(count as usize);
    for row in 0..count {
      let word = entry(keys, row);
      let slot = if let Some(&slot) = addresses.get(&word) {
        slot
      } else {
        let slot = *groups.entry(ordered(kind, word)?).or_insert_with(|| {
          offsets.push(0);
          offsets.len() - 1
        });
        addresses.insert(word, slot);
        slot
      };
      offsets[slot] += 1;
      rows.push(slot);
    }
    // Turn counts into starting positions in key order. Always fill
    // each group from left to right, including in descending order.
    let mut end = 0;
    for slot in groups.into_values() {
      let start = end;
      end += offsets[slot];
      offsets[slot] = if reverse { rows.len() - end } else { start };
    }
    out.resize(rows.len() + 1, 0);
    for (row, slot) in rows.into_iter().enumerate() {
      out[1 + offsets[slot]] = entry(items, row as u32);
      offsets[slot] += 1;
    }
  }
  Some(heap::traced(out, vec![]))
}

impl Table {
  fn key_at(self, item: u32) -> Option<S> {
    ordered(
      self.key,
      if self.form == Collection::Dict {
        load(item)
      } else {
        item
      },
    )
  }

  fn build(self, source: u32) -> Option<u32> {
    let mut rows = BTreeMap::new();
    let mut data = vec![0];
    for i in 0..load(source) {
      let item = entry(source, i);
      let key = self.key_at(item)?;
      let slot = rows.entry(key).or_insert_with(|| {
        let index = data.len();
        data.push(item);
        (index, item)
      });
      slot.1 = item;
    }
    let mut children = vec![];
    data[0] = rows.len() as u32;
    if self.form == Collection::Dict {
      for &(slot, latest) in rows.values() {
        // Retain the first key and the last value, even if equal keys
        // have distinct representations such as -0.0 and +0.0.
        let first = data[slot];
        if first != latest && load(first) != load(latest) {
          children.push((slot, [load(first), load(latest + 4)]));
        } else {
          data[slot] = latest;
        }
        data.push((slot - 1) as u32);
      }
    } else {
      let mut ordered = Vec::with_capacity(data.len());
      ordered.push(data[0]);
      ordered.extend(rows.values().map(|&(slot, _)| data[slot]));
      data = ordered;
    }
    Some(heap::traced(data, children))
  }

  fn find(self, source: u32, key: u32) -> Option<Option<u32>> {
    let count = load(source);
    let target = ordered(self.key, key)?;
    let mapping = self.form == Collection::Dict;
    if mapping && !heap::indexed(source, count) {
      for i in 0..count {
        let item = entry(source, i);
        if self.key_at(item)? == target {
          return Some(Some(item));
        }
      }
      return Some(None);
    }
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
      let mid = lo + (hi - lo) / 2;
      let slot = if mapping {
        entry(source, count + mid)
      } else {
        mid
      };
      let item = entry(source, slot);
      match self.key_at(item)?.cmp(&target) {
        Ordering::Equal => return Some(Some(item)),
        Ordering::Less => lo = mid + 1,
        Ordering::Greater => hi = mid,
      }
    }
    Some(None)
  }

  pub(super) fn evaluate(self, action: Access, source: u32, key: u32) -> Option<u32> {
    match action {
      Access::Collect => self.build(source),
      Access::Contains => Some(u32::from(self.find(source, key)?.is_some())),
      Access::Index => Some(load(self.find(source, key)?? + 4)),
    }
  }
}
