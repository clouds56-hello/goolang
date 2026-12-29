//! Resolve Python declarations after Goo aliases and ordinary imports.
//! Two files can describe different subsets of a library's interface.

mod classes;
mod iteration;
mod overloads;
mod reader;
mod sources;

use super::*;
use crate::types::TypeName;
pub(crate) use overloads::{Selection, supplies_collection};
use std::{path::PathBuf, sync::Arc};

pub(crate) fn argument(ty: &Ty, span: Span) -> Result<()> {
  match ty {
    ty if ty.python_reference() => Ok(()),
    Ty::Never | Ty::ByteArray | Ty::MemoryView | Ty::Range => Ok(()),
    ty if ty.scalar().is_some() => Ok(()),
    Ty::Union(_) if checked_value(ty) => Ok(()),
    Ty::List(_) | Ty::Dict(..) | Ty::Set(..) | Ty::Tuple(_) => {
      ty.parts().try_for_each(|item| argument(item, span))
    }
    _ => Err(
      span
        .error(format!("cannot pass {ty} directly to Python"))
        .help("Pass a Python object, a primitive value or a collection of supported values."),
    ),
  }
}

// A checked binding result or callback argument can contain nested
// containers. A field expecting None must say so.
pub(crate) fn checked_value(ty: &Ty) -> bool {
  ty.checked_python_value()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Passing {
  Positional,
  Either,
  Keyword,
}

// A Goo declaration prescribes the caller's type. An annotation
// describes the object Python expects after crossing the boundary.
#[derive(Debug, Clone)]
pub(crate) enum Input {
  Goo(Ty),
  Python(Ty),
  Dynamic,
}

#[derive(Debug, Clone)]
struct Parameter {
  name: String,
  ty: Input,
  passing: Passing,
  optional: bool,
}

#[derive(Debug, Clone)]
struct Alternative {
  params: Option<Vec<Parameter>>,
  result: Ty,
}

#[derive(Debug, Clone)]
pub(crate) struct Callable {
  pub name: String,
  params: Option<Vec<Parameter>>,
  alternatives: Vec<Alternative>,
  pub result: Ty,
  discard: bool,
  source: Option<PathBuf>,
}

type Declaration = crate::Spanned<Arc<Callable>>;

#[derive(Debug)]
enum Member {
  Attribute(Ty),
  Method(Arc<Callable>),
}

#[derive(Debug)]
struct Class {
  constructor: Declaration,
  members: Members,
}

#[derive(Debug, Default)]
struct Members {
  invoke: Option<Declaration>,
  getitem: Option<Declaration>,
  keys: BTreeMap<String, Declaration>,
  iter: Option<Declaration>,
  named: BTreeMap<String, crate::Spanned<Member>>,
}

#[derive(Debug, Default)]
struct File {
  functions: BTreeMap<String, Declaration>,
  classes: BTreeMap<String, Class>,
}

#[derive(Debug, Default)]
pub(crate) struct Interfaces {
  pub(crate) classes: BTreeMap<String, crate::ir::PythonClass>,
  constructors: BTreeMap<String, Arc<Callable>>,
  views: BTreeMap<TypeName, Members>,
  files: BTreeMap<usize, File>,
  sources: Vec<sources::Sources>,
}

impl Interfaces {
  // Imported types also occur in aliases and function signatures.
  // Make source discovery available before resolving those templates.
  pub(super) fn new(scopes: &Scopes) -> Self {
    Self {
      sources: scopes
        .python_type_paths
        .iter()
        .map(|roots| sources::Sources::new(roots))
        .collect(),
      ..Self::default()
    }
  }

  pub(super) fn imported_type(&self, scopes: &Scopes, span: Span, path: String) -> Ty {
    self
      .sources(scopes, span)
      .and_then(|s| s.typed_dict(&path))
      .unwrap_or_else(|| Ty::PythonClass(path.into()))
  }

  pub(super) fn resolve(env: &mut Environment<'_>, module: &Module) -> Result<()> {
    for item in &module.items {
      if let ItemKind::PythonView(view) = &item.kind {
        let mut members = Members::default();
        for stub in &view.members {
          members.define(env, stub)?;
        }
        env
          .python
          .views
          .insert(env.scopes.type_name(&item.name), members);
      }
    }
    let mut files = BTreeMap::<usize, File>::new();
    for stub in &module.python_stubs {
      files
        .entry(stub.name.span.file)
        .or_default()
        .define(env, stub)?;
    }
    env.python.files = files;
    Self::resolve_classes(env, module)
  }

  fn sources(&self, scopes: &Scopes, span: Span) -> Option<&sources::Sources> {
    self.sources.get(scopes.package_id(span))
  }

  pub fn accepts(&self, scopes: &Scopes, span: Span, actual: &str, expected: &str) -> bool {
    let base = self.base_path(actual);
    base == expected
      || self
        .sources(scopes, span)
        .is_some_and(|s| s.accepts(base, expected))
  }

  pub fn function(
    &self,
    scopes: &Scopes,
    name: &Ident,
    inferred_result: impl FnOnce(&str) -> Option<Ty>,
  ) -> Option<Arc<Callable>> {
    if let Some(key) = self.class_key(scopes, name)
      && let Some(constructor) = self.constructors.get(key)
    {
      return Some(constructor.clone());
    }
    let path = scopes.python_member_path(&name.value, name.span)?;
    let file = self.files.get(&name.span.file);
    if let Some(signature) = file.and_then(|file| file.functions.get(&path)) {
      return Some(signature.value.clone());
    }
    let declared = file
      .and_then(|file| file.classes.get(&path))
      .map(|class| &class.constructor.value);
    if let Some(constructor) = declared
      && constructor.params.is_some()
    {
      return Some(constructor.clone());
    }
    let inferred = self
      .sources(scopes, name.span)
      .and_then(|s| s.lookup(&path, None, None));
    // A #[pyi] impl always promises the constructor's class even
    // without a `new` declaration.
    match (declared, inferred) {
      (Some(constructor), Some(sig)) if constructor.result == sig.result => Some(sig),
      (Some(constructor), _) => Some(constructor.clone()),
      (None, Some(sig)) => Some(sig),
      (None, None) => {
        let result = inferred_result(&path)?;
        Callable::live_result(path, result, None)
      }
    }
  }

  // Keep the complete source receiver when looking up typing.Self.
  // A Goo class and its imported base use different runtime checks.
  fn source_view(ty: &Ty) -> Option<&Ty> {
    ty.python_declaration().map(|_| ty)
  }

  // A view travels with the receiver. Declarations on its Python
  // class belong only to the file containing the read or call.
  fn members(&self, ty: &Ty, span: Span) -> impl Iterator<Item = &Members> {
    let view = ty
      .python_declaration()
      .and_then(|name| self.views.get(name));
    let local = ty.python_class().and_then(|path| {
      self
        .files
        .get(&span.file)?
        .classes
        .get(self.base_path(path))
        .map(|class| &class.members)
    });
    view.into_iter().chain(local)
  }

  fn declared(&self, ty: &Ty, member: &Ident) -> Option<&Member> {
    self
      .members(ty, member.span)
      .find_map(|members| members.named.get(&member.value))
      .map(|decl| &decl.value)
  }

  pub fn attribute(&self, scopes: &Scopes, ty: &Ty, member: &Ident) -> Option<Ty> {
    let path = ty.python_class()?;
    match self.declared(ty, member) {
      Some(Member::Attribute(ty)) => Some(ty.clone()),
      Some(Member::Method(_)) => None,
      None => self.sources(scopes, member.span)?.attribute(
        self.base_path(path),
        &member.value,
        Self::source_view(ty),
      ),
    }
  }

  pub fn method<'a>(
    &self,
    scopes: &Scopes,
    ty: &Ty,
    member: &Ident,
    get_args: impl FnOnce() -> Option<(Option<&'a str>, Ty)>,
  ) -> Option<Arc<Callable>> {
    let path = ty.python_class()?;
    match self.declared(ty, member) {
      Some(Member::Method(signature)) => return Some(signature.clone()),
      Some(Member::Attribute(_)) => return None,
      None => {}
    }
    if let Ty::PythonMapping(key, value) | Ty::PythonDict(key, value) = ty {
      let item = match member.value.as_str() {
        "get" => {
          let (_, default) = get_args()?;
          return Callable::collection_read(ty, key, value, Some(default));
        }
        "keys" => Some(key.clone()),
        "values" => Some(value.clone()),
        "items" => Some(Box::new(Ty::tuple(vec![*key.clone(), *value.clone()]))),
        _ => None,
      };
      if let Some(item) = item {
        return Callable::live_signature(
          format!("{ty}.{}", member.value),
          Ty::PythonIterable(item),
          Some(Vec::new()),
          None,
        );
      }
    }
    let sources = self.sources(scopes, member.span)?;
    if member.value == "get"
      && ty.is_python_dict()
      && (matches!(ty, Ty::PythonTypedDict(_))
        || self.members(ty, member.span).any(|m| !m.keys.is_empty()))
    {
      // A general getitem signature describes only subscripts.
      let field = |key: &str| {
        self
          .members(ty, member.span)
          .find_map(|m| m.keys.get(key))
          .map(|decl| decl.value.clone())
          .or_else(|| match ty {
            Ty::PythonTypedDict(dict) => sources.dict_item(dict, key),
            _ => None,
          })
      };
      if let Some((Some(key), default)) = get_args()
        && let Some(field) = field(key)
      {
        // Even a required key may have been removed since the last read.
        return Callable::live_result(
          format!("{ty}.get({key:?})"),
          field.result.with_python_default(default),
          field.source.clone(),
        );
      }
      // A TypedDict only describes its fields. On an ordinary class,
      // unrelated keys still have the library's usual get signature.
      if matches!(ty, Ty::PythonTypedDict(_)) {
        return None;
      }
    }
    sources.lookup(
      self.base_path(path),
      Some(&member.value),
      Self::source_view(ty),
    )
  }

  pub fn invoke(&self, scopes: &Scopes, ty: &Ty, span: Span) -> Option<Arc<Callable>> {
    self.protocol(scopes, ty, span, "__call__", |m| m.invoke.as_ref())
  }

  pub fn getitem(
    &self,
    scopes: &Scopes,
    ty: &Ty,
    literal_key: Option<&str>,
    span: Span,
    dynamic_key: impl FnOnce() -> bool,
  ) -> Option<Arc<Callable>> {
    if matches!(
      ty,
      Ty::PythonMapping(..)
        | Ty::PythonDict(..)
        | Ty::PythonTypedDict(_)
        | Ty::PythonSequence(_)
        | Ty::PythonList(_)
    ) && let Some(sig) = self.members(ty, span).find_map(|m| m.item(literal_key))
    {
      return Some(sig.value.clone());
    }
    if let Ty::PythonMapping(key, value) | Ty::PythonDict(key, value) = ty {
      return Callable::collection_read(ty, key, value, None);
    }
    if let Ty::PythonSequence(item) | Ty::PythonList(item) = ty {
      // A Python key can itself be a slice. Its result need not be
      // an item even if the receiver is a known sequence.
      if dynamic_key() {
        return None;
      }
      return Callable::collection_read(ty, &Ty::Int, item, None);
    }
    if let Ty::PythonTypedDict(path) = ty {
      return self.sources(scopes, span)?.dict_item(path, literal_key?);
    }
    self.protocol(scopes, ty, span, "__getitem__", |m| m.item(literal_key))
  }

  fn protocol(
    &self,
    scopes: &Scopes,
    ty: &Ty,
    span: Span,
    method: &str,
    declared: impl Fn(&Members) -> Option<&Declaration>,
  ) -> Option<Arc<Callable>> {
    let path = ty.python_class()?;
    if let Some(signature) = self.members(ty, span).find_map(declared) {
      return Some(signature.value.clone());
    }
    self
      .sources(scopes, span)?
      .lookup(self.base_path(path), Some(method), Self::source_view(ty))
  }
}

fn duplicate_signature(name: &Ident, previous: Span) -> Diagnostic {
  name
    .span
    .error(format!("duplicate Python signature for `{}`", name.value))
    .previous(previous)
}

impl File {
  fn define(&mut self, env: &Environment<'_>, stub: &PythonStub) -> Result<()> {
    let name = &stub.name;
    let span = name.span;
    let owner = match &stub.target {
      StubTarget::Function(_) => {
        let path = env
          .scopes
          .python_member_path(&name.value, span)
          .ok_or_else(|| span.error("`#[pyi]` requires an imported Python function"))?;
        if let Some(class) = self.classes.get(&path) {
          return Err(duplicate_signature(name, class.constructor.span));
        }
        let signature = Callable::declared(env, stub)?;
        if let Some(prior) = self.functions.insert(path, span.at(Arc::new(signature))) {
          return Err(duplicate_signature(name, prior.span));
        }
        return Ok(());
      }
      StubTarget::Constructor(owner)
      | StubTarget::Attribute(owner)
      | StubTarget::Key(owner)
      | StubTarget::Method(owner)
      | StubTarget::Call(owner)
      | StubTarget::GetItem(owner)
      | StubTarget::Iter(owner) => owner,
    };
    let ty = env.ty(
      &owner
        .span
        .at(TypeKind::Named(owner.value.clone(), Vec::new())),
      &[],
    )?;
    let Ty::PythonClass(path) = &ty else {
      return Err(
        owner
          .span
          .error("`#[pyi] impl` requires an imported Python class"),
      );
    };
    if let Some(function) = self.functions.get(path.as_str()) {
      return Err(duplicate_signature(name, function.span));
    }
    let class = self
      .classes
      .entry(path.to_string())
      .or_insert_with(|| Class {
        constructor: owner.span.at(Arc::new(Callable {
          name: path.to_string(),
          result: ty.clone(),
          params: None,
          alternatives: Vec::new(),
          discard: false,
          source: None,
        })),
        members: Members::default(),
      });
    if !matches!(stub.target, StubTarget::Constructor(_)) {
      return class.members.define(env, stub);
    }
    let signature = Callable::declared(env, stub)?;
    if signature.result != ty {
      return Err(
        stub
          .result
          .span
          .error("a Python constructor must return `Self`"),
      );
    }
    if class.constructor.value.params.is_some() {
      return Err(duplicate_signature(name, class.constructor.span));
    }
    class.constructor = span.at(Arc::new(Callable {
      name: path.to_string(),
      ..signature
    }));
    Ok(())
  }
}

impl Members {
  fn item(&self, literal_key: Option<&str>) -> Option<&Declaration> {
    if let Some(key) = literal_key
      && let Some(declaration) = self.keys.get(key)
    {
      return Some(declaration);
    }
    self.getitem.as_ref()
  }

  fn define(&mut self, env: &Environment<'_>, stub: &PythonStub) -> Result<()> {
    let name = &stub.name;
    let span = name.span;
    let previous = match stub.target {
      StubTarget::Method(_) | StubTarget::Attribute(_) => {
        let member = if matches!(stub.target, StubTarget::Method(_)) {
          Member::Method(Arc::new(Callable::declared(env, stub)?))
        } else {
          let ty = env.ty(&stub.result, &[])?;
          if !ty.valid_python_item() {
            return Err(
              stub
                .result
                .span
                .error(format!("unsupported Python attribute type `{ty}`"))
                .help("Use `PyObject` to keep a mutable Python object live."),
            );
          }
          Member::Attribute(ty)
        };
        self
          .named
          .insert(name.value.clone(), span.at(member))
          .map(|prior| prior.span)
      }
      StubTarget::Key(ref owner) => {
        let ty = env.ty(&stub.result, &[])?;
        let label = format!("{}[{:?}]", owner.value, name.value);
        let Some(signature) = Callable::live_result(label, ty.clone(), None) else {
          return Err(
            stub
              .result
              .span
              .error(format!("unsupported Python key type `{ty}`"))
              .help("Use `PyObject` to keep a mutable Python object live."),
          );
        };
        if let Some(prior) = self.keys.insert(name.value.clone(), span.at(signature)) {
          return Err(
            span
              .error(format!("duplicate Python key {:?}", name.value))
              .previous(prior.span),
          );
        }
        None
      }
      StubTarget::Call(_) => self
        .invoke
        .replace(span.at(Arc::new(Callable::declared(env, stub)?)))
        .map(|prior| prior.span),
      StubTarget::GetItem(_) => {
        if !matches!(stub.params.as_slice(), [key] if !key.optional && !key.keyword_only) {
          return Err(span.error(
            "a Python `getitem` signature needs exactly one required key passed positionally",
          ));
        }
        let signature = Callable::declared(env, stub)?;
        if signature.discard || !signature.result.live_python_read() {
          return Err(
            stub
              .result
              .span
              .error(format!(
                "unsupported Python item type `{}`",
                signature.result
              ))
              .help("Use `PyObject` to keep a mutable Python object live."),
          );
        }
        self
          .getitem
          .replace(span.at(Arc::new(signature)))
          .map(|prior| prior.span)
      }
      StubTarget::Iter(_) => {
        if !stub.params.is_empty() {
          return Err(span.error("a Python `iter` signature takes only `self`"));
        }
        let signature = Callable::declared(env, stub)?;
        if !matches!(signature.result, Ty::PythonIterator(_)) {
          return Err(
            stub
              .result
              .span
              .error("a Python `iter` signature must return `Iterator<T>`")
              .help("Import `python::collections::abc::Iterator` and specify the item type."),
          );
        }
        self
          .iter
          .replace(span.at(Arc::new(signature)))
          .map(|prior| prior.span)
      }
      StubTarget::Function(_) | StubTarget::Constructor(_) => unreachable!(),
    };
    if let Some(prior) = previous {
      return Err(duplicate_signature(name, prior));
    }
    Ok(())
  }
}

impl Callable {
  fn collection_read(ty: &Ty, key: &Ty, value: &Ty, default: Option<Ty>) -> Option<Arc<Self>> {
    let mut params = vec![Parameter {
      name: "key".into(),
      ty: if *key == Ty::PyObject {
        Input::Dynamic
      } else {
        Input::Python(key.clone())
      },
      passing: Passing::Positional,
      optional: false,
    }];
    let (method, result) = if let Some(default) = default {
      params.push(Parameter {
        name: "default".into(),
        ty: Input::Dynamic,
        passing: Passing::Positional,
        optional: true,
      });
      // A mutable or unclassified default leaves the result dynamic.
      // It cannot invalidate the known key contract.
      let result = value.with_python_default(default);
      let live = if result.valid_python_item() {
        result
      } else {
        Ty::PyObject
      };
      ("get", live)
    } else {
      ("__getitem__", value.clone())
    };
    Self::live_signature(format!("{ty}.{method}"), result, Some(params), None)
  }

  // The call remains fully Python-owned. Only its live result acquires
  // a type, so an uncertain default never changes the argument hints.
  fn live_result(name: String, result: Ty, source: Option<PathBuf>) -> Option<Arc<Self>> {
    Self::live_signature(name, result, None, source)
  }

  fn live_signature(
    name: String,
    result: Ty,
    params: Option<Vec<Parameter>>,
    source: Option<PathBuf>,
  ) -> Option<Arc<Self>> {
    if !result.valid_python_item() {
      return None;
    }
    TypeSize::default().include(&result, Span::default()).ok()?;
    Some(Arc::new(Self {
      name,
      params,
      result,
      alternatives: Vec::new(),
      discard: false,
      source,
    }))
  }

  fn declared(env: &Environment<'_>, stub: &PythonStub) -> Result<Self> {
    unique(
      stub
        .params
        .iter()
        .map(|p| &p.name)
        .filter(|n| n.value != "_"),
      "Python parameter",
    )?;
    let mut params = Vec::new();
    for p in &stub.params {
      let ty = if let Some(annotation) = &p.ty {
        let ty = env.ty(annotation, &[])?;
        let span = annotation.span;
        argument(env.transparent.host_type(&ty, span)?.as_ref(), span)?;
        Input::Goo(ty)
      } else {
        Input::Dynamic
      };
      params.push(Parameter {
        name: p.name.value.clone(),
        ty,
        passing: if p.keyword_only {
          Passing::Keyword
        } else if p.name.value == "_" {
          Passing::Positional
        } else {
          Passing::Either
        },
        optional: p.optional,
      });
    }
    let result = env.ty(&stub.result, &[])?;
    if !checked_value(
      env
        .transparent
        .host_type(&result, stub.result.span)?
        .as_ref(),
    ) {
      return Err(
        stub
          .result
          .span
          .error(format!("unsupported Python signature result `{result}`")),
      );
    }
    Ok(Self {
      name: stub.name.value.clone(),
      params: Some(params),
      alternatives: Vec::new(),
      discard: matches!(stub.result.value, TypeKind::OmittedResult),
      result,
      source: None,
    })
  }

  pub fn explain(&self, error: Diagnostic) -> Diagnostic {
    if let Some(path) = &self.source
      && error.help.is_none()
    {
      return error.help(format!(
        "Check the Python signature for `{}` in `{}`.",
        self.name,
        path.display()
      ));
    }
    error
  }

  // Return the parameter types in evaluation order. Only Python decides
  // how to supply an omitted default or reorder the actual keywords.
  fn arguments<'a>(
    &self,
    params: Option<&'a [Parameter]>,
    positional: usize,
    named: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Vec<&'a Input>> {
    let Some(params) = params else {
      return Ok(Vec::new());
    };
    let max = params.partition_point(|p| p.passing != Passing::Keyword);
    if positional > max {
      return Err(span.error(format!(
        "too many positional arguments for `{}`, expected at most {}, found {positional}",
        self.name, max
      )));
    }
    let mut types = params[..positional]
      .iter()
      .map(|p| &p.ty)
      .collect::<Vec<_>>();
    let mut supplied = vec![false; params.len()];
    supplied[..positional].fill(true);
    for (name, _) in named {
      let Some(index) = params
        .iter()
        .position(|p| p.passing != Passing::Positional && p.name == name.value)
      else {
        return Err(name.span.error(format!(
          "unknown keyword `{}` for `{}`",
          name.value, self.name
        )));
      };
      if supplied[index] {
        return Err(name.span.error(format!(
          "argument `{}` was already supplied positionally",
          name.value
        )));
      }
      supplied[index] = true;
      types.push(&params[index].ty);
    }
    for (index, p) in params.iter().enumerate() {
      if !supplied[index] && !p.optional {
        let label = if p.passing == Passing::Positional {
          (index + 1).to_string()
        } else {
          format!("`{}`", p.name)
        };
        return Err(span.error(format!("missing argument {label} for `{}`", self.name)));
      }
    }
    Ok(types)
  }
}
