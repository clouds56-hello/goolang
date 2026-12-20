//! Map source operations to the shared typed scalar implementation.

use crate::{
  Diagnostic, Span,
  syntax::{Binary, FieldConversion, FormatPart, Unary},
  types::Ty,
};
use goo_runtime::{Kind, Operation, Scalar};

pub(crate) fn field_conversion(part: &FormatPart) -> Operation {
  match part.conversion {
    Some(FieldConversion::Repr) => Operation::Repr,
    Some(FieldConversion::Ascii) => Operation::EscapeAscii,
    Some(FieldConversion::Display) | None => Operation::ToStr,
  }
}

// An explicit conversion runs before formatting, even when the
// original value is a number. Constants and dynamic fields agree.
pub(crate) fn field_format(
  part: &FormatPart,
  kind: Option<Kind>,
) -> Result<Option<goo_runtime::FieldFormat>, Diagnostic> {
  let Some(spec) = &part.spec else {
    return Ok(None);
  };
  let kind = if part.conversion.is_some() {
    Kind::Str
  } else {
    kind.ok_or_else(|| {
      spec.span.error(
        "format requires text, an integer, a float or a complex number, use `!s` for display",
      )
    })?
  };
  spec
    .value
    .resolve(kind)
    .map(Some)
    .map_err(|e| spec.span.error(e))
}

pub(crate) fn format_arity(count: usize, span: Span) -> Result<usize, Diagnostic> {
  match count {
    1 | 2 => Ok(count),
    _ => Err(span.error(format!("`format` expects 1 or 2 arguments, got {count}"))),
  }
}

impl Binary {
  pub(crate) fn is_comparison(self) -> bool {
    matches!(
      self,
      Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
    )
  }

  pub(crate) fn primitive(self) -> Option<Operation> {
    use Operation as Op;
    Some(match self {
      Self::Add => Op::Add,
      Self::Sub => Op::Sub,
      Self::Mul => Op::Mul,
      Self::Div => Op::Div,
      Self::Rem => Op::Rem,
      Self::Pow => Op::Pow,
      Self::Shl => Op::Shl,
      Self::Shr => Op::Shr,
      Self::BitAnd => Op::BitAnd,
      Self::BitOr => Op::BitOr,
      Self::BitXor => Op::BitXor,
      Self::Eq => Op::Eq,
      Self::Ne => Op::Ne,
      Self::Lt => Op::Lt,
      Self::Le => Op::Le,
      Self::Gt => Op::Gt,
      Self::Ge => Op::Ge,
      Self::In | Self::And | Self::Or => return None,
    })
  }
}

impl Unary {
  pub(crate) fn primitive(self) -> Option<Operation> {
    match self {
      Self::Neg => Some(Operation::Neg),
      Self::BitNot => Some(Operation::Invert),
      Self::Not => None,
    }
  }
}

pub(crate) const DEFAULT_TAB_SIZE: i32 = 8;

pub(crate) fn check_text_arity(
  method: goo_runtime::TextMethod,
  count: usize,
  span: Span,
) -> Result<(), Diagnostic> {
  let name = method.name();
  let arity = method.arity();
  if !arity.contains(&count) {
    let expected = match (arity.start(), arity.end()) {
      (a, b) if a == b => a.to_string(),
      (a, b) => format!("{a} to {b}"),
    };
    return Err(span.error(format!(
      "`{name}` expects {expected} arguments including the receiver, got {count}"
    )));
  }
  Ok(())
}

pub(crate) fn round_arity(count: usize, span: Span) -> Result<usize, Diagnostic> {
  match count {
    1 | 2 => Ok(count),
    _ => Err(span.error(format!("`round` expects 1 or 2 arguments, got {count}"))),
  }
}

pub(crate) fn round_operand(ty: &Ty, span: Span) -> Result<(), Diagnostic> {
  if !matches!(ty, Ty::I32 | Ty::Int | Ty::Float | Ty::Never) {
    return Err(span.error(format!("`round` requires i32, int or float, found {ty}")));
  }
  Ok(())
}

pub(crate) fn round_precision(ty: &Ty, span: Span) -> Result<(), Diagnostic> {
  if !matches!(ty, Ty::I32 | Ty::Int | Ty::NoneType | Ty::Never) {
    return Err(span.error(format!(
      "rounding precision requires i32, int or None, found {ty}"
    )));
  }
  Ok(())
}

pub(crate) fn power_arity(count: usize, span: Span) -> Result<usize, Diagnostic> {
  match count {
    2 | 3 => Ok(count),
    _ => Err(span.error(format!("`pow` expects 2 or 3 arguments, got {count}"))),
  }
}

pub(crate) fn divmod(a: &Ty, b: &Ty) -> Option<(goo_runtime::Divmod, Ty)> {
  let op = goo_runtime::Divmod::new(a.scalar()?, b.scalar()?)?;
  Some((op, Ty::tuple(vec![op.component().into(); 2])))
}

pub(crate) fn numeric_field(name: &str) -> Option<Operation> {
  match name {
    "real" => Some(Operation::Real),
    "imag" => Some(Operation::Imag),
    "numerator" => Some(Operation::Numerator),
    "denominator" => Some(Operation::Denominator),
    _ => None,
  }
}

pub(crate) fn ordering(name: &str) -> bool {
  matches!(name, "sorted" | "sorted_by") || extremum(name).is_some()
}

pub(crate) fn extremum(name: &str) -> Option<(Binary, bool)> {
  match name {
    "min" => Some((Binary::Lt, false)),
    "max" => Some((Binary::Gt, false)),
    "min_by" => Some((Binary::Lt, true)),
    "max_by" => Some((Binary::Gt, true)),
    _ => None,
  }
}

pub(crate) fn builtin(name: &str) -> Option<Operation> {
  use Operation::*;
  Some(match name {
    "i32" => ToI32,
    "int" => ToInt,
    "float" => ToFloat,
    "complex" => ToComplex,
    "bool" => ToBool,
    "str" => ToStr,
    "repr" => Repr,
    "ascii" => EscapeAscii,
    "bytes" => ToBytes,
    "encode" => Encode,
    "decode" => Decode,
    "is_utf8" => IsUtf8,
    "hex" => Hex,
    "bin" => Bin,
    "oct" => Oct,
    "bit_length" => BitLength,
    "bit_count" => BitCount,
    "is_integer" => IsInteger,
    "ord" => Ord,
    "chr" => Chr,
    "upper" => Upper,
    "lower" => Lower,
    "capitalize" => Capitalize,
    "title" => Title,
    "swapcase" => SwapCase,
    "casefold" => CaseFold,
    "conjugate" => Conjugate,
    "abs" => Abs,
    "round" => Round,
    "floor_div" => FloorDiv,
    "pow" => Pow,
    _ => {
      goo_runtime::character::TESTS
        .iter()
        .find(|test| test.name == name)?
        .op
    }
  })
}

pub(crate) fn conversion(ty: &Ty, span: Span) -> Result<(&'static str, Operation), Diagnostic> {
  let name = match ty {
    Ty::I32 => "i32",
    Ty::Int => "int",
    Ty::Float => "float",
    Ty::Complex => "complex",
    Ty::Bool => "bool",
    Ty::Str => "str",
    Ty::Bytes => "bytes",
    _ => {
      return Err(
        span
          .error(format!("unsupported conversion target `{ty}`"))
          .help("Use i32, int, float, complex, bool, str or bytes."),
      );
    }
  };
  Ok((name, builtin(name).unwrap()))
}

pub(crate) fn constructor(name: &str) -> Option<Kind> {
  Some(match name {
    "i32" => Kind::I32,
    "int" => Kind::Int,
    "float" => Kind::Float,
    "complex" => Kind::Complex,
    "bool" => Kind::Bool,
    "str" => Kind::Str,
    "bytes" => Kind::Bytes,
    _ => return None,
  })
}

pub(crate) fn byte_array_hint(expected: Option<&Ty>) -> bool {
  match expected {
    Some(Ty::ByteArray) => true,
    Some(Ty::Union(ts)) => ts.contains(&Ty::ByteArray) && !ts.contains(&Ty::Bytes),
    _ => false,
  }
}

pub(crate) fn integer_hint(expected: Option<&Ty>) -> bool {
  match expected {
    Some(Ty::Int) => true,
    Some(Ty::Union(ts)) => ts.contains(&Ty::Int) && !ts.contains(&Ty::I32),
    _ => false,
  }
}

pub(crate) fn integer(n: i64, expected: Option<&Ty>, span: Span) -> Result<Scalar, Diagnostic> {
  if !integer_hint(expected) {
    if let Ok(i) = i32::try_from(n) {
      return Ok(Scalar::I32(i));
    }
    if expected == Some(&Ty::I32) {
      return Err(
        span
          .error("integer outside the i32 range")
          .help("Use int for arbitrary-precision arithmetic."),
      );
    }
  }
  Ok(Scalar::Int(n.into()))
}

// Propagate an int annotation into integer arithmetic without imposing it
// on a variable, a function argument or the operands of a comparison.
pub(crate) fn operand_hint(
  expr: &crate::syntax::Expr,
  expected: Option<&Ty>,
) -> Option<&'static Ty> {
  use crate::syntax::ExprKind as E;
  if integer_hint(expected)
    && matches!(
      &expr.value,
      E::Int(_)
        | E::Unary(Unary::Neg | Unary::BitNot, _)
        | E::Binary(
          Binary::Add
            | Binary::Sub
            | Binary::Mul
            | Binary::Rem
            | Binary::Shl
            | Binary::Shr
            | Binary::BitAnd
            | Binary::BitOr
            | Binary::BitXor
            | Binary::Pow,
          _,
          _
        )
    )
  {
    Some(&Ty::Int)
  } else {
    None
  }
}
