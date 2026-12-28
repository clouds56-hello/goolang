//! A native allocation is represented by one atomic Goo block. Only
//! the owning heap knows its pointer and the library's release function.
//! Release functions must be infallible and cannot reenter Goo or Python.
use super::*;
use std::ffi::c_void;

type Release = extern "C" fn(*mut c_void);

struct Resource {
  ptr: *mut c_void,
  tag: u32,
  release: Release,
}

impl Drop for Resource {
  fn drop(&mut self) {
    (self.release)(self.ptr);
  }
}

#[derive(Default)]
pub(in crate::heap) struct Resources {
  live: BTreeMap<u32, Resource>,
  survivors: usize,
}

impl Resources {
  pub(in crate::heap) fn sweep(&mut self, objects: &BTreeMap<u32, Block>) {
    self.live.retain(|handle, _| objects.contains_key(handle));
    self.survivors = self.live.len();
  }

  pub(super) fn contains(&self, handle: u32) -> bool {
    self.live.contains_key(&handle)
  }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_resource(ptr: *mut c_void, tag: u32, release: Release) -> u32 {
  if ptr.is_null() {
    return 0;
  }
  HEAP.with_borrow_mut(|heap| {
    // A small Goo reference can keep a large external buffer alive.
    if heap.resources.live.len() >= heap.resources.survivors.saturating_mul(2).max(16) {
      heap.collect();
    }
    let handle = heap.insert(vec![0], false, 0);
    heap
      .resources
      .live
      .insert(handle, Resource { ptr, tag, release });
    handle
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_resource_value(handle: u32, tag: u32) -> *mut c_void {
  HEAP.with_borrow(|heap| {
    heap
      .resources
      .live
      .get(&handle)
      .filter(|r| r.tag == tag)
      .map_or(std::ptr::null_mut(), |r| r.ptr)
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::heap::exports::*;
  use std::sync::atomic::{AtomicUsize, Ordering};

  static RELEASED: AtomicUsize = AtomicUsize::new(0);
  extern "C" fn release(_: *mut c_void) {
    RELEASED.fetch_add(1, Ordering::Relaxed);
  }

  #[test]
  fn resources_follow_roots_and_never_enter_callback_snapshots() {
    goo_reset();
    let ptr = std::ptr::dangling_mut::<c_void>();
    assert_eq!(gc_resource(std::ptr::null_mut(), 4, release), 0);
    let saved = gc_pin(gc_resource(ptr, 4, release));
    assert_eq!(gc_resource_value(saved, 4), ptr);
    assert!(gc_resource_value(saved, 3).is_null());
    assert_eq!(callbacks::gc_capture_callback(saved, 400), 0);
    for _ in 0..200 {
      gc_resource(ptr, 4, release);
    }
    goo_collect();
    assert_eq!(RELEASED.load(Ordering::Relaxed), 200);
    gc_suspend();
    assert!(gc_resource_value(saved, 4).is_null());
    gc_resource(ptr, 4, release);
    gc_resume();
    assert_eq!(gc_resource_value(saved, 4), ptr);
    goo_release(saved);
    goo_collect();
    assert!(gc_resource_value(saved, 4).is_null());
    gc_resource(ptr, 4, release);
    goo_reset();
    goo_reset();
    assert_eq!(RELEASED.load(Ordering::Relaxed), 203);
  }
}
