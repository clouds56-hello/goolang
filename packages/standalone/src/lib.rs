//! Numeric storage and Polars execution shared by the Goo and Python frontends.
mod array;
mod ffi;
mod layout;
mod linalg;
mod mask;
mod math;
mod ops;
mod product;
mod table;

pub use array::{Array, DType, Number};
pub use linalg::{LeastSquares, lstsq, solve};
pub use mask::Compare;
pub use math::{FloatingPoint, Unary};
pub use ops::{Binary, Join, Reduction};
pub use table::{Cell, Column, Expression, Frame, Plan};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
  Value(&'static str),
  CopyRequired(&'static str),
  LinearAlgebra(&'static str),
  Index,
  Key(String),
  Type(&'static str),
  Overflow,
  Unsupported(&'static str),
  Table(polars::error::PolarsError),
  Internal,
}

impl Error {
  /// Polars preserves an io::Error's payload across worker threads,
  /// including when it attaches the failed expression to the diagnostic.
  pub fn callback_error<E: std::error::Error + 'static>(&self) -> Option<&E> {
    if let Self::Table(polars::error::PolarsError::IO { error, .. }) = self {
      error.get_ref()?.downcast_ref()
    } else {
      None
    }
  }

  pub fn status(&self) -> i32 {
    match self {
      Self::Value(_) | Self::CopyRequired(_) | Self::LinearAlgebra(_) => 1,
      Self::Index => 2,
      Self::Key(_) => 3,
      Self::Type(_) => 4,
      Self::Overflow => 5,
      Self::Unsupported(_) => 6,
      Self::Table(_) | Self::Internal => 7,
    }
  }
}

impl std::fmt::Display for Error {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Value(s)
      | Self::CopyRequired(s)
      | Self::LinearAlgebra(s)
      | Self::Type(s)
      | Self::Unsupported(s) => f.write_str(s),
      Self::Key(s) => write!(f, "unknown column {s:?}"),
      Self::Index => f.write_str("index out of bounds"),
      Self::Overflow => f.write_str("integer or shape exceeds the native type limits"),
      Self::Table(e) => e.fmt(f),
      Self::Internal => f.write_str("native computation failed"),
    }
  }
}

impl std::error::Error for Error {}

impl From<polars::error::PolarsError> for Error {
  fn from(err: polars::error::PolarsError) -> Self {
    use polars::error::PolarsError::*;
    match err.context_trace() {
      ColumnNotFound(key) => Self::Key(key.to_string()),
      OutOfBounds(_) => Self::Index,
      other => Self::Table(other),
    }
  }
}
