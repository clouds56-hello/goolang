//! Infer initializer fields before checking method bodies, so lookup
//! in another file is independent of the order we lower the package.

use super::*;

// A public Goo function can have a Goo-only ABI for another target.
// Every class method can be invoked by Python, including private types.
pub(in crate::check) fn check_method_abi(f: &Function) -> Result<()> {
  for ty in &f.params {
    if let Ty::Function(params, result) = callables::payload(ty) {
      callables::validate(params, result, f.span)?;
    } else if !checked_value(ty) {
      return Err(
        f.span
          .error(format!("unsupported Python method parameter `{ty}`")),
      );
    }
  }
  let (ty, _) = f.python_result();
  if !checked_value(ty) {
    return Err(
      f.span
        .error(format!("unsupported Python method result `{ty}`")),
    );
  }
  Ok(())
}

impl Builder<'_, '_> {
  pub(in crate::check) fn python_static_owner(&self, class: &Ident, member: &Ident) -> Option<&Ty> {
    let key = self.env.python.class_key(self.env.scopes, class)?;
    let method = self.env.python.classes[key].methods.get(&member.value)?;
    method.is_static.then(|| &self.env.types[key])
  }

  // Both spellings must read the live Python descriptor. Only a dot can
  // refer to a local variable shadowing the class object.
  pub(in crate::check) fn python_static_call<'e>(
    &self,
    callee: &'e ExprKind,
    locals: Option<&related::Scope<'_>>,
  ) -> Option<(&'e Ident, &'e Ident, Ty)> {
    self.env.scopes.python_imports.as_ref()?;
    let (class, name) = match callee {
      ExprKind::Variant(path, name) if path.args.is_empty() => (&path.name, name),
      ExprKind::Field(base, name) => {
        let ExprKind::Var(class) = &base.value else {
          return None;
        };
        let key = class.local_key();
        if self.vars.contains_key(key.as_ref())
          || locals.is_some_and(|s| s.contains_key(key.as_ref()))
        {
          return None;
        }
        (class, name)
      }
      _ => return None,
    };
    let owner = self.python_static_owner(class, name).cloned().or_else(|| {
      self
        .env
        .python
        .imported_static_owner(self.env.scopes, class, name)
    })?;
    Some((class, name, owner))
  }
}

fn self_field(target: &Expr) -> Option<&Ident> {
  if let ExprKind::Field(receiver, name) = &target.value
    && matches!(&receiver.value, ExprKind::Var(n) if n.value == "self")
  {
    return Some(name);
  }
  None
}

pub(in crate::check) fn infer_class_fields(env: &mut Environment<'_>) -> bool {
  if env.python.classes.is_empty() {
    return false;
  }
  let mut declarations = Vec::new();
  for class in env.python.classes.values() {
    let Some(init) = class.methods.get("__init__") else {
      continue;
    };
    let sig = &env.functions[init.function];
    let owner = sig.params[0].python_declaration().unwrap().clone();
    let mut generated = Generated::default();
    let builder = Builder::new(env, &mut generated, &[], None);
    let mut locals = related::Scope::new();
    for (slot, ty) in sig.params.iter().enumerate() {
      if let Some(name) = sig.label(slot) {
        locals.insert(
          name.local_key(),
          related::LocalType::owned(ty.clone().into_parameter_value(), false),
        );
      }
    }
    let mut fields = BTreeMap::new();
    // A competing assignment inside a branch or a loop can invalidate
    // an otherwise unambiguous initializer.
    let mut writes = BTreeMap::new();
    generated::references::assignments(sig.body, |target| {
      if let Some(name) = self_field(target) {
        *writes.entry(name.value.clone()).or_insert(0usize) += 1;
      }
    });
    for stmt in &sig.body.stmts {
      match &stmt.value {
        StmtKind::Let { pattern, ty, init } => {
          if let PatternKind::Bind(name, mutable) = &pattern.value {
            if name.value == "self" {
              break;
            }
            let ty = ty
              .as_ref()
              .and_then(|ty| builder.ty(ty).ok())
              .or_else(|| related::Preview::for_call(&builder).expr(init, Some(&locals)))
              .unwrap_or(Ty::PyObject);
            locals.insert(name.local_key(), related::LocalType::owned(ty, *mutable));
          }
        }
        StmtKind::AssignAccess(access, None, expr) if let Some(name) = self_field(access) => {
          let ty = if writes[&name.value] == 1 {
            related::Preview::for_call(&builder)
              .expr(expr, Some(&locals))
              .filter(|ty| {
                *ty != Ty::NoneType
                  && related::usable_hint(ty)
                  && checked_value(ty)
                  && ty.live_python_read()
              })
              .unwrap_or(Ty::PyObject)
          } else {
            Ty::PyObject
          };
          fields.insert(name.value.clone(), name.span.at(ty));
        }
        _ => {}
      }
    }
    declarations.push((owner, fields));
  }
  let mut refined = false;
  for (owner, fields) in declarations {
    refined |= env.python.define_fields(&owner, fields);
  }
  refined
}
