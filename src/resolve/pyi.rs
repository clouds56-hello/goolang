//! Resolve Python declarations after Goo aliases and ordinary imports.
//! Two files can describe different subsets of a library's interface.

use super::*;

pub(crate) fn argument(ty: &Ty, span: Span) -> Result<()> {
  match ty {
    Ty::Never | Ty::PyObject | Ty::PythonClass(_) | Ty::ByteArray | Ty::MemoryView | Ty::Range => {
      Ok(())
    }
    ty if ty.scalar().is_some() => Ok(()),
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
  match ty {
    Ty::List(_) | Ty::Tuple(_) => ty.parts().all(checked_value),
    Ty::Dict(key, value) => **key == Ty::Str && checked_value(value),
    Ty::PyObject | Ty::PythonClass(_) | Ty::ByteArray => true,
    _ => ty.scalar().is_some(),
  }
}

#[derive(Debug)]
pub(crate) struct Parameter {
  pub name: String,
  pub ty: Ty,
  pub optional: bool,
}

#[derive(Debug)]
pub(crate) struct Callable {
  pub name: String,
  pub params: Option<Vec<Parameter>>,
  pub result: Ty,
  span: Span,
}

#[derive(Debug)]
struct Class {
  constructor: Callable,
  invoke: Option<Callable>,
  methods: BTreeMap<String, Callable>,
}

#[derive(Debug, Default)]
struct File {
  functions: BTreeMap<String, Callable>,
  classes: BTreeMap<String, Class>,
}

#[derive(Debug, Default)]
pub(crate) struct Interfaces {
  files: BTreeMap<usize, File>,
}

impl Interfaces {
  pub(super) fn resolve(env: &Environment<'_>, stubs: &[PythonStub]) -> Result<Self> {
    let mut result = Self::default();
    for stub in stubs {
      result
        .files
        .entry(stub.name.span.file)
        .or_default()
        .define(env, stub)?;
    }
    Ok(result)
  }

  pub fn function(&self, scopes: &Scopes, name: &Ident) -> Option<&Callable> {
    let file = self.files.get(&name.span.file)?;
    let path = scopes.python_member_path(&name.value, name.span)?;
    file
      .functions
      .get(&path)
      .or_else(|| file.classes.get(&path).map(|class| &class.constructor))
  }

  fn class(&self, ty: &Ty, span: Span) -> Option<&Class> {
    let Ty::PythonClass(path) = ty else {
      return None;
    };
    self.files.get(&span.file)?.classes.get(path.as_str())
  }

  pub fn method(&self, receiver: &Ty, member: &Ident) -> Option<&Callable> {
    self
      .class(receiver, member.span)?
      .methods
      .get(&member.value)
  }

  pub fn invoke(&self, ty: &Ty, span: Span) -> Option<&Callable> {
    self.class(ty, span)?.invoke.as_ref()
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
        ty,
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
    let signature = Callable {
      name: name.value.clone(),
      params: Some(params),
      result,
      span,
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
        if let Some(prior) = self.functions.insert(path, signature) {
          return Err(duplicate(prior.span));
        }
        return Ok(());
      }
      StubTarget::Constructor(owner) | StubTarget::Method(owner) | StubTarget::Call(owner) => owner,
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
        constructor: Callable {
          name: path.to_string(),
          result: ty.clone(),
          params: None,
          span: owner.span,
        },
        invoke: None,
        methods: BTreeMap::new(),
      });
    let previous = match stub.target {
      StubTarget::Constructor(_) => {
        if signature.result != ty {
          return Err(
            stub
              .result
              .span
              .error("a Python constructor must return `Self`"),
          );
        }
        if class.constructor.params.is_some() {
          return Err(duplicate(class.constructor.span));
        }
        class.constructor = Callable {
          name: path.to_string(),
          ..signature
        };
        None
      }
      StubTarget::Method(_) => class.methods.insert(name.value.clone(), signature),
      StubTarget::Call(_) => class.invoke.replace(signature),
      StubTarget::Function(_) => unreachable!(),
    };
    if let Some(prior) = previous {
      return Err(duplicate(prior.span));
    }
    Ok(())
  }
}

impl Callable {
  // Return the parameter types in evaluation order. Only Python decides
  // how to supply an omitted default or reorder the actual keywords.
  pub fn arguments(
    &self,
    positional: usize,
    named: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Vec<&Ty>> {
    let Some(params) = &self.params else {
      return Ok(Vec::new());
    };
    if positional > params.len() {
      return Err(span.error(format!(
        "too many positional arguments for `{}`, expected at most {}, found {positional}",
        self.name,
        params.len()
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
        .position(|p| p.name != "_" && p.name == name.value)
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
        let label = if p.name == "_" {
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
