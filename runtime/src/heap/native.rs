//! A logical byte address keeps the evaluator and aggregate layouts
//! identical on 32- and 64-bit hosts. Blocks themselves stay in their
//! original Vec allocations. The native code never truncates a pointer.

use super::*;
use std::ops::Range;

mod callbacks;
mod resources;
pub(super) use resources::Resources;

// Leave small integers outside the managed address range. A conservative
// root equal to a block's address keeps that block for another collection.
const START: u32 = 1 << 24;
const END: u32 = !3;

// A Python callback can enter another function in this same shared
// object. Suspend the outer heap, including its root frames and pending
// destructors. Moving a Heap keeps each Vec allocation at its old address.
thread_local! {
  static SUSPENDED: RefCell<Vec<Heap>> = const { RefCell::new(Vec::new()) };
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_suspend() {
  let outer = HEAP.replace(Heap {
    threshold: MIN_THRESHOLD,
    ..Heap::default()
  });
  SUSPENDED.with_borrow_mut(|stack| stack.push(outer));
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_resume() {
  let outer = SUSPENDED.with_borrow_mut(|stack| stack.pop().expect("no suspended Goo activation"));
  HEAP.set(outer);
}

// A handled Python error may skip generated C frames. Keep the frame
// containing the handler and all of its callers rooted, including any
// writes made before the exception.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_depth() -> usize {
  HEAP.with_borrow(|heap| heap.depth)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_unwind(depth: usize) {
  HEAP.with_borrow_mut(|heap| {
    assert!(depth <= heap.depth);
    heap.depth = depth;
  });
}

// An opaque pointer is owned by the embedding code. Scan just the Goo
// handle. Finalizers can reenter a language runtime, so return dead
// references to C only after the collector has released its borrow.
#[derive(Default)]
pub(super) struct Foreign {
  live: BTreeMap<u32, usize>,
  released: Vec<usize>,
  survivors: usize,
  activity: usize,
  retired: usize,
}

impl Foreign {
  pub(super) fn reset_activity(&mut self) {
    self.activity = 0;
    self.retired = 0;
  }

  pub(super) fn sweep(&mut self, objects: &BTreeMap<u32, Block>) {
    self.live.retain(|handle, value| {
      let keep = objects.contains_key(handle);
      if !keep {
        self.released.push(*value);
      }
      keep
    });
    // A four-byte Goo handle can refer to a large tensor or autograd
    // graph. Collect on foreign reference pressure as well as Goo bytes.
    self.survivors = self.live.len();
  }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_foreign(value: usize) -> u32 {
  HEAP.with_borrow_mut(|heap| {
    if heap.foreign.live.len() >= heap.foreign.survivors.saturating_mul(2).max(64) {
      heap.collect();
    }
    let handle = heap.insert(vec![0], false, 0);
    heap.foreign.activity = heap.foreign.activity.saturating_add(1);
    heap.foreign.live.insert(handle, value);
    handle
  })
}

// A sweep inside a call may still see its large temporaries. Check
// again at a branch or loop boundary after the call. Count all Python
// activity since the previous poll that collected, even across regular
// sweeps. Skip the scan if direct releases already covered that work.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_poll_foreign() -> u32 {
  HEAP.with_borrow_mut(|heap| {
    if heap.foreign.retired >= heap.foreign.activity {
      heap.foreign.reset_activity();
      return 0;
    }
    // Amortize tracing over both foreign survivors and the rest of
    // the heap. Short calls still get a small fixed grace period.
    let interval = (heap.foreign.survivors / 2)
      .max(heap.objects.len() / 32)
      .max(16);
    if heap.foreign.activity >= interval {
      heap.foreign.reset_activity();
      heap.collect();
      1
    } else {
      0
    }
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_foreign_value(handle: u32) -> usize {
  HEAP.with_borrow(|heap| heap.foreign.live.get(&handle).copied().unwrap_or(0))
}

// The native emitter only consumes a fresh, unaliased Python temporary
// after its final use. Return its reference to C for destruction outside
// the heap borrow. All other handles still go through tracing.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_take_foreign(handle: u32) -> usize {
  HEAP.with_borrow_mut(|heap| {
    let std::collections::btree_map::Entry::Occupied(block) = heap.objects.entry(handle) else {
      return 0;
    };
    if block.get().pins != 0 {
      return 0;
    }
    let Some(value) = heap.foreign.live.remove(&handle) else {
      return 0;
    };
    debug_assert_eq!(block.get().words.len(), 1);
    block.remove();
    heap.foreign.retired = heap.foreign.retired.saturating_add(1);
    heap.bytes -= 4;
    heap.addresses.free.push(handle..handle + 4);
    value
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_take_released() -> usize {
  HEAP.with_borrow_mut(|heap| heap.foreign.released.pop().unwrap_or(0))
}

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
        // An immediately released handle can push another range before
        // the next allocation. Do not bury an empty range underneath it.
        if slot.start == slot.end {
          self.free.pop();
        }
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

// An aligned span in a single allocation. Resolve its logical address
// once. The slice cannot escape this borrow or survive a collection.
pub(crate) fn with_words<R>(address: u32, count: usize, visit: impl FnOnce(&[u32]) -> R) -> R {
  debug_assert_eq!(address % 4, 0);
  HEAP.with_borrow(|heap| {
    let (&base, block) = heap
      .objects
      .range(..=address)
      .next_back()
      .expect("invalid address");
    let start = (address - base) as usize / 4;
    visit(&block.words[start..start + count])
  })
}

// Shift in address order, then restore the native word representation.
fn unaligned_word(first: u32, second: u32, shift: u32) -> u32 {
  u32::from_le((first.to_le() >> shift) | (second.to_le() << (32 - shift)))
}

// Return a length-prefixed copy of the visible bytes. A view can begin
// or end in the middle of a word. Never read beyond its owner's padding.
pub(crate) fn copy_buffer(start: u32, len: u32) -> Vec<u32> {
  if len == 0 {
    return vec![0];
  }
  let skip = start % 4;
  let count = (len as usize).div_ceil(4);
  let span = (skip as usize + len as usize).div_ceil(4);
  let mut result = Vec::with_capacity(1 + count);
  result.push(len);
  with_words(start - skip, span, |words| {
    if skip == 0 {
      result.extend_from_slice(words);
    } else {
      let shift = skip * 8;
      for pair in words.windows(2) {
        result.push(unaligned_word(pair[0], pair[1], shift));
      }
      if span == count {
        result.push(unaligned_word(words[span - 1], 0, shift));
      }
    }
  });
  // Mask out any bytes from the owner beyond the end of the slice.
  if !len.is_multiple_of(4) {
    result[count] &= u32::from_le((1 << (8 * (len % 4))) - 1);
  }
  result
}

pub(crate) fn goo_read_word(address: u32) -> u32 {
  let shift = (address % 4) * 8;
  if shift == 0 {
    return with_words(address, 1, |words| words[0]);
  }
  // An unaligned text pattern may span exactly two adjacent words.
  with_words(address & !3, 2, |words| {
    unaligned_word(words[0], words[1], shift)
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
  fn handling_an_exception_releases_only_skipped_root_frames() {
    goo_reset();
    gc_enter(1);
    let depth = gc_depth();
    let outer = gc_foreign(1);
    HEAP.with_borrow_mut(|heap| heap.frames[0][0] = outer);
    gc_enter(1);
    let inner = gc_foreign(2);
    HEAP.with_borrow_mut(|heap| heap.frames[1][0] = inner);
    gc_enter(3);
    assert_eq!(goo_collect(), 0);
    gc_unwind(depth);
    assert_eq!(goo_collect(), 1);
    assert_eq!(gc_take_released(), 2);
    assert_eq!(gc_foreign_value(outer), 1);
    gc_leave();
    assert_eq!(goo_collect(), 1);
    assert_eq!(gc_take_released(), 1);
    goo_reset();
  }

  #[test]
  fn nested_heap_scopes_do_not_share_roots_or_pending_releases() {
    goo_reset();
    let handle = gc_pin(gc_foreign(12));
    gc_foreign(13);
    goo_collect();
    gc_suspend();
    assert_eq!(goo_live(), 0);
    assert_eq!(gc_take_released(), 0);
    assert_eq!(gc_foreign(14), handle);
    gc_suspend();
    assert_eq!(gc_foreign_value(handle), 0);
    gc_resume();
    assert_eq!(gc_foreign_value(handle), 14);
    goo_reset();
    assert_eq!(gc_take_released(), 14);
    gc_resume();
    assert_eq!(gc_foreign_value(handle), 12);
    assert_eq!(gc_take_released(), 13);
    goo_reset();
    assert_eq!(gc_take_released(), 12);
  }

  #[test]
  fn foreign_references_follow_roots_and_release_exactly_once() {
    goo_reset();
    let keep = gc_pin(gc_foreign(123));
    let dead = gc_foreign(456);
    assert_eq!(goo_collect(), 1);
    assert_eq!(gc_foreign_value(keep), 123);
    assert_eq!(gc_foreign_value(dead), 0);
    assert_eq!(gc_take_released(), 456);
    assert_eq!(gc_take_released(), 0);
    let reused = gc_pin(gc_foreign(789));
    assert_eq!(dead, reused);
    for i in 0..128 {
      gc_foreign(i + 1000);
    }
    assert!(goo_live() < 128);
    assert_eq!(gc_foreign_value(reused), 789);
    goo_reset();
    let mut freed = std::iter::from_fn(|| std::num::NonZeroUsize::new(gc_take_released()))
      .map(|v| v.get())
      .collect::<Vec<_>>();
    freed.sort_unstable();
    assert_eq!(
      freed,
      [123, 789].into_iter().chain(1000..1128).collect::<Vec<_>>()
    );
  }

  #[test]
  fn temporary_handles_reuse_storage_without_another_finalizer() {
    goo_reset();
    let pinned = gc_pin(gc_foreign(99));
    let first = gc_foreign(1);
    for i in 1..=1000 {
      let handle = if i == 1 { first } else { gc_foreign(i) };
      assert_eq!(handle, first);
      assert_eq!(gc_take_foreign(handle), i);
      assert_eq!(gc_take_foreign(handle), 0);
    }
    assert_eq!(gc_take_foreign(pinned), 0);
    assert_eq!(gc_foreign_value(pinned), 99);
    HEAP.with_borrow(|heap| {
      assert_eq!(heap.bytes, 4);
      assert_eq!(heap.addresses.free.len(), 2);
    });
    assert_eq!(gc_take_released(), 0);
    goo_reset();
    assert_eq!(gc_take_released(), 99);
    assert_eq!(gc_take_released(), 0);
    assert_eq!(gc_poll_foreign(), 0);
  }

  #[test]
  fn foreign_polls_revisit_returned_frames_and_protect_callers() {
    goo_reset();
    gc_enter(1);
    let keep = gc_foreign(100);
    HEAP.with_borrow_mut(|heap| heap.frames[0][0] = keep);
    gc_enter(24);
    for i in 0..24 {
      let temp = gc_foreign(i + 1);
      HEAP.with_borrow_mut(|heap| heap.frames[1][i] = temp);
    }
    assert_eq!(goo_collect(), 0);
    gc_leave();
    assert_eq!(gc_poll_foreign(), 1);
    assert_eq!(gc_poll_foreign(), 0);
    assert_eq!(gc_foreign_value(keep), 100);
    assert_eq!(goo_live(), 1);
    assert_eq!((0..24).map(|_| gc_take_released()).sum::<usize>(), 300);
    assert_eq!(gc_take_released(), 0);
    gc_leave();
    for i in 1..=1000 {
      assert_eq!(gc_take_foreign(gc_foreign(i)), i);
    }
    assert_eq!(gc_poll_foreign(), 0);
    goo_reset();
    assert_eq!(gc_take_released(), 100);
  }

  #[test]
  fn reads_a_four_byte_window_at_every_alignment() {
    let data = b"abcdefgh";
    let ptr = crate::heap::buffer(data);
    for (i, expected) in data.windows(4).enumerate() {
      assert_eq!(goo_read_word(ptr + 4 + i as u32).to_ne_bytes(), expected);
    }
    goo_reset();
  }

  #[test]
  fn native_buffer_copies_match_fresh_buffers_at_every_alignment() {
    goo_reset();
    for n in 0..=77 {
      let data: Vec<u8> = (0..n).map(|i| (i * 113 + 17) as u8).collect();
      let owner = gc_pin(crate::heap::buffer(&data));
      for start in 0..=n {
        for end in start..=n {
          assert_eq!(
            copy_buffer(owner + 4 + start as u32, (end - start) as u32),
            crate::heap::buffer_words(&data[start..end]),
            "{start}..{end} of {n}"
          );
        }
      }
      goo_release(owner);
      goo_collect();
      assert_eq!(goo_live(), 0);
    }
  }

  #[test]
  fn native_octet_searches_mask_both_ends_of_short_view_windows() {
    use crate::{Text, TextMethod, TextPattern, TextSource, evaluate::gc_eval};

    goo_reset();
    let data = b"xx\xffx\xff\xff12345678\xff9xx\xffx";
    let owner = gc_pin(crate::heap::buffer(data));
    for shift in 0..4 {
      let bytes = &data[shift..];
      let view = gc_pin(crate::heap::atomic(vec![
        bytes.len() as u32,
        owner,
        shift as u32,
      ]));
      for start in 0..=bytes.len() {
        for end in start..=bytes.len() {
          for ch in [0, b'x', 255] {
            let slice = &bytes[start..end];
            for (method, result) in [
              (TextMethod::Find, slice.iter().position(|&b| b == ch)),
              (TextMethod::RFind, slice.iter().rposition(|&b| b == ch)),
            ] {
              let code = Text {
                method,
                source: TextSource::View,
                pattern: TextPattern::I32,
              }
              .encode();
              let index = result.map_or(u32::MAX, |i| (i + start) as u32);
              assert_eq!(
                gc_eval(code, view, u32::from(ch), start as u32, end as i32),
                (1u64 << 32) | u64::from(index)
              );
            }
          }
        }
      }
      goo_release(view);
    }
    goo_release(owner);
    goo_collect();
    assert_eq!(goo_live(), 0);
  }

  #[test]
  fn native_scans_exclude_view_padding_and_span_block_edges() {
    use crate::{Text, TextMethod, TextPattern, TextSource, evaluate::gc_eval};

    goo_reset();
    let existing = gc_pin(crate::heap::buffer(b"\r\n"));
    let success = 1u64 << 32;
    let mut scan = Text {
      method: TextMethod::Count,
      source: TextSource::View,
      pattern: TextPattern::Sequence,
    };
    for start in 0..4 {
      let size = 131079;
      let mut bytes = vec![b'\n'; start + size + 3];
      bytes[start..start + size].fill(0);
      let at = start + 65535;
      bytes[at..at + 4].copy_from_slice(b"\r\n\r\n");
      let owner = gc_pin(crate::heap::buffer(&bytes));
      let view = gc_pin(crate::heap::atomic(vec![size as u32, owner, start as u32]));
      goo_collect();
      scan.pattern = TextPattern::Sequence;
      for (method, result) in [
        (TextMethod::Count, 2),
        (TextMethod::Find, 65535),
        (TextMethod::RFind, 65537),
      ] {
        scan.method = method;
        assert_eq!(
          gc_eval(scan.encode(), view, existing, 0, i32::MAX),
          success + result
        );
      }
      scan.pattern = TextPattern::I32;
      scan.method = TextMethod::Count;
      for tail in 0..4 {
        let end = (size - tail) as i32;
        let count = |byte| gc_eval(scan.encode(), view, byte, 0, end);
        assert_eq!(count(10), success + 2);
        assert_eq!(count(0), success + end as u64 - 4);
      }
      goo_release(view);
      goo_release(owner);
    }
    goo_release(existing);
    goo_collect();
    assert_eq!(goo_live(), 0);
  }

  #[test]
  fn native_width_counts_scalars_after_partial_words() {
    use crate::{Text, TextMethod, evaluate::gc_eval};

    goo_reset();
    let empty = gc_pin(crate::heap::buffer(b""));
    let text = "a水🌕ß".repeat(14000);
    let data = gc_pin(crate::heap::buffer(text.as_bytes()));
    let code = Text::new(TextMethod::Count, true).encode();
    for first in 0..8 {
      for last in 0..8 {
        let end = 56000 - last;
        let count = gc_eval(code, data, empty, first, end);
        assert_eq!(count, (1u64 << 32) + (end as u32 - first + 1) as u64);
      }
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
