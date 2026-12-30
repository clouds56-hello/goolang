//! A defined class has a distinct Python identity. Its members follow the
//! same checking and late lookup rules as imported Python signatures.

use super::*;
use crate::ir::{CLASS_PREFIX, PythonClass, PythonMethod};

impl Interfaces {
  pub(crate) fn define_class(&mut self, name: &TypeName, base: &TypeName, public: bool) {
    self.classes.insert(
      name.as_str().to_owned(),
      PythonClass {
        name: name.rsplit("::").next().unwrap().to_owned(),
        public,
        base: base.as_str().to_owned(),
        methods: BTreeMap::new(),
        fields: BTreeMap::new(),
      },
    );
  }

  pub(crate) fn class_key<'a>(&self, scopes: &'a Scopes, name: &'a Ident) -> Option<&'a str> {
    if self.classes.is_empty() {
      return None;
    }
    let key = scopes.ident(name)?;
    self.classes.contains_key(key).then_some(key)
  }

  pub(crate) fn imported_static_owner(
    &self,
    scopes: &Scopes,
    class: &Ident,
    member: &Ident,
  ) -> Option<Ty> {
    let path = scopes.python_member_path(&class.value, class.span)?;
    self
      .sources(scopes, class.span)?
      .has_static_method(&path, &member.value)
      .then(|| Ty::PythonClass(path.into()))
  }

  pub(super) fn base_path<'a>(&'a self, path: &'a str) -> &'a str {
    path
      .strip_prefix(CLASS_PREFIX)
      .and_then(|name| self.classes.get(name))
      .map_or(path, |class| &class.base)
  }

  pub(super) fn resolve_classes(env: &mut Environment<'_>, module: &Module) -> Result<()> {
    if env.python.classes.is_empty() {
      return Ok(());
    }
    let python = &mut env.python;
    for (id, sig) in env.functions.iter().enumerate() {
      if !sig.class_method() {
        continue;
      }
      let (key, name) = sig.name.value.rsplit_once("::").unwrap();
      let span = sig.name.span;
      let Some(class) = python.classes.get_mut(key) else {
        return Err(span.error("expected a declared Python class"));
      };
      let decorators = sig
        .source
        .implementation()
        .unwrap()
        .python_decorators
        .iter()
        .map(|d| {
          let path = env
            .scopes
            .python_member_path(&d.value, d.span)
            .ok_or_else(|| d.span.error("expected an imported Python method decorator"))?;
          if matches!(
            path.as_str(),
            "builtins.staticmethod" | "builtins.classmethod" | "builtins.property"
          ) {
            return Err(
              d.span
                .error("a Python method decorator must preserve method binding"),
            );
          }
          Ok(path)
        })
        .collect::<Result<_>>()?;
      class.methods.insert(
        name.to_owned(),
        PythonMethod {
          function: id,
          is_static: sig.static_method(),
          decorators,
        },
      );
      let instance = &env.types[key];
      let owner = instance.python_declaration().unwrap().clone();
      let result = sig.result.result_parts().map_or(&sig.result, |(ok, _)| ok);
      if name == "__init__" {
        if sig.result != Ty::NoneType {
          return Err(span.error("a Python initializer must return `()`"));
        }
        python
          .constructors
          .insert(key.to_owned(), Callable::class_method(sig, key, instance));
      }
      let signature = Callable::class_method(sig, &format!("{key}.{name}"), result);
      python
        .views
        .entry(owner)
        .or_default()
        .named
        .insert(name.to_owned(), span.at(Member::Method(signature)));
    }
    // An inherited constructor takes the base's arguments, but each
    // overload now produces the subclass. Unknown parameters stay dynamic.
    for item in &module.items {
      let ItemKind::PythonClass(_) = &item.kind else {
        continue;
      };
      let key = &item.name.value;
      if python.constructors.contains_key(key) {
        continue;
      }
      let base = &python.classes[key].base;
      let span = item.name.span;
      let instance = &env.types[key];
      let inherited = python
        .files
        .get(&span.file)
        .and_then(|file| file.classes.get(base))
        .map(|class| class.constructor.value.clone())
        .filter(|ctor| ctor.params.is_some())
        .or_else(|| {
          python
            .sources(env.scopes, span)?
            .lookup(base, None, Some(instance))
        });
      let mut constructor = inherited
        .unwrap_or_else(|| Callable::live_result(key.clone(), instance.clone(), None).unwrap());
      let sig = Arc::make_mut(&mut constructor);
      sig.name.clone_from(key);
      sig.result.clone_from(instance);
      for case in &mut sig.alternatives {
        case.result.clone_from(instance);
      }
      python.constructors.insert(key.clone(), constructor);
    }
    Ok(())
  }

  pub(crate) fn method_id(&self, receiver: &Ty, name: &Ident) -> Option<usize> {
    let key = receiver.python_declaration()?.as_str();
    Some(self.classes.get(key)?.methods.get(&name.value)?.function)
  }

  // Result inference can discover a new success type. Python sees
  // that type on success and an exception on the failure path.
  pub(crate) fn refresh_method(&mut self, sig: &Signature<'_>, types: &BTreeMap<String, Ty>) {
    let (key, name) = sig.name.value.rsplit_once("::").unwrap();
    let owner = types[key].python_declaration().unwrap();
    let members = self.views.get_mut(owner).unwrap();
    let method = members.named.get_mut(name).unwrap();
    let Member::Method(signature) = &mut method.value else {
      unreachable!()
    };
    let result = match &sig.result {
      Ty::Never => &Ty::PyObject,
      ty => ty.result_parts().map_or(ty, |(ok, _)| ok),
    };
    Arc::make_mut(signature).result.clone_from(result);
  }

  pub(crate) fn define_fields(
    &mut self,
    owner: &TypeName,
    fields: BTreeMap<String, crate::Spanned<Ty>>,
  ) -> bool {
    let class = self.classes.get_mut(owner.as_str()).unwrap();
    let members = self.views.entry(owner.clone()).or_default();
    let mut refined = false;
    for (name, field) in fields {
      if class.methods.contains_key(&name) {
        continue;
      }
      if let Some(previous) = class.fields.get(&name) {
        if *previous != Ty::PyObject || field.value == Ty::PyObject {
          continue;
        }
        refined = true;
      }
      class.fields.insert(name.clone(), field.value.clone());
      members
        .named
        .insert(name, field.span.at(Member::Attribute(field.value)));
    }
    refined
  }
}

impl Callable {
  fn class_method(sig: &Signature<'_>, name: &str, result: &Ty) -> Arc<Self> {
    let first = usize::from(!sig.static_method());
    let positional = (first..sig.params.len())
      .rfind(|&i| sig.label(i).is_none())
      .map_or(first, |i| i + 1);
    let params = sig
      .params
      .iter()
      .enumerate()
      .skip(first)
      .map(|(i, ty)| Parameter {
        name: sig
          .label(i)
          .map_or_else(|| "_".to_owned(), |n| n.value.clone()),
        ty: if *ty == Ty::PythonDynamic {
          Input::Dynamic
        } else {
          Input::Goo(ty.clone())
        },
        passing: if i < positional {
          Passing::Positional
        } else {
          Passing::Either
        },
        optional: i >= sig.required(),
      })
      .collect();
    Arc::new(Self {
      name: name.to_owned(),
      params: Some(params),
      alternatives: Vec::new(),
      result: result.clone(),
      discard: false,
      source: None,
    })
  }
}
