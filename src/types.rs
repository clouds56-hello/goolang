//! Static types used for name resolution, overload selection, and lowering.

use crate::{Diagnostic, Span};
use goo_runtime::Kind;
use std::fmt::{self, Display};

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
  Never,
  Unit,
  Bool,
  I32,
  Str,
  Int,
  Float,
  Complex,
  Bytes,
  NoneType,
  Range,
  ByteArray,
  MemoryView,
  List(Box<Ty>),
  Dict(Box<Ty>, Box<Ty>),
  /// The flag distinguishes a native frozenset from a set.
  Set(Box<Ty>, bool),
  Tuple(Vec<Ty>),
  Struct(String, Vec<Ty>),
  Enum(String, Vec<Ty>),
  Union(Vec<Ty>),
  Function(Vec<Ty>, Box<Ty>),
  /// The index of a type parameter in the enclosing declaration.
  Param(usize),
}

impl From<Kind> for Ty {
  fn from(kind: Kind) -> Self {
    match kind {
      Kind::I32 => Self::I32,
      Kind::Bool => Self::Bool,
      Kind::Str => Self::Str,
      Kind::Int => Self::Int,
      Kind::Float => Self::Float,
      Kind::Complex => Self::Complex,
      Kind::Bytes => Self::Bytes,
      Kind::NoneType => Self::NoneType,
    }
  }
}

impl Ty {
  pub(crate) fn scalar(&self) -> Option<Kind> {
    Some(match self {
      Self::I32 => Kind::I32,
      Self::Bool => Kind::Bool,
      Self::Str => Kind::Str,
      Self::Int => Kind::Int,
      Self::Float => Kind::Float,
      Self::Complex => Kind::Complex,
      Self::Bytes => Kind::Bytes,
      Self::NoneType => Kind::NoneType,
      _ => return None,
    })
  }

  pub(crate) fn tuple(fields: Vec<Ty>) -> Self {
    if fields.is_empty() {
      Self::Unit
    } else {
      Self::Tuple(fields)
    }
  }

  pub(crate) fn list(elem: Ty) -> Self {
    Self::List(Box::new(elem))
  }

  pub(crate) fn dict(key: Ty, value: Ty) -> Self {
    Self::Dict(Box::new(key), Box::new(value))
  }

  pub(crate) fn set(elem: Ty, frozen: bool) -> Self {
    Self::Set(Box::new(elem), frozen)
  }

  pub(crate) fn key_kind(&self, span: Span) -> Result<Kind, Diagnostic> {
    self
      .scalar()
      .filter(|k| *k != Kind::Complex)
      .ok_or_else(|| {
        span
          .error(format!("{self} is not an orderable scalar key"))
          .help("Use bool, i32, int, float, str, bytes or None.")
      })
  }

  pub(crate) fn function(params: Vec<Ty>, result: Ty) -> Self {
    Self::Function(params, Box::new(result))
  }

  pub(crate) fn has_param(&self) -> bool {
    match self {
      Self::Param(_) => true,
      Self::Tuple(ts) | Self::Union(ts) | Self::Enum(_, ts) | Self::Struct(_, ts) => {
        ts.iter().any(Ty::has_param)
      }
      Self::List(t) | Self::Set(t, _) => t.has_param(),
      Self::Dict(k, v) => k.has_param() || v.has_param(),
      Self::Function(ts, ret) => ts.iter().any(Ty::has_param) || ret.has_param(),
      _ => false,
    }
  }
}

pub(crate) fn format_types(types: &[Ty], sep: &str) -> String {
  types
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>()
    .join(sep)
}

impl Display for Ty {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Never => write!(f, "!"),
      Self::Unit => write!(f, "()"),
      Self::Bool => write!(f, "bool"),
      Self::I32 => write!(f, "i32"),
      Self::Str => write!(f, "str"),
      Self::Int => write!(f, "int"),
      Self::Float => write!(f, "float"),
      Self::Complex => write!(f, "complex"),
      Self::Bytes => write!(f, "bytes"),
      Self::NoneType => write!(f, "None"),
      Self::Range => write!(f, "range"),
      Self::ByteArray => write!(f, "bytearray"),
      Self::MemoryView => write!(f, "memoryview"),
      Self::List(elem) => write!(f, "[{elem}]"),
      Self::Set(elem, frozen) => write!(f, "{}<{elem}>", if *frozen { "frozenset" } else { "set" }),
      Self::Dict(k, v) => write!(f, "dict<{k}, {v}>"),
      Self::Tuple(fields) => write!(
        f,
        "({}{})",
        format_types(fields, ", "),
        if fields.len() == 1 { "," } else { "" }
      ),
      Self::Struct(name, args) | Self::Enum(name, args) => {
        if args.is_empty() {
          f.write_str(name)
        } else {
          write!(f, "{name}<{}>", format_types(args, ", "))
        }
      }
      Self::Union(members) => write!(f, "{}", format_types(members, " | ")),
      Self::Function(params, ret) => write!(f, "({}) => {ret}", format_types(params, ", ")),
      Self::Param(i) => write!(f, "T{i}"),
    }
  }
}

/// All generic values share the backend representation. Inference and
/// substitution therefore happen once, at compile time.
pub(crate) type Substitution = std::collections::BTreeMap<usize, Ty>;

/// Bound expanded structure independently of how many aliases lead to it.
/// This counts an actual type at every substitution site before cloning it.
#[derive(Default)]
pub(crate) struct TypeSize {
  nodes: usize,
}

impl TypeSize {
  pub fn include(&mut self, ty: &Ty, span: Span) -> Result<(), Diagnostic> {
    self.visit(ty, span, None, 1)
  }

  fn visit(
    &mut self,
    ty: &Ty,
    span: Span,
    bindings: Option<&Substitution>,
    depth: usize,
  ) -> Result<(), Diagnostic> {
    if let Ty::Param(i) = ty
      && let Some(t) = bindings.and_then(|b| b.get(i))
    {
      return self.visit(t, span, None, depth);
    }
    self.nodes += 1;
    if depth > 128 || self.nodes > 16_384 {
      return Err(
        span
          .error("expanded type is too large")
          .help("Use a named struct or enum to avoid repeating a large type."),
      );
    }
    let fields = match ty {
      Ty::Tuple(ts) | Ty::Union(ts) | Ty::Struct(_, ts) | Ty::Enum(_, ts) => ts,
      Ty::Function(ts, ret) => {
        self.visit(ret, span, bindings, depth + 1)?;
        ts
      }
      Ty::List(elem) | Ty::Set(elem, _) => return self.visit(elem, span, bindings, depth + 1),
      Ty::Dict(k, v) => {
        self.visit(k, span, bindings, depth + 1)?;
        return self.visit(v, span, bindings, depth + 1);
      }
      _ => return Ok(()),
    };
    for field in fields {
      self.visit(field, span, bindings, depth + 1)?;
    }
    Ok(())
  }
}

pub(crate) fn substitute(
  ty: &Ty,
  bindings: &Substitution,
  span: Span,
) -> Result<Option<Ty>, Diagnostic> {
  if !bindings.is_empty() {
    TypeSize::default().visit(ty, span, Some(bindings), 1)?;
  }
  Ok(replace_params(ty, bindings))
}

fn replace_params(ty: &Ty, bindings: &Substitution) -> Option<Ty> {
  let fields = |ts: &[Ty]| {
    ts.iter()
      .map(|t| replace_params(t, bindings))
      .collect::<Option<Vec<Ty>>>()
  };
  Some(match ty {
    Ty::Param(i) => bindings.get(i)?.clone(),
    Ty::List(elem) => Ty::list(replace_params(elem, bindings)?),
    Ty::Set(elem, frozen) => Ty::set(replace_params(elem, bindings)?, *frozen),
    Ty::Dict(k, v) => Ty::dict(replace_params(k, bindings)?, replace_params(v, bindings)?),
    Ty::Enum(name, args) => Ty::Enum(name.clone(), fields(args)?),
    Ty::Struct(name, args) => Ty::Struct(name.clone(), fields(args)?),
    Ty::Tuple(ts) => Ty::tuple(fields(ts)?),
    Ty::Function(args, ret) => Ty::function(fields(args)?, replace_params(ret, bindings)?),
    ty => ty.clone(),
  })
}

pub(crate) fn infer(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
  fn fields(fs: &[Ty], values: &[Ty], bindings: &mut Substitution) -> bool {
    fs.len() == values.len() && fs.iter().zip(values).all(|(f, a)| infer(f, a, bindings))
  }
  match (formal, actual) {
    (Ty::Param(i), actual) => bindings.entry(*i).or_insert_with(|| actual.clone()) == actual,
    (Ty::Set(f, frozen), Ty::Set(a, other)) => frozen == other && infer(f, a, bindings),
    (Ty::Dict(k, v), Ty::Dict(a, b)) => infer(k, a, bindings) && infer(v, b, bindings),
    (Ty::List(formal), Ty::List(actual)) => infer(formal, actual, bindings),
    (Ty::Function(args, output), Ty::Function(values, result)) => {
      fields(args, values, bindings) && infer(output, result, bindings)
    }
    (Ty::Enum(n, args), Ty::Enum(m, values)) | (Ty::Struct(n, args), Ty::Struct(m, values)) => {
      n == m && fields(args, values, bindings)
    }
    (Ty::Tuple(ts), Ty::Tuple(values)) => fields(ts, values, bindings),
    (f, a) => f == a,
  }
}

/// Union members are concrete and kept in canonical order.
pub(crate) fn fits_union(actual: &Ty, members: &[Ty]) -> bool {
  match actual {
    Ty::Union(from) => from.iter().all(|ty| members.binary_search(ty).is_ok()),
    _ => members.binary_search(actual).is_ok(),
  }
}

pub(crate) fn accepts(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
  if formal.has_param() {
    infer(formal, actual, bindings)
  } else {
    formal == actual || matches!(formal, Ty::Union(ts) if fits_union(actual, ts))
  }
}

/// Treat the second signature's type parameters as symbolic input types.
/// One binding map across all arguments preserves repeated constraints.
pub(crate) fn covers(general: &[Ty], specific: &[Ty]) -> bool {
  let mut bindings = Substitution::new();
  general.len() == specific.len()
    && general
      .iter()
      .zip(specific)
      .all(|(formal, actual)| accepts(formal, actual, &mut bindings))
}
