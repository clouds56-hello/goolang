//! Value layouts shared by the compiler and the embedded Wasm host.
//! Only the private CPython extension needs the execution engine.

use serde::{Deserialize, Serialize};

#[cfg(feature = "extension")]
mod extension;

#[derive(Serialize, Deserialize)]
pub struct Signature {
  pub params: Vec<Layout>,
  pub result: Layout,
}

#[derive(Serialize, Deserialize)]
pub enum Layout {
  Unit,
  Bool,
  I32,
  Int,
  Float,
  Complex,
  Str,
  Bytes,
  List(Box<Self>),
  Tuple(Vec<Self>),
}
