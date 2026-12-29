//! Compile a complete Goolang package once and emit target artifacts.
//!
//! Use [`Package::load`] for a manifest, directory or member path. A small
//! program can also be compiled directly from memory.
//!
//! ```
//! use goolang::{Package, python, wasm};
//!
//! let package = Package::single(
//!   "fn main() { println(square(7)); }\nfn square(n: i32) -> i32 { n * n }",
//! );
//! let program = package.check().map_err(|err| package.render(&err))?;
//! let module = wasm::emit(&program)?;
//! let bytecode = python::emit_for(&program, python::Version::Py313)?;
//! assert!(module.starts_with(b"\0asm"));
//! assert_eq!(&bytecode[2..4], b"\r\n");
//! # Ok::<(), String>(())
//! ```

mod diagnostic;
mod lexer;
mod link;
mod macros;
pub mod package;
mod parser;
mod primitives;
pub mod syntax;

pub use diagnostic::{Diagnostic, Span, Spanned};
pub use package::{Package, Source};
pub use parser::parse;

pub mod resolve;
pub mod types;

mod check;
pub mod hir;
pub mod ir;
pub mod mir;
pub mod native;
pub mod tilelang;
pub use check::{TestSuite, check};
pub mod python;
pub mod wasm;
