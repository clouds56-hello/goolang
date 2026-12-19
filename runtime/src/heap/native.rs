//! A logical byte address keeps the evaluator and aggregate layouts
//! identical on 32- and 64-bit hosts. Blocks themselves stay in their
//! original Vec allocations. The native code never truncates a pointer.

use super::*;
use std::ops::Range;

// Leave small integers outside the managed address range. A conservative
// root equal to a block's address keeps that block for another collection.
const START: u32 = 1 << 24;
const END: u32 = !3;

pub(super) struct Addresses {
  free: Vec<Range<u32>>,
}

impl Default for Addresses {
  fn default() -> Self {
    Self {
      free: std::iter::once(START..END).collect(),
    }
  }
}

fn bytes(words: usize) -> u32 {
  u32::try_from(words.max(1))
    .ok()
    .and_then(|n| n.checked_mul(4))
    .expect("allocation exceeds the native address space")
}

impl Addresses {
  // Rebuild the free ranges in one ordered pass after the mark phase.
  // A range skipped by a large allocation can be used after the next sweep.
  pub(super) fn sweep(&mut self, objects: &BTreeMap<u32, Block>) {
    self.free.clear();
    let mut next = START;
    for (&addr, block) in objects {
      if addr > next {
        self.free.push(next..addr);
      }
      next = addr + bytes(block.words.len());
    }
    self.free.push(next..END);
    self.free.reverse();
  }

  pub(super) fn reserve(&mut self, words: usize) -> u32 {
    let size = bytes(words);
    while let Some(slot) = self.free.last_mut() {
      if slot.end - slot.start >= size {
        let address = slot.start;
        slot.start += size;
        return address;
      }
      self.free.pop();
    }
    panic!("native managed address space exhausted");
  }
}

impl Heap {
  pub(super) fn host(&mut self, words: usize) -> u32 {
    self.insert(vec![0; words], true, HOST)
  }
}

pub(crate) fn goo_read_word(address: u32) -> u32 {
  HEAP.with_borrow(|heap| {
    let (&base, block) = heap
      .objects
      .range(..=address)
      .next_back()
      .expect("invalid address");
    let offset = (address - base) as usize;
    let index = offset / 4;
    let shift = (offset % 4) * 8;
    let low = block.words[index];
    // A text pattern may start between word boundaries. Load exactly
    // its four bytes, including any that belong to the following word.
    if shift == 0 {
      low
    } else {
      (low >> shift) | (block.words[index + 1] << (32 - shift))
    }
  })
}

// The calling thread can access a block until the last root is lost and
// a collection runs. Only the generated code or a host with a live handle
// may dereference the result. Unknown handles produce a null pointer.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn goo_data(handle: u32) -> *mut u32 {
  HEAP.with_borrow_mut(|heap| {
    heap
      .objects
      .get_mut(&handle)
      .map_or(std::ptr::null_mut(), |block| block.words.as_mut_ptr())
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn goo_size(handle: u32) -> u32 {
  HEAP.with_borrow(|heap| {
    heap
      .objects
      .get(&handle)
      .map_or(0, |block| bytes(block.words.len()))
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::heap::exports::*;

  #[test]
  fn reads_a_four_byte_window_at_every_alignment() {
    let data = b"abcdefgh";
    let ptr = crate::heap::buffer(data);
    for (i, expected) in data.windows(4).enumerate() {
      assert_eq!(goo_read_word(ptr + 4 + i as u32).to_le_bytes(), expected);
    }
    goo_reset();
  }

  #[test]
  fn addresses_are_logical_and_only_unreachable_ranges_are_reused() {
    goo_reset();
    let first = gc_pin(gc_atomic(8));
    let middle = gc_object(12);
    let last = gc_pin(gc_atomic(16));
    assert_eq!(goo_collect(), 1);
    assert!(goo_data(middle).is_null());
    assert_eq!(gc_pin(gc_object(12)), middle);
    assert_eq!(goo_size(first), 8);
    assert_eq!(goo_size(last), 16);
    assert_ne!(goo_data(first), goo_data(last));
    goo_release(first);
    goo_release(middle);
    assert_eq!(goo_collect(), 2);
    assert_eq!(gc_object(20), first);
    assert_eq!(goo_live(), 2);
    goo_reset();
    assert_eq!(goo_live(), 0);
  }
}
