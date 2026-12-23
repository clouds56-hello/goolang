//! Values shared by the compiler and the runtime. Wasm and native
//! artifacts also include a collector and the low-level entry points.

#![deny(unsafe_code)]

#[cfg(any(not(compiler_host), feature = "native"))]
mod heap;

/// Public host functions provided by every WebAssembly module.
pub const HOST_FUNCTIONS: &[&str] = &[
  "goo_alloc",
  "goo_reset",
  "goo_collect",
  "goo_live",
  "goo_release",
];

#[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
pub mod casing;
pub mod character;
mod exception;
pub use exception::ExceptionKind;
#[cfg(any(all(not(compiler_host), feature = "primitives"), feature = "native"))]
mod evaluate;
pub mod hex;
mod scalar;
pub mod translation;

/// First code point of every Unicode 16.0 decimal digit group.
pub const DECIMAL_ZEROES: &[u32] = include!(concat!(env!("OUT_DIR"), "/decimal.rs"));

#[cfg(compiler_host)]
pub use scalar::FormatSpec;
pub use scalar::{
  Access, Collection, Divmod, FieldFormat, Hex, HexOutput, IntegerBytes, IntegerFormat, Kind,
  ModularPower, Operation, Primitive, Scalar, Sequence, Table, Text, TextMethod, TextPattern,
  TextSource,
};

/// Limit the number of separately allocated fields in a single split.
pub const MAX_SPLIT_PARTS: usize = 1 << 20;
pub use scalar::{MAX_BYTES as MAX_SCALAR_BYTES, text_escapes};

/// Single line separators. Both forms also count CRLF as one ending.
pub fn line_breaks(unicode: bool) -> &'static [char] {
  if unicode {
    &[
      '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]
  } else {
    &['\n', '\r']
  }
}
