//! Share diagnostic constants between constant folding and the evaluator.
//! A change to the wording must preserve the runtime exception class.

pub(crate) const ZERO: &str = "division by zero";
pub(crate) const TOO_LARGE: &str = "scalar value exceeds the resource limit";
pub(crate) const I32_RANGE: &str = "integer outside the i32 range";
pub(crate) const DIV_OVERFLOW: &str = "division overflow";
pub(crate) const DIV_FLOAT: &str = "integer division result is too large for float";
pub(crate) const MAGNITUDE: &str = "complex magnitude outside the float range";
pub(crate) const INT_TO_FLOAT: &str = "integer too large for float";
pub(crate) const INFINITE_INT: &str = "cannot convert infinity to int";
pub(crate) const INFINITE_ROUND: &str = "cannot round a nonfinite float to int (infinity)";
pub(crate) const ROUND_RANGE: &str = "rounded value outside the float range";
pub(crate) const BYTE_WIDTH: &str = "integer does not fit the requested byte representation";
pub(crate) const HEX_FLOAT: &str = "hexadecimal float outside the finite range";
pub(crate) const ORD_TEXT: &str = "ord requires exactly one Unicode scalar";
pub(crate) const ORD_BYTES: &str = "ord requires exactly one byte";
pub(crate) const UTF8: &str = "invalid UTF-8";

#[cfg(any(all(not(compiler_host), feature = "primitives"), feature = "native"))]
pub(crate) fn exception(reason: &str) -> crate::ExceptionKind {
  use crate::ExceptionKind::*;
  match reason {
    ZERO => ZeroDivisionError,
    UTF8 => UnicodeDecodeError,
    ORD_TEXT | ORD_BYTES => TypeError,
    TOO_LARGE | I32_RANGE | DIV_OVERFLOW | DIV_FLOAT | MAGNITUDE | INT_TO_FLOAT | INFINITE_INT
    | INFINITE_ROUND | ROUND_RANGE | BYTE_WIDTH | HEX_FLOAT => OverflowError,
    _ => ValueError,
  }
}
