//! Values are shared by the compiler and the runtime. Only the wasm32
//! build supplies a collector and the low-level entry points for generated code.

#![deny(unsafe_code)]

#[cfg(target_arch = "wasm32")]
mod heap;

/// Public host functions provided by every WebAssembly module.
pub const HOST_FUNCTIONS: &[&str] = &[
  "goo_alloc",
  "goo_reset",
  "goo_collect",
  "goo_live",
  "goo_release",
];

#[cfg(all(target_arch = "wasm32", feature = "primitives"))]
mod evaluate;
mod scalar;

/// First code point of every Unicode 16.0 decimal digit group.
pub const DECIMAL_ZEROES: &[u32] = include!(concat!(env!("OUT_DIR"), "/decimal.rs"));

pub use scalar::{Access, Collection, Kind, Operation, Primitive, Scalar, Sequence, Table};
pub use scalar::{MAX_BYTES as MAX_SCALAR_BYTES, text_escapes};
