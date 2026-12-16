//! Goolang's shared compiler frontend.

mod diagnostic;
mod lexer;
mod parser;
pub mod syntax;

pub use diagnostic::{Diagnostic, Span, Spanned};
pub use parser::parse;
