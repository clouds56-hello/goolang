//! Resolve Python declarations after Goo aliases and ordinary imports.
//! Two files can describe different subsets of a library's interface.

mod overloads;
mod reader;
mod sources;

use super::*;
pub(crate) use overloads::Selection;
use std::{path::PathBuf, sync::Arc};

pub(crate) fn argument(ty: &Ty, span: Span) -> Result<()> {
  match ty {
    Ty::Never | Ty::PyObject | Ty::PythonClass(_) | Ty::ByteArray | Ty::MemoryView | Ty::Range => {
      Ok(())
    }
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
#[derive(Debug)]
pub(crate) enum Input {
  Goo(Ty),
  Python(Ty),
  Dynamic,
}

#[derive(Debug)]
struct Parameter {
  name: String,
  ty: Input,
  passing: Passing,
  optional: bool,
}

#[derive(Debug)]
struct Alternative {
  params: Option<Vec<Parameter>>,
  result: Ty,
}

#[derive(Debug)]
pub(crate) struct Callable {
  pub name: String,
  params: Option<Vec<Parameter>>,
  alternatives: Vec<Alternative>,
  pub result: Ty,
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
  invoke: Option<Declaration>,
  members: BTreeMap<String, crate::Spanned<Member>>,
}

#[derive(Debug, Default)]
struct File {
  functions: BTreeMap<String, Declaration>,
  classes: BTreeMap<String, Class>,
}

#[derive(Debug, Default)]
pub(crate) struct Interfaces {
  files: BTreeMap<usize, File>,
  sources: Vec<sources::Sources>,
}

impl Interfaces {
  pub(super) fn resolve(env: &Environment<'_>, stubs: &[PythonStub]) -> Result<Self> {
    let mut result = Self {
      sources: env
        .scopes
        .python_type_paths
        .iter()
        .map(|roots| sources::Sources::new(roots))
        .collect(),
      ..Self::default()
    };
    for stub in stubs {
      result
        .files
        .entry(stub.name.span.file)
        .or_default()
        .define(env, stub)?;
    }
    Ok(result)
  }

  fn sources(&self, scopes: &Scopes, span: Span) -> Option<&sources::Sources> {
    self.sources.get(scopes.package_id(span))
  }

  pub fn accepts(&self, scopes: &Scopes, span: Span, actual: &str, expected: &str) -> bool {
    self
      .sources(scopes, span)
      .is_some_and(|s| s.accepts(actual, expected))
  }

  pub fn function(&self, scopes: &Scopes, name: &Ident) -> Option<Arc<Callable>> {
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
      .and_then(|s| s.lookup(&path, None));
    // A #[pyi] impl always promises the constructor's class even
    // without a `new` declaration.
    match (declared, inferred) {
      (Some(constructor), Some(sig)) if constructor.result == sig.result => Some(sig),
      (Some(constructor), _) => Some(constructor.clone()),
      (None, sig) => sig,
    }
  }

  pub fn attribute(&self, scopes: &Scopes, ty: &Ty, member: &Ident) -> Option<Ty> {
    let Ty::PythonClass(path) = ty else {
      return None;
    };
    if let Some(declared) = self
      .files
      .get(&member.span.file)
      .and_then(|f| f.classes.get(path.as_str()))
      .and_then(|class| class.members.get(&member.value))
    {
      return match &declared.value {
        Member::Attribute(ty) => Some(ty.clone()),
        Member::Method(_) => None,
      };
    }
    self
      .sources(scopes, member.span)?
      .attribute(path, &member.value)
  }

  pub fn method(&self, scopes: &Scopes, ty: &Ty, member: &Ident) -> Option<Arc<Callable>> {
    self.member(scopes, ty, member.span, Some(&member.value))
  }

  pub fn invoke(&self, scopes: &Scopes, ty: &Ty, span: Span) -> Option<Arc<Callable>> {
    self.member(scopes, ty, span, None)
  }

  fn member(
    &self,
    scopes: &Scopes,
    ty: &Ty,
    span: Span,
    method: Option<&str>,
  ) -> Option<Arc<Callable>> {
    let Ty::PythonClass(path) = ty else {
      return None;
    };
    if let Some(class) = self
      .files
      .get(&span.file)
      .and_then(|f| f.classes.get(path.as_str()))
    {
      match method {
        Some(name) => {
          if let Some(declared) = class.members.get(name) {
            return match &declared.value {
              Member::Method(signature) => Some(signature.clone()),
              Member::Attribute(_) => None,
            };
          }
        }
        None => {
          if let Some(invoke) = &class.invoke {
            return Some(invoke.value.clone());
          }
        }
      }
    }
    self
      .sources(scopes, span)?
      .lookup(path, Some(method.unwrap_or("__call__")))
  }
}

impl File {
  fn define(&mut self, env: &Environment<'_>, stub: &PythonStub) -> Result<()> {
    let name = &stub.name;
    let span = name.span;
    let duplicate = |previous| {
      span
        .error(format!("duplicate Python signature for `{}`", name.value))
        .previous(previous)
    };
    let owner = match &stub.target {
      StubTarget::Function(_) => {
        let path = env
          .scopes
          .python_member_path(&name.value, span)
          .ok_or_else(|| span.error("`#[pyi]` requires an imported Python function"))?;
        if let Some(class) = self.classes.get(&path) {
          return Err(duplicate(class.constructor.span));
        }
        let signature = Callable::declared(env, stub)?;
        if let Some(prior) = self.functions.insert(path, span.at(Arc::new(signature))) {
          return Err(duplicate(prior.span));
        }
        return Ok(());
      }
      StubTarget::Constructor(owner)
      | StubTarget::Attribute(owner)
      | StubTarget::Method(owner)
      | StubTarget::Call(owner) => owner,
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
      return Err(duplicate(function.span));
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
          source: None,
        })),
        invoke: None,
        members: BTreeMap::new(),
      });
    let previous = match stub.target {
      StubTarget::Constructor(_) => {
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
          return Err(duplicate(class.constructor.span));
        }
        class.constructor = span.at(Arc::new(Callable {
          name: path.to_string(),
          ..signature
        }));
        None
      }
      StubTarget::Method(_) | StubTarget::Attribute(_) => {
        let member = if matches!(stub.target, StubTarget::Method(_)) {
          Member::Method(Arc::new(Callable::declared(env, stub)?))
        } else {
          let ty = env.ty(&stub.result, &[])?;
          if !checked_value(&ty) || !ty.live_python_attribute() {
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
        class
          .members
          .insert(name.value.clone(), span.at(member))
          .map(|prior| prior.span)
      }
      StubTarget::Call(_) => class
        .invoke
        .replace(span.at(Arc::new(Callable::declared(env, stub)?)))
        .map(|prior| prior.span),
      StubTarget::Function(_) => unreachable!(),
    };
    if let Some(prior) = previous {
      return Err(duplicate(prior));
    }
    Ok(())
  }
}

impl Callable {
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
      let ty = env.ty(&p.ty, &[])?;
      argument(&ty, p.ty.span)?;
      params.push(Parameter {
        name: p.name.value.clone(),
        ty: Input::Goo(ty),
        passing: if p.name.value == "_" {
          Passing::Positional
        } else {
          Passing::Either
        },
        optional: p.optional,
      });
    }
    let result = env.ty(&stub.result, &[])?;
    if result != Ty::Unit && !checked_value(&result) {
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
