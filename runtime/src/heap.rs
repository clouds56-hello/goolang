//! Non-moving mark and sweep. Every object owns an aligned allocation.
//! A generated function mirrors its local slots in a reusable root frame.
//! Only exact base addresses are followed. Integer lookalikes can delay
//! reclamation, but arbitrary words are never dereferenced by the collector.

use std::{
  cell::{Cell, RefCell},
  collections::BTreeMap,
};

const MIN_THRESHOLD: usize = 64 * 1024;
const HOST: u32 = u32::MAX;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod native;

#[cfg(target_arch = "wasm32")]
type Frame = u32;
#[cfg(not(target_arch = "wasm32"))]
type Frame = *mut u32;

struct Block {
  words: Vec<u32>,
  trace: bool,
  marked: Cell<bool>,
  pins: u32,
}

impl Block {
  // Mark when queued. Repeated pointers and cycles never add another
  // entry, and atomic objects have no children to visit.
  fn mark<'a>(&'a self, pending: &mut Vec<&'a Block>) {
    if !self.marked.replace(true) && self.trace {
      pending.push(self);
    }
  }
}

#[derive(Default)]
struct Heap {
  objects: BTreeMap<u32, Block>,
  #[cfg(not(target_arch = "wasm32"))]
  addresses: native::Addresses,
  #[cfg(not(target_arch = "wasm32"))]
  foreign: native::Foreign,
  #[cfg(not(target_arch = "wasm32"))]
  resources: native::Resources,
  frames: Vec<Vec<u32>>,
  depth: usize,
  bytes: usize,
  threshold: usize,
  host_buffer: Vec<u32>,
  host_used: usize,
}

thread_local! {
  static HEAP: RefCell<Heap> = RefCell::new(Heap {
    threshold: MIN_THRESHOLD, ..Heap::default()
  });
}

impl Heap {
  fn trace<'a>(&'a self, words: &[u32], pending: &mut Vec<&'a Block>) {
    for &ptr in words {
      if ptr != 0
        && ptr & 3 == 0
        && let Some(block) = self.objects.get(&ptr)
      {
        block.mark(pending);
      }
    }
  }

  fn collect(&mut self) -> u32 {
    // Keep the map intact until the sweep. The stack stores references
    // to distinct blocks, even when a large host buffer repeats a pointer.
    let mut pending = Vec::new();
    self.trace(&self.host_buffer[..self.host_used], &mut pending);
    for frame in &self.frames[..self.depth] {
      self.trace(frame, &mut pending);
    }
    for block in self.objects.values() {
      if block.pins != 0 {
        block.mark(&mut pending);
      }
    }
    while let Some(block) = pending.pop() {
      self.trace(&block.words, &mut pending);
    }
    let initial = self.objects.len();
    self.bytes = 0;
    self.objects.retain(|_, block| {
      let live = block.marked.replace(false);
      if live {
        self.bytes += block.words.len() * 4;
      }
      live
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
      self.addresses.sweep(&self.objects);
      self.foreign.sweep(&self.objects);
      self.resources.sweep(&self.objects);
    }
    self.threshold = MIN_THRESHOLD.max(self.bytes.saturating_mul(2));
    (initial - self.objects.len()) as u32
  }

  fn insert(&mut self, words: Vec<u32>, trace: bool, pins: u32) -> u32 {
    let size = words.len() * 4;
    if self.bytes.saturating_add(size) > self.threshold {
      self.collect();
    }
    self.register(words, trace, pins)
  }

  fn register(&mut self, words: Vec<u32>, trace: bool, pins: u32) -> u32 {
    #[cfg(target_arch = "wasm32")]
    let mut words = words;
    #[cfg(target_arch = "wasm32")]
    let addr = words.as_mut_ptr() as u32;
    #[cfg(not(target_arch = "wasm32"))]
    let addr = self.addresses.reserve(words.len());
    self.bytes += words.len() * 4;
    self.objects.insert(
      addr,
      Block {
        words,
        trace,
        marked: Cell::new(false),
        pins,
      },
    );
    addr
  }

  #[cfg(target_arch = "wasm32")]
  fn host(&mut self, words: usize) -> u32 {
    // A reusable initial page fragment keeps small host inputs contiguous
    // and preserves the original goo_reset / goo_alloc address contract.
    if self.host_buffer.is_empty() {
      self.host_buffer.resize(1024, 0);
    }
    if words <= self.host_buffer.len() - self.host_used {
      let ptr = self.host_buffer[self.host_used..].as_mut_ptr() as u32;
      self.host_used += words;
      ptr
    } else {
      self.insert(vec![0; words], true, HOST)
    }
  }

  fn enter(&mut self, count: usize) -> Frame {
    if self.depth == self.frames.len() {
      self.frames.push(Vec::new());
    }
    let frame = &mut self.frames[self.depth];
    self.depth += 1;
    frame.clear();
    frame.resize(count, 0);
    frame.as_mut_ptr() as Frame
  }
}

pub(crate) fn atomic(words: Vec<u32>) -> u32 {
  HEAP.with_borrow_mut(|h| h.insert(words, false, 0))
}

fn word_count(bytes: u32) -> usize {
  if bytes > 0x7fff_fffc {
    #[cfg(target_arch = "wasm32")]
    core::arch::wasm32::unreachable();
    #[cfg(not(target_arch = "wasm32"))]
    panic!("allocation exceeds the runtime limit");
  }
  (bytes as usize).div_ceil(4).max(1)
}

// These named exports are consumed by the compiler's Wasm linker. The
// exception permits the export attributes only. No raw memory operations
// are needed in Rust.
#[allow(unsafe_code)]
mod exports {
  use super::*;

  #[unsafe(no_mangle)]
  pub extern "C" fn gc_object(bytes: u32) -> u32 {
    let n = word_count(bytes);
    HEAP.with_borrow_mut(|h| h.insert(vec![0; n], true, 0))
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn gc_atomic(bytes: u32) -> u32 {
    atomic(vec![0; word_count(bytes)])
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn gc_enter(count: u32) -> Frame {
    HEAP.with_borrow_mut(|h| h.enter(count as usize))
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn gc_leave() {
    HEAP.with_borrow_mut(|h| h.depth -= 1);
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn gc_pin(ptr: u32) -> u32 {
    HEAP.with_borrow_mut(|h| {
      if let Some(block) = h.objects.get_mut(&ptr) {
        block.pins = block.pins.saturating_add(1);
      }
    });
    ptr
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn goo_release(ptr: u32) {
    HEAP.with_borrow_mut(|h| {
      if let Some(block) = h.objects.get_mut(&ptr)
        && block.pins != HOST
      {
        block.pins = block.pins.saturating_sub(1);
      }
    });
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn goo_alloc(bytes: u32) -> u32 {
    let n = word_count(bytes);
    HEAP.with_borrow_mut(|h| h.host(n))
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn goo_reset() {
    HEAP.with_borrow_mut(|h| {
      h.objects.clear();
      #[cfg(not(target_arch = "wasm32"))]
      {
        h.addresses = native::Addresses::default();
        h.foreign.sweep(&h.objects);
        h.foreign.reset_activity();
        h.resources = native::Resources::default();
      }
      h.depth = 0;
      h.host_buffer.fill(0);
      h.host_used = 0;
      h.bytes = 0;
      h.threshold = MIN_THRESHOLD;
    });
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn goo_live() -> u32 {
    HEAP.with_borrow(|h| h.objects.len() as u32)
  }

  #[unsafe(no_mangle)]
  pub extern "C" fn goo_collect() -> u32 {
    HEAP.with_borrow_mut(Heap::collect)
  }
}

#[cfg(feature = "primitives")]
pub(crate) fn traced(mut words: Vec<u32>, children: Vec<(usize, [u32; 2])>) -> u32 {
  // Register rows and their parent together. A collection in between
  // would miss new pairs that have not yet reached a root frame.
  HEAP.with_borrow_mut(|h| {
    let size = words.len() * 4 + children.len() * 8;
    if h.bytes.saturating_add(size) > h.threshold {
      h.collect();
    }
    for (slot, pair) in children {
      words[slot] = h.register(pair.to_vec(), true, 0);
    }
    h.register(words, true, 0)
  })
}

#[cfg(feature = "primitives")]
pub(crate) fn text_map(
  entries: Vec<(char, Option<char>)>,
  order: impl Iterator<Item = u32>,
) -> u32 {
  // Keep the value strings, pairs and indexed dictionary in one
  // allocation batch. A scalar needs at most two words with its length.
  HEAP.with_borrow_mut(|h| {
    let count = entries.len();
    if h.bytes.saturating_add((1 + count * 6) * 4) > h.threshold {
      h.collect();
    }
    let mut data = Vec::with_capacity(1 + count * 2);
    data.push(count as u32);
    let mut empty = None;
    for (key, replacement) in entries {
      let value = match replacement {
        Some(c) => h.register(
          buffer_words(c.encode_utf8(&mut [0; 4]).as_bytes()),
          false,
          0,
        ),
        None => *empty.get_or_insert_with(|| h.register(vec![0], false, 0)),
      };
      data.push(h.register(vec![key as u32, value], true, 0));
    }
    data.extend(order);
    h.register(data, true, 0)
  })
}

#[cfg(feature = "primitives")]
fn buffer_words(bytes: &[u8]) -> Vec<u32> {
  let mut words = Vec::with_capacity(1 + bytes.len().div_ceil(4));
  words.push(bytes.len() as u32);
  let (full, tail) = bytes.as_chunks::<4>();
  words.extend(full.iter().copied().map(u32::from_ne_bytes));
  if !tail.is_empty() {
    let mut last = [0; 4];
    last[..tail.len()].copy_from_slice(tail);
    words.push(u32::from_ne_bytes(last));
  }
  words
}

#[cfg(feature = "primitives")]
pub(crate) fn buffer(bytes: &[u8]) -> u32 {
  atomic(buffer_words(bytes))
}

#[cfg(feature = "primitives")]
pub(crate) fn split_list(parts: &[&[u8]]) -> u32 {
  buffer_fields(parts, true)
}

#[cfg(feature = "primitives")]
pub(crate) fn buffer_tuple<const N: usize>(parts: [&[u8]; N]) -> u32 {
  buffer_fields(&parts, false)
}

#[cfg(feature = "primitives")]
fn buffer_fields(parts: &[&[u8]], list: bool) -> u32 {
  let words = parts.iter().map(|s| 1 + s.len().div_ceil(4)).sum();
  atomic_fields(parts.iter().map(|bytes| buffer_words(bytes)), words, list)
}

#[cfg(feature = "primitives")]
pub(crate) fn float_pair(a: u64, b: u64) -> u32 {
  let fields = [a, b].into_iter().map(|bits| {
    bits
      .to_ne_bytes()
      .as_chunks::<4>()
      .0
      .iter()
      .copied()
      .map(u32::from_ne_bytes)
      .collect()
  });
  atomic_fields(fields, 4, false)
}

#[cfg(feature = "primitives")]
fn atomic_fields(
  fields: impl ExactSizeIterator<Item = Vec<u32>>,
  payload: usize,
  list: bool,
) -> u32 {
  // A new field is only reachable after its list or tuple reaches the caller.
  // Reserve the entire batch before registering any of the fields.
  HEAP.with_borrow_mut(|h| {
    let slots = usize::from(list) + fields.len();
    let size = (slots + payload) * 4;
    if h.bytes.saturating_add(size) > h.threshold {
      h.collect();
    }
    let mut words = Vec::with_capacity(slots);
    if list {
      words.push(fields.len() as u32);
    }
    for field in fields {
      words.push(h.register(field, false, 0));
    }
    h.register(words, true, 0)
  })
}

#[cfg(feature = "primitives")]
pub(crate) fn indexed(address: u32, count: u32) -> bool {
  HEAP.with_borrow(|h| {
    h.objects
      .get(&address)
      .is_some_and(|block| block.pins != HOST && block.words.len() == count as usize * 2 + 1)
  })
}
