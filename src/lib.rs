//! Goolang's shared compiler frontend.

mod diagnostic;
mod lexer;
mod link;
pub mod package;
mod parser;
pub mod syntax;

pub use diagnostic::{Diagnostic, Span, Spanned};
pub use package::{Package, Source};
pub use parser::parse;

pub mod resolve;
pub mod types;

mod check;
pub mod ir;
pub use check::{TestSuite, check};
pub mod python;
pub mod wasm;
