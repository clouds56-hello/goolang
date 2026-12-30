//! Only an omitted return annotation with local propagation needs a
//! preliminary check. Resolve selected callees first, then check the
//! complete package normally with the inferred contracts in scope.

use super::*;
use crate::resolve::Signature;
use generated::references::Propagation;
use std::collections::BTreeSet;

#[derive(Default)]
pub(in crate::check) struct Probe {
  dependency: Option<usize>,
}

impl Probe {
  pub(in crate::check) fn call(
    &mut self,
    id: usize,
    sig: &Signature<'_>,
    span: Span,
  ) -> Result<()> {
    if sig.result == Ty::Never {
      self.dependency = Some(id);
      return Err(recursive(sig, span));
    }
    Ok(())
  }
}

fn recursive(sig: &Signature<'_>, span: Span) -> Diagnostic {
  span
    .error(format!(
      "cannot infer the recursive result of `{}`",
      sig.name.value
    ))
    .help("Give one function in the cycle an explicit Result return type.")
}

pub(crate) fn infer_signatures(env: &mut Environment<'_>) -> Result<()> {
  let mut defaults = BTreeMap::new();
  let mut pending = Vec::new();
  for (id, sig) in env.functions.iter_mut().enumerate() {
    if sig.binding.is_some() || !sig.omitted_result() {
      continue;
    }
    match generated::references::body_propagation(sig.body) {
      Propagation::None => continue,
      Propagation::Context => {
        defaults.insert(id, sig.result.clone());
      }
      Propagation::Direct => check_inferred(sig)?,
    }
    // No source annotation can denote Never. Keep it private to the
    // probe until the declaration's successful and failing paths agree.
    sig.result = Ty::Never;
    pending.push(id);
    if sig.class_method() {
      env.python.refresh_method(sig, &env.types);
    }
  }
  python::infer_class_fields(env);
  // An initializer can call a method whose success type itself depends
  // on a field. Repeat only when a dynamic field gains a known type.
  // Each initializer field can make that transition at most once.
  loop {
    infer_pending(env, &pending, &defaults)?;
    if !python::infer_class_fields(env) {
      return Ok(());
    }
    for &id in &pending {
      env.functions[id].result = Ty::Never;
    }
  }
}

fn infer_pending(
  env: &mut Environment<'_>,
  pending: &[usize],
  defaults: &BTreeMap<usize, Ty>,
) -> Result<()> {
  let mut stack = Vec::new();
  let mut recursive_defaults = Vec::new();
  for &root in pending {
    if env.functions[root].result != Ty::Never {
      continue;
    }
    stack.push(root);
    while let Some(&id) = stack.last() {
      let sig = &env.functions[id];
      let mut generated = Generated::for_results();
      let result = infer_body(env, &mut generated, id, sig, defaults.contains_key(&id));
      if let Some(dep) = generated.result_probe.unwrap().dependency {
        if !stack.contains(&dep) {
          stack.push(dep);
          continue;
        }
        if matches!(result, Ok(None)) {
          recursive_defaults.push(id);
        }
      }
      let sig = &mut env.functions[id];
      if let Some(ty) = result? {
        check_inferred(sig)?;
        sig.result = ty;
        sig.implicit_python_result = false;
      } else {
        sig.result = defaults[&id].clone();
      }
      if sig.class_method() {
        env.python.refresh_method(sig, &env.types);
      }
      stack.pop();
    }
  }
  // A recursive call can interrupt the probe before it reaches `with`.
  // Keep ordinary recursion through a cleanup-only manager. A status
  // hook that makes the tentative default wrong needs an annotation.
  for id in recursive_defaults {
    let sig = &env.functions[id];
    if infer_body(env, &mut Generated::for_results(), id, sig, true)?.is_some() {
      return Err(recursive(sig, sig.name.span));
    }
  }
  Ok(())
}

fn check_inferred(sig: &Signature<'_>) -> Result<()> {
  if matches!(sig.source.kind, ItemKind::Function { test: true, .. }) {
    return Err(
      sig
        .name
        .span
        .error("a test cannot return an inferred Result")
        .help("Handle the failure in the test or propagate it from a helper."),
    );
  }
  Ok(())
}

fn infer_body<'a>(
  env: &Environment<'a>,
  generated: &mut Generated,
  id: usize,
  sig: &Signature<'a>,
  optional: bool,
) -> Result<Option<Ty>> {
  let mut b = Builder::new(env, generated, sig.generics, None);
  b.bind_inputs(id, sig)?;
  b.inferred = Some(Box::default());
  let checked = b.block(sig.body, Hint::InferReturn, true);
  let inferred = b.inferred.unwrap();
  if optional && !inferred.propagates {
    // The full check will use the original contract and its literal
    // hints. In particular a Python manager alone implies no Result.
    return Ok(None);
  }
  checked?;
  inferred.result(sig.name.span).map(Some)
}

#[derive(Default)]
pub(in crate::check) struct Inferred {
  pub(in crate::check) propagates: bool,
  success: Option<Ty>,
  errors: BTreeSet<Ty>,
}

impl Inferred {
  pub(super) fn failure(&mut self, ty: Ty) {
    self.errors.insert(ty);
  }

  pub(in crate::check) fn success(&mut self, ty: Ty, span: Span) -> Result<()> {
    let Some(previous) = &self.success else {
      self.success = Some(ty);
      return Ok(());
    };
    if fits(&ty, previous) {
      return Ok(());
    }
    self.success = Some(if fits(previous, &ty) {
      ty
    } else if ty == Ty::NoneType || *previous == Ty::NoneType {
      Ty::union(vec![previous.clone(), ty])
    } else {
      return Err(
        span
          .error(format!(
            "incompatible inferred successes {previous} and {ty}"
          ))
          .help("Declare an explicit Result return type to choose a common success type."),
      );
    });
    Ok(())
  }

  // A status hook owns all the failure paths inside its block. Only
  // explicit successful function returns cross the boundary unchanged.
  pub(in crate::check) fn merge_returns(&mut self, body: Self, span: Span) -> Result<()> {
    if let Some(ty) = body.success {
      self.success(ty, span)?;
    }
    Ok(())
  }

  pub(super) fn observe(&mut self, ty: Ty, span: Span) -> Result<()> {
    if ty == Ty::Never {
      return Ok(());
    }
    if let Some((ok, err)) = ty.result_parts() {
      self.failure(err.clone());
      self.success(ok.clone(), span)
    } else {
      self.success(ty, span)
    }
  }

  pub(in crate::check) fn lambda_result(self, span: Span, required: bool) -> Result<Ty> {
    if !required && self.errors.is_empty() {
      return Ok(self.success.unwrap_or(Ty::NoneType));
    }
    self.result(span)
  }

  pub(in crate::check) fn result(self, span: Span) -> Result<Ty> {
    if self.errors.is_empty() {
      return Err(
        span
          .error("cannot infer the propagated error type")
          .help("Declare the function's return type explicitly."),
      );
    }
    let ty = Ty::result(
      self.success.unwrap_or(Ty::NoneType),
      Ty::union(self.errors.into_iter().collect()),
    );
    TypeSize::default().include(&ty, span)?;
    ty.validate(false, span)?;
    Ok(ty)
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn inferred_hint(&self, expr: &Expr) -> Hint<'static> {
    if forwards_result(expr) {
      Hint::InferReturn
    } else {
      Hint::Value(None)
    }
  }

  // Result::Err(x) supplies the error, but needs a sibling return for
  // the success type. Check the complete constructor in the final pass.
  pub(in crate::check) fn infer_constructor(&mut self, expr: &Expr) -> Result<bool> {
    let Some(call) = expr.value.call_site() else {
      return Ok(false);
    };
    let ExprKind::Variant(path, variant) = &call.callee.value else {
      return Ok(false);
    };
    if !path.args.is_empty() || !call.types.is_empty() || !call.named.is_empty() {
      return Ok(false);
    }
    let [arg] = call.positional else {
      return Ok(false);
    };
    let Some((ok, err)) = self.env.lookup_type(&path.name).and_then(Ty::result_parts) else {
      return Ok(false);
    };
    let (field, other) = match variant.value.as_str() {
      "Ok" => (ok, err),
      "Err" => (err, ok),
      _ => return Ok(false),
    };
    let value = self.expr(arg, (!field.has_param()).then_some(field))?;
    if value.ty != Ty::Never {
      let inferred = self.inferred.as_mut().unwrap();
      if variant.value == "Ok" {
        inferred.success(value.ty, arg.span)?;
        if !other.has_param() {
          inferred.failure(other.clone());
        }
      } else {
        if let Some(handler) = &mut self.handler {
          handler.returns_result = true;
        }
        inferred.failure(value.ty);
        if !other.has_param() {
          inferred.success(other.clone(), expr.span)?;
        }
      }
    }
    Ok(true)
  }
}
