//! A Python callable can outlive the creating activation and run on a
//! different Python thread. Freeze just the closure's reachable blocks.
//! The opaque image uses logical addresses only. Keep foreign references
//! in the Python callable's GC-visible tuple, never as hidden pointers.

use super::*;
use std::collections::BTreeSet;

impl Heap {
  fn callback_image(&self, root: u32, max_words: usize) -> Option<Vec<u32>> {
    // Queue each traced block once. A million integers in a list need
    // one pending slice, even when some look like managed addresses.
    let mut pending = vec![std::slice::from_ref(&root)];
    let mut seen = BTreeSet::new();
    let mut length = 2usize;
    while let Some(words) = pending.pop() {
      for &address in words {
        if address < START || address & 3 != 0 {
          continue;
        }
        if let Some(block) = self.objects.get(&address)
          && seen.insert(address)
        {
          // A Python callback may outlive this heap and run on another
          // thread. Opaque native objects have no serialization contract.
          if self.resources.contains(address) {
            return None;
          }
          let foreign = usize::from(self.foreign.live.contains_key(&address));
          length = length.checked_add(3 + foreign + block.words.len())?;
          if length > max_words {
            return None;
          }
          if block.trace {
            pending.push(&block.words);
          }
        }
      }
    }
    // Header, ordered foreign handle slots, then the blocks. Sharing and
    // cycles survive without rewriting words that could also be integers.
    let mut image = Vec::new();
    image.try_reserve_exact(length).ok()?;
    image.extend([root, 0]);
    image.extend(
      seen
        .iter()
        .filter(|h| self.foreign.live.contains_key(h))
        .copied(),
    );
    image[1] = (image.len() - 2) as u32;
    for address in seen {
      let block = &self.objects[&address];
      image.extend([address, u32::from(block.trace), block.words.len() as u32]);
      image.extend_from_slice(&block.words);
    }
    debug_assert_eq!(length, image.len());
    Some(image)
  }

  fn restore_callback(&mut self, image: &[u32]) -> u32 {
    // Only the private image produced by callback_image in this same
    // loaded artifact is accepted. The caller has isolated the heap.
    assert!(self.objects.is_empty() && self.foreign.live.is_empty());
    self.bytes = 0;
    let mut data = &image[2 + image[1] as usize..];
    while !data.is_empty() {
      let (words, rest) = data[3..].split_at(data[2] as usize);
      self.objects.insert(
        data[0],
        Block {
          words: words.to_vec(),
          trace: data[1] != 0,
          pins: 0,
          marked: Cell::new(false),
        },
      );
      self.bytes += 4 * words.len();
      data = rest;
    }
    self.addresses.sweep(&self.objects);
    self.threshold = MIN_THRESHOLD.max(self.bytes.saturating_mul(2));
    image[0]
  }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_capture_callback(root: u32, max_bytes: u32) -> u32 {
  HEAP.with_borrow_mut(|heap| {
    let Some(image) = heap.callback_image(root, max_bytes as usize / 4) else {
      return 0;
    };
    // The original closure must stay live until Python has its own copy.
    let size = bytes(image.len());
    let fits = |heap: &Heap| heap.addresses.free.iter().any(|r| r.end - r.start >= size);
    if !fits(heap) {
      heap.collect();
      if !fits(heap) {
        return 0;
      }
    }
    heap.insert(image, false, 0)
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_restore_callback(copy: u32) -> u32 {
  HEAP.with_borrow_mut(|heap| {
    let image = heap.objects.remove(&copy).expect("missing callback image");
    heap.restore_callback(&image.words)
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_attach_callback(handle: u32, value: usize) {
  HEAP.with_borrow_mut(|heap| {
    assert!(heap.objects.contains_key(&handle));
    heap.foreign.live.insert(handle, value);
  });
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::heap::exports::*;

  #[test]
  fn callback_images_preserve_cycles_and_skip_unrelated_and_atomic_words() {
    goo_reset();
    let unused = gc_pin(gc_foreign(91));
    let object = gc_foreign(92);
    let payload = atomic(vec![unused, 123]);
    let root = gc_pin(gc_object(16));
    let link = gc_object(12);
    HEAP.with_borrow_mut(|h| {
      h.objects.get_mut(&root).unwrap().words = vec![42, link, link, payload];
      h.objects.get_mut(&link).unwrap().words = vec![root, object, payload];
    });
    // Two header words, one foreign slot and four blocks with ten words.
    let size = (2 + 1 + 3 * 4 + 10) * 4;
    assert_eq!(gc_capture_callback(root, size - 1), 0);
    let image = gc_capture_callback(root, size);
    let words = HEAP.with_borrow(|h| h.objects[&image].words.clone());
    assert_eq!(words[..3], [root, 1, object]);
    for value in [93, 94] {
      gc_suspend();
      let copy = atomic(words.clone());
      assert_eq!(gc_pin(gc_restore_callback(copy)), root);
      gc_attach_callback(object, value);
      assert_eq!(goo_live(), 4);
      assert_eq!(goo_collect(), 0);
      assert_eq!(gc_foreign_value(unused), 0);
      assert_eq!(gc_foreign_value(object), value);
      // A fresh block may fill the gap left by the unused reference.
      assert_eq!(gc_object(4), unused);
      assert_eq!(goo_read_word(link), root);
      assert_eq!(goo_read_word(payload + 4), 123);
      assert_eq!(goo_read_word(root + 8), link);
      goo_release(root);
      assert_eq!(goo_collect(), 5);
      assert_eq!(gc_take_released(), value);
      assert_eq!(gc_take_released(), 0);
      gc_resume();
    }
    assert_eq!(gc_foreign_value(object), 92);
    assert_eq!(gc_foreign_value(unused), 91);
    goo_reset();
    let mut released = [gc_take_released(), gc_take_released()];
    released.sort();
    assert_eq!(released, [91, 92]);
  }
}
