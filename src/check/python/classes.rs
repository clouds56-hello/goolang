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
    let Some(&id) = class.methods.get("__init__") else {
      continue;
    };
    let sig = &env.functions[id];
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
