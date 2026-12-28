//! C ABI used by the Goo packages. Every entry point accepts only
//! buffers live for the call and objects created by this same library.
//! An object result transfers one Box to the Goo collector.
use super::*;
use std::{
  panic::{AssertUnwindSafe, catch_unwind},
  slice, str,
};

mod arrays;
mod frames;

#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
  ptr: *const u8,
  len: usize,
}

impl Text {
  // Goo copies the text immediately, before another native call.
  fn from_str(s: &str) -> Self {
    Self {
      ptr: s.as_ptr(),
      len: s.len(),
    }
  }

  // Goo int is unbounded. Round-tripping through double would lose
  // precision. This buffer remains live through the immediate Goo copy.
  fn integer(value: i128) -> Self {
    use std::{cell::RefCell, fmt::Write};
    thread_local! { static DECIMAL:RefCell<String> = const { RefCell::new(String::new()) }; }
    DECIMAL.with_borrow_mut(|s| {
      s.clear();
      write!(s, "{value}").unwrap();
      Self::from_str(s)
    })
  }

  fn as_str(&self) -> Result<&str> {
    // SAFETY: Input text is read-only UTF-8 owned by a rooted Goo object.
    let bytes = unsafe { slice::from_raw_parts(self.ptr, self.len) };
    str::from_utf8(bytes).map_err(|_| Error::Value("invalid UTF-8"))
  }
}

fn integer(s: &str) -> Result<Number> {
  s.parse::<i128>()
    .map(Number::Int)
    .map_err(|_| Error::Overflow)
}

fn run(f: impl FnOnce() -> Result<()>) -> i32 {
  match catch_unwind(AssertUnwindSafe(f)) {
    Ok(Ok(())) => 0,
    Ok(Err(error)) => error.status(),
    Err(_) => Error::Internal.status(),
  }
}

// Only the generated entry points may turn incoming C pointers into
// temporary typed slices. The library never stores any of these slices.
macro_rules! input {
  ($ptr:ident, $len:ident) => {{
    // SAFETY: Goo supplies an aligned readable array of this length.
    unsafe { slice::from_raw_parts($ptr, $len) }
  }};
}

macro_rules! text {
  ($ptr:ident, $len:ident) => {
    str::from_utf8(input!($ptr, $len)).map_err(|_| Error::Value("invalid UTF-8"))?
  };
}

macro_rules! release {
  ($name:ident, $ty:ty) => {
    #[unsafe(no_mangle)]
    extern "C" fn $name(ptr: *mut $ty) {
      // SAFETY: Each release consumes one allocation created by object!.
      unsafe {
        drop(Box::from_raw(ptr));
      }
    }
  };
}

// #[native(status)] has one final output parameter except for unit.
// Assign that slot only after all validation and computation succeed.
macro_rules! checked {
  (fn $name:ident($($arg:ident : $ty:ty),* $(,)?) -> $ret:ty $body:block) => {
    #[unsafe(no_mangle)]
    extern "C" fn $name($($arg: $ty,)* out: &mut std::mem::MaybeUninit<$ret>) -> i32 {
      run(|| {
        out.write($body);
        Ok(())
      })
    }
  };
}

macro_rules! object {
  (fn $name:ident($($arg:ident : $ty:ty),* $(,)?) -> $ret:ty $body:block) => {
    checked! { fn $name($($arg: $ty),*) -> *mut $ret {
      Box::into_raw(Box::new($body))
    }}
  };
}

use {checked, input, object, release, text};
