//! Value layouts shared by the compiler and the CPython Wasm host.
//! Only the extension needs the execution engine.

use serde::{Deserialize, Serialize};

#[cfg(feature = "extension")]
mod extension;

pub const DISTRIBUTION: &str = env!("CARGO_PKG_NAME");
/// Keep the installed host in lockstep with the serialized signatures.
pub const REQUIREMENT: &str = concat!(env!("CARGO_PKG_NAME"), "==", env!("CARGO_PKG_VERSION"));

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
