//! Static types used for name resolution, overload selection, and lowering.

mod name;
mod python;

use crate::{Diagnostic, Span, syntax::Ident};
use goo_runtime::Kind;
pub use name::TypeName;
use std::collections::BTreeSet;
use std::fmt::{self, Display};

pub(crate) const EXIT_OUTCOME: &str = "std::core::Outcome";

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
  Never,
  Bool,
  I32,
  Str,
  Int,
  Float,
  Complex,
  Bytes,
  Range,
  ByteArray,
  MemoryView,
  List(Box<Ty>),
  Dict(Box<Ty>, Box<Ty>),
  /// The flag distinguishes a native frozenset from a set.
  Set(Box<Ty>, bool),
  Tuple(Vec<Ty>),
  Struct(TypeName, Vec<Ty>),
  Enum(TypeName, Vec<Ty>),
  Union(Vec<Ty>),
  Function(Vec<Ty>, Box<Ty>),
  /// The index of a type parameter in the enclosing declaration.
  Param(usize),
  /// A reference to an object managed by the CPython host.
  PyObject,
  /// An omitted input accepts values representable in Python. The body
  /// and the host see an ordinary PyObject after argument checking.
  PythonDynamic,
  /// A Python reference with a checked, fully qualified class path.
  PythonClass(TypeName),
  /// A real Python subclass declared in the current package. The
  /// binding identifies its class object in each host module.
  PythonSubclass {
    name: TypeName,
    base: TypeName,
    binding: TypeName,
  },
  /// A distinct Goo view of an existing Python object. Runtime checks
  /// use the class, while member lookup and overloads use the view name.
  PythonView {
    name: TypeName,
    class: TypeName,
  },
  /// The boundary checks the iterator class. A loop checks individual
  /// items only after obtaining them from Python.
  PythonIterator(Box<Ty>),
  /// The declaration names the fields. Python instances are ordinary
  /// dictionaries, including when the declaration exists only in a stub.
  PythonTypedDict(TypeName),
  /// The source may return a new iterator or resume an existing one.
  PythonIterable(Box<Ty>),
  /// Keep the Python mapping live. Check its keys and values on read.
  PythonMapping(Box<Ty>, Box<Ty>),
  /// Keep the original Python sequence and check individual reads.
  PythonSequence(Box<Ty>),
  /// Concrete Python classes retain identity and check individual reads.
  PythonList(Box<Ty>),
  PythonDict(Box<Ty>, Box<Ty>),
  PythonSet(Box<Ty>),
  /// A structural contract. Its arguments specialize the required methods.
  Interface(TypeName, Vec<Ty>),
  /// A caught runtime exception. Python hosts retain its original identity.
  Exception(goo_runtime::ExceptionKind),
  /// Keep absence last in canonical union order. Adding None preserves
  /// the tag of every present member, including a union payload.
  NoneType,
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

/// A nullable union may have several present members. Only Result has
/// an error payload. Transparent aliases have already been expanded.
#[derive(Clone)]
pub(crate) struct Outcome<'a> {
  pub(crate) success: Ty,
  pub(crate) error: Option<&'a Ty>,
}

impl Outcome<'_> {
  pub(crate) fn with_success(&self, success: Ty) -> Ty {
    match self.error {
      Some(error) => Ty::result(success, error.clone()),
      None => Ty::option(success),
    }
  }
}

impl Ty {
  pub(crate) const EXCEPTION: Self = Self::Exception(goo_runtime::ExceptionKind::Exception);

  /// A filter is either one exception type or a union of such types.
  pub(crate) fn exception_kinds(&self) -> Vec<goo_runtime::ExceptionKind> {
    match self {
      Self::Exception(kind) => vec![*kind],
      Self::Union(members) => members
        .iter()
        .map(|member| match member {
          Self::Exception(kind) => Some(*kind),
          _ => None,
        })
        .collect::<Option<_>>()
        .unwrap_or_default(),
      _ => vec![],
    }
  }

  /// Widen a class or a union of classes at a value boundary. A union
  /// drops its discriminator here, so this is distinct from a view cast.
  pub(crate) fn widens_exception_to(&self, target: &Ty) -> bool {
    let accepts = |ty: &Ty| match (ty, target) {
      (Ty::Exception(actual), Ty::Exception(base)) => base.accepts(*actual),
      (Ty::Exception(_), Ty::PyObject) => true,
      _ => false,
    };
    match self {
      Ty::Union(items) if matches!(target, Ty::Exception(_) | Ty::PyObject) => {
        !items.is_empty() && items.iter().all(accepts)
      }
      _ => accepts(self),
    }
  }

  pub(crate) fn option(success: Ty) -> Self {
    match success {
      Self::NoneType => Self::NoneType,
      Self::Union(mut members) => {
        if members.last() != Some(&Self::NoneType) {
          members.push(Self::NoneType);
        }
        Self::Union(members)
      }
      other => Self::Union(vec![other, Self::NoneType]),
    }
  }

  pub(crate) fn present_members(&self) -> Option<&[Ty]> {
    match self {
      Self::Union(members) => members.strip_suffix(&[Self::NoneType]),
      _ => None,
    }
  }

  pub(crate) fn present_type(&self) -> Option<Ty> {
    Some(match self.present_members()? {
      [ty] => ty.clone(),
      many => Self::Union(many.to_vec()),
    })
  }

  pub(crate) fn constructor_arguments(&self) -> Option<Substitution> {
    Some(match self {
      Self::Struct(_, args) | Self::Enum(_, args) => args.iter().cloned().enumerate().collect(),
      _ => [(0, self.present_type()?)].into_iter().collect(),
    })
  }

  // A lazy step fixes the state type, including every generic argument.
  pub(crate) fn step_item(&self, state: &Ty) -> Option<&Ty> {
    let [Ty::Tuple(pair)] = self.present_members()? else {
      return None;
    };
    let [item, next] = pair.as_slice() else {
      return None;
    };
    (next == state).then_some(item)
  }

  pub(crate) fn result(success: Ty, error: Ty) -> Self {
    Self::Enum("Result".into(), vec![success, error])
  }

  pub(crate) fn none_error() -> Self {
    Self::Struct("NoneError".into(), vec![])
  }

  pub(crate) fn result_parts(&self) -> Option<(&Ty, &Ty)> {
    let Self::Enum(key, args) = self else {
      return None;
    };
    match (key.as_str(), args.as_slice()) {
      ("Result", [success, error]) => Some((success, error)),
      _ => None,
    }
  }

  pub(crate) fn flattened_result(&self) -> Option<Self> {
    let (inner, outer_error) = self.result_parts()?;
    let (success, inner_error) = inner.result_parts()?;
    Some(Self::result(
      success.clone(),
      Self::union(vec![inner_error.clone(), outer_error.clone()]),
    ))
  }

  /// A context manager observes a unit success or the complete error.
  pub(crate) fn status_error(&self) -> Option<&Ty> {
    let (success, error) = self.result_parts()?;
    (*success == Ty::NoneType).then_some(error)
  }

  /// A status parameter may separate runtime exceptions from checked
  /// errors. The result of the hook itself is always a unit Result.
  pub(crate) fn exit_input_error(&self) -> Option<&Ty> {
    if let Self::Enum(key, args) = self
      && key.as_str() == EXIT_OUTCOME
    {
      return args.first();
    }
    self.status_error()
  }

  pub(crate) fn outcome(&self) -> Option<Outcome<'_>> {
    let (success, error) = match self.result_parts() {
      Some((success, error)) => (success.clone(), Some(error)),
      None if *self == Self::NoneType => (Self::NoneType, None),
      None => (self.present_type()?, None),
    };
    Some(Outcome { success, error })
  }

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

  pub(crate) fn sequence_element(&self) -> Option<&Self> {
    match self {
      Self::List(elem) => Some(elem),
      Self::Tuple(fields) => {
        // A diverging field never produces a value to read.
        let item = fields
          .iter()
          .find(|ty| **ty != Self::Never)
          .or_else(|| fields.first())?;
        fields
          .iter()
          .all(|ty| ty == item || *ty == Self::Never)
          .then_some(item)
      }
      Self::Str => Some(&Self::Str),
      Self::Bytes | Self::ByteArray | Self::MemoryView | Self::Range => Some(&Self::I32),
      _ => None,
    }
  }

  pub(crate) fn tuple(fields: Vec<Ty>) -> Self {
    if fields.is_empty() {
      Self::NoneType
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
    self.key_kind_named(span, &[])
  }

  pub(crate) fn key_kind_named(&self, span: Span, names: &[Ident]) -> Result<Kind, Diagnostic> {
    self
      .scalar()
      .filter(|k| *k != Kind::Complex)
      .ok_or_else(|| {
        span
          .error(format!(
            "{} is not an orderable scalar key",
            self.named(names)
          ))
          .help("Use bool, i32, int, float, str, bytes or None.")
      })
  }

  pub(crate) fn collection_key(&self, span: Span, names: &[Ident]) -> Result<(), Diagnostic> {
    if !matches!(self, Self::Param(_)) {
      self.key_kind_named(span, names)?;
    }
    Ok(())
  }

  pub(crate) fn function(params: Vec<Ty>, result: Ty) -> Self {
    Self::Function(params, Box::new(result))
  }

  pub(crate) fn union(types: Vec<Ty>) -> Self {
    let mut all = BTreeSet::new();
    for ty in types {
      match ty {
        Ty::Union(members) => all.extend(members),
        other => {
          all.insert(other);
        }
      }
    }
    if all.len() == 1 {
      all.pop_first().unwrap()
    } else {
      Self::Union(all.into_iter().collect())
    }
  }

  pub(crate) fn parts(&self) -> impl Iterator<Item = &Ty> {
    let (parts, last): (&[Ty], Option<&Ty>) = match self {
      Self::Tuple(ts)
      | Self::Union(ts)
      | Self::Enum(_, ts)
      | Self::Struct(_, ts)
      | Self::Interface(_, ts) => (ts, None),
      Self::Function(args, ret) => (args, Some(ret)),
      Self::List(t)
      | Self::Set(t, _)
      | Self::PythonIterator(t)
      | Self::PythonIterable(t)
      | Self::PythonList(t)
      | Self::PythonSet(t)
      | Self::PythonSequence(t) => (&[], Some(t)),
      Self::Dict(k, v) | Self::PythonMapping(k, v) | Self::PythonDict(k, v) => {
        (std::slice::from_ref(k), Some(v))
      }
      _ => (&[], None),
    };
    parts.iter().chain(last)
  }

  pub(crate) fn has_param(&self) -> bool {
    matches!(self, Self::Param(_)) || self.parts().any(Ty::has_param)
  }

  pub(crate) fn mark_params(&self, used: &mut [bool]) {
    if let Self::Param(i) = self {
      used[*i] = true;
    }
    for part in self.parts() {
      part.mark_params(used);
    }
  }

  pub(crate) fn validate(&self, template: bool, span: Span) -> Result<(), Diagnostic> {
    self.validate_named(template, span, &[])
  }

  // A collection key can remain a parameter in a shared generic body.
  // Union tags and live Python container items still need fixed types.
  pub(crate) fn validate_named(
    &self,
    template: bool,
    span: Span,
    names: &[Ident],
  ) -> Result<(), Diagnostic> {
    match self {
      Self::Union(_)
        if !template && self.has_param() && !matches!(self.present_members(), Some([_])) =>
      {
        return Err(span.error("a union member must have a concrete type"));
      }
      Self::PythonIterator(item)
      | Self::PythonIterable(item)
      | Self::PythonSequence(item)
      | Self::PythonList(item)
      | Self::PythonSet(item)
        if !(item.valid_python_item() || template && item.has_param()) =>
      {
        let kind = match self {
          Self::PythonIterator(_) => "iterator",
          Self::PythonSequence(_) => "sequence",
          Self::PythonList(_) => "list",
          Self::PythonSet(_) => "set",
          _ => "iterable",
        };
        return Err(
          span
            .error(format!("unsupported Python {kind} item type `{item}`"))
            .help("Use a concrete live item type or `PyObject` for a dynamic item."),
        );
      }
      Self::PythonMapping(key, value) | Self::PythonDict(key, value) => {
        let kind = if matches!(self, Self::PythonDict(..)) {
          "dict"
        } else {
          "mapping"
        };
        for (part, item) in [("key", key), ("value", value)] {
          if !(item.valid_python_item() || template && item.has_param()) {
            return Err(
              span
                .error(format!("unsupported Python {kind} {part} type `{item}`"))
                .help("Use a concrete live type or `PyObject` for a dynamic item."),
            );
          }
        }
      }
      Self::Dict(key, _) | Self::Set(key, _) => {
        key.collection_key(span, names)?;
      }
      _ => (),
    }
    for part in self.parts() {
      part.validate_named(template, span, names)?;
    }
    Ok(())
  }
}

pub(crate) fn format_types(types: &[Ty], sep: &str) -> String {
  format_named_types(types, sep, &[])
}

fn format_named_types(types: &[Ty], sep: &str, names: &[Ident]) -> String {
  types
    .iter()
    .map(|ty| ty.named(names).to_string())
    .collect::<Vec<_>>()
    .join(sep)
}

impl Display for Ty {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.format(f, &[])
  }
}

struct Named<'a>(&'a Ty, &'a [Ident]);

impl Display for Named<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.0.format(f, self.1)
  }
}

impl Ty {
  pub(crate) fn named<'a>(&'a self, names: &'a [Ident]) -> impl Display + 'a {
    Named(self, names)
  }

  fn format(&self, f: &mut fmt::Formatter<'_>, names: &[Ident]) -> fmt::Result {
    match self {
      Self::Never => write!(f, "!"),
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
      Self::Exception(kind) => f.write_str(kind.name()),
      Self::PyObject => write!(f, "PyObject"),
      Self::PythonDynamic => write!(f, "dynamic Python value"),
      Self::PythonClass(path) | Self::PythonTypedDict(path) => write!(f, "{path}"),
      Self::PythonView { name, .. } | Self::PythonSubclass { name, .. } => write!(f, "{name}"),
      Self::PythonIterator(item) => write!(f, "collections.abc.Iterator<{}>", item.named(names)),
      Self::PythonIterable(item) => write!(f, "collections.abc.Iterable<{}>", item.named(names)),
      Self::PythonSequence(item) => write!(f, "collections.abc.Sequence<{}>", item.named(names)),
      Self::PythonList(item) => write!(f, "PyList<{}>", item.named(names)),
      Self::PythonSet(item) => write!(f, "PySet<{}>", item.named(names)),
      Self::PythonDict(k, v) => write!(f, "PyDict<{}, {}>", k.named(names), v.named(names)),
      Self::PythonMapping(k, v) => write!(
        f,
        "collections.abc.Mapping<{}, {}>",
        k.named(names),
        v.named(names)
      ),
      Self::List(elem) => write!(f, "[{}]", elem.named(names)),
      Self::Set(elem, frozen) => write!(
        f,
        "{}<{}>",
        if *frozen { "frozenset" } else { "set" },
        elem.named(names)
      ),
      Self::Dict(k, v) => write!(f, "dict<{}, {}>", k.named(names), v.named(names)),
      Self::Tuple(fields) => write!(
        f,
        "({}{})",
        format_named_types(fields, ", ", names),
        if fields.len() == 1 { "," } else { "" }
      ),
      Self::Struct(name, args) | Self::Enum(name, args) | Self::Interface(name, args) => {
        let name = name.source_path();
        if args.is_empty() {
          f.write_str(&name)
        } else {
          write!(f, "{name}<{}>", format_named_types(args, ", ", names))
        }
      }
      Self::Union(members) => {
        // At a Python boundary a transparent enum can be one member
        // of another union. Its converter has a distinct nested layout.
        for (index, ty) in members.iter().enumerate() {
          if index > 0 {
            f.write_str(" | ")?;
          }
          if matches!(ty, Ty::Union(_)) {
            write!(f, "({})", ty.named(names))?;
          } else {
            write!(f, "{}", ty.named(names))?;
          }
        }
        Ok(())
      }
      Self::Function(params, ret) => write!(
        f,
        "({}) => {}",
        format_named_types(params, ", ", names),
        ret.named(names)
      ),
      Self::Param(i) if *i < names.len() => f.write_str(&names[*i].value),
      Self::Param(i) => write!(f, "T{i}"),
    }
  }
}

/// All generic values share the backend representation. Inference and
/// substitution therefore happen once, at compile time.
pub(crate) type Substitution = std::collections::BTreeMap<usize, Ty>;

/// Bound expanded structure independently of how many aliases lead to it.
/// This counts an actual type at every substitution site before cloning it.
#[derive(Clone, Copy, Default)]
pub(crate) struct TypeSize {
  nodes: usize,
}

impl TypeSize {
  const MAX_NODES: usize = 16_384;

  // The root stays a single tuple. Each field's complete subtree
  // occurs once per copy. Check the budget before duplicating it.
  pub fn tuple_copies(ty: &Ty, count: usize, span: Span) -> Result<(), Diagnostic> {
    let mut size = Self::default();
    size.include(ty, span)?;
    if (size.nodes - 1).saturating_mul(count) >= Self::MAX_NODES {
      return Err(
        span
          .error("expanded type is too large")
          .help("Use fewer copies or repeat a list when all fields have the same type."),
      );
    }
    Ok(())
  }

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
    if depth > 128 || self.nodes > Self::MAX_NODES {
      return Err(
        span
          .error("expanded type is too large")
          .help("Use a named struct or enum to avoid repeating a large type."),
      );
    }
    for field in ty.parts() {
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
    Ty::PythonIterator(item) => Ty::PythonIterator(Box::new(replace_params(item, bindings)?)),
    Ty::PythonIterable(item) => Ty::PythonIterable(Box::new(replace_params(item, bindings)?)),
    Ty::PythonSequence(item) => Ty::PythonSequence(Box::new(replace_params(item, bindings)?)),
    Ty::PythonList(item) => Ty::PythonList(Box::new(replace_params(item, bindings)?)),
    Ty::PythonSet(item) => Ty::PythonSet(Box::new(replace_params(item, bindings)?)),
    Ty::PythonDict(k, v) => {
      Ty::python_dict(replace_params(k, bindings)?, replace_params(v, bindings)?)
    }
    Ty::PythonMapping(k, v) => {
      Ty::python_mapping(replace_params(k, bindings)?, replace_params(v, bindings)?)
    }
    Ty::Set(elem, frozen) => Ty::set(replace_params(elem, bindings)?, *frozen),
    Ty::Dict(k, v) => Ty::dict(replace_params(k, bindings)?, replace_params(v, bindings)?),
    Ty::Enum(name, args) => Ty::Enum(name.clone(), fields(args)?),
    Ty::Struct(name, args) => Ty::Struct(name.clone(), fields(args)?),
    Ty::Interface(name, args) => Ty::Interface(name.clone(), fields(args)?),
    Ty::Tuple(ts) => Ty::tuple(fields(ts)?),
    Ty::Union(ts) if ty.has_param() => Ty::union(fields(ts)?),
    Ty::Function(args, ret) => Ty::function(fields(args)?, replace_params(ret, bindings)?),
    ty => ty.clone(),
  })
}

// A nullable type or alias template can contain an open union. If one
// member depends on parameters, match it against the remaining types.
// Multiple unknown members have no structural correspondence after
// canonicalization, so avoid guessing a binding from their order.
fn infer_union(members: &[Ty], actual: &Ty, bindings: &mut Substitution) -> bool {
  let actual = match actual {
    Ty::Union(ts) => ts.as_slice(),
    ty => std::slice::from_ref(ty),
  };
  let mut remaining = actual.iter().collect::<BTreeSet<_>>();
  let mut unknown = None;
  for member in members {
    if member.has_param() {
      if unknown.replace(member).is_some() {
        return false;
      }
    } else if !remaining.remove(member) {
      return false;
    }
  }
  let Some(member) = unknown else {
    return false;
  };
  if remaining.is_empty() {
    return actual.len() == 1 && infer(member, &actual[0], bindings);
  }
  infer(
    member,
    &Ty::union(remaining.into_iter().cloned().collect()),
    bindings,
  )
}

pub(crate) fn infer(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
  match (formal, actual) {
    // Matching a callback against (T) => T must infer the type seen
    // by its body. Implicit boxing belongs to the original call site.
    (Ty::Param(_) | Ty::PyObject, Ty::PythonDynamic) => infer(formal, &Ty::PyObject, bindings),
    (Ty::Union(ts), actual) if formal.has_param() => {
      // An alias can have several parameterized members even when
      // every argument is already fixed. Compare the canonical type
      // in that case, including members that collapse after expansion.
      if !bindings.is_empty() {
        match substitute(formal, bindings, Span::default()) {
          Ok(Some(known)) => return &known == actual,
          Err(_) => return false,
          Ok(None) => (),
        }
      }
      infer_union(ts, actual, bindings)
    }
    (Ty::Param(i), actual) => bindings.entry(*i).or_insert_with(|| actual.clone()) == actual,
    _ => match_parts(formal, actual, |f, a| infer(f, a, bindings)),
  }
}

// Both checking and read-only type previews need the same nominal names,
// arity and component order. Each handles its own type variables.
pub(crate) fn match_parts(
  formal: &Ty,
  actual: &Ty,
  mut part: impl FnMut(&Ty, &Ty) -> bool,
) -> bool {
  match (formal, actual) {
    (Ty::Set(f, frozen), Ty::Set(a, other)) => frozen == other && part(f, a),
    (Ty::Dict(k, v), Ty::Dict(a, b))
    | (Ty::PythonMapping(k, v), Ty::PythonMapping(a, b))
    | (Ty::PythonDict(k, v), Ty::PythonDict(a, b)) => part(k, a) && part(v, b),
    (Ty::List(f), Ty::List(a))
    | (Ty::PythonList(f), Ty::PythonList(a))
    | (Ty::PythonSet(f), Ty::PythonSet(a))
    | (Ty::PythonIterator(f), Ty::PythonIterator(a))
    | (Ty::PythonSequence(f), Ty::PythonSequence(a))
    | (Ty::PythonIterable(f), Ty::PythonIterable(a)) => part(f, a),
    (Ty::Function(args, output), Ty::Function(values, result)) => {
      args.len() == values.len()
        && args.iter().zip(values).all(|(f, a)| part(f, a))
        && part(output, result)
    }
    (Ty::Enum(n, args), Ty::Enum(m, values))
    | (Ty::Struct(n, args), Ty::Struct(m, values))
    | (Ty::Interface(n, args), Ty::Interface(m, values))
      if n == m =>
    {
      args.len() == values.len() && args.iter().zip(values).all(|(f, a)| part(f, a))
    }
    (Ty::Tuple(ts), Ty::Tuple(values)) => {
      ts.len() == values.len() && ts.iter().zip(values).all(|(f, a)| part(f, a))
    }
    (Ty::Union(ts), Ty::Union(values))
      if formal.present_members().is_some() && actual.present_members().is_some() =>
    {
      ts.len() == values.len() && ts.iter().zip(values).all(|(f, a)| part(f, a))
    }
    (f, a) => f == a,
  }
}

/// Union members are concrete and kept in canonical order.
// A precise arm wins. Otherwise choose the nearest exception superclass
// so widening a union preserves the selected payload and its new tag.
pub(crate) fn union_index(actual: &Ty, members: &[Ty]) -> Option<usize> {
  if let Ok(tag) = members.binary_search(actual) {
    return Some(tag);
  }
  let Ty::Exception(kind) = actual else {
    return None;
  };
  let mut best = None;
  for (i, ty) in members.iter().enumerate() {
    if let Ty::Exception(base) = ty
      && base.accepts(*kind)
      && best.is_none_or(|j| ty.widens_exception_to(&members[j]))
    {
      best = Some(i);
    }
  }
  best
}

pub(crate) fn fits_union(actual: &Ty, members: &[Ty]) -> bool {
  match actual {
    Ty::Union(from) => from.iter().all(|ty| union_index(ty, members).is_some()),
    _ => union_index(actual, members).is_some(),
  }
}

pub(crate) fn accepts(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
  if formal.has_param() {
    if let Some([present]) = formal.present_members() {
      if *actual == Ty::NoneType {
        return true;
      }
      if actual.present_members().is_none() {
        return infer(present, actual, bindings);
      }
    }
    infer(formal, actual, bindings)
  } else {
    formal == actual
      || actual.widens_exception_to(formal)
      || actual.widens_python_to(formal)
      || matches!(formal, Ty::Union(ts) if fits_union(actual, ts))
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
