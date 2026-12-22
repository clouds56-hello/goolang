//! Only an omitted return annotation with local propagation needs a
//! preliminary check. Resolve selected callees first, then check the
//! complete package normally with the inferred contracts in scope.

use super::*;
use crate::resolve::Signature;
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
      return Err(
        span
          .error(format!(
            "cannot infer the recursive result of `{}`",
            sig.name.value
          ))
          .help("Give one function in the cycle an explicit Result return type."),
      );
    }
    Ok(())
  }
}

pub(crate) fn infer_signatures(env: &mut Environment<'_>) -> Result<()> {
  for sig in &mut env.functions {
    if sig.binding.is_some()
      || !sig.omitted_result()
      || !generated::references::body_propagates(sig.body)
    {
      continue;
    }
    if matches!(sig.source.kind, ItemKind::Function { test: true, .. }) {
      return Err(
        sig
          .name
          .span
          .error("a test cannot return an inferred Result")
          .help("Handle the failure in the test or propagate it from a helper."),
      );
    }
    if sig.protocol.is_some_and(|role| role.value == "exit") {
      return Err(
        sig
          .name
          .span
          .error("protocol `exit` must return None, found an inferred Result"),
      );
    }
    // No source annotation can denote Never. Keep it private to the
    // probe until the declaration's successful and failing paths agree.
    sig.result = Ty::Never;
    sig.implicit_python_result = false;
  }
  let mut stack = Vec::new();
  for root in 0..env.functions.len() {
    if env.functions[root].result != Ty::Never {
      continue;
    }
    stack.push(root);
    while let Some(&id) = stack.last() {
      let sig = &env.functions[id];
      let mut generated = Generated::for_results();
      let result = infer_body(env, &mut generated, id, sig);
      if let Some(dep) = generated.result_probe.unwrap().dependency
        && !stack.contains(&dep)
      {
        stack.push(dep);
        continue;
      }
      env.functions[id].result = result?;
      stack.pop();
    }
  }
  Ok(())
}

fn infer_body<'a>(
  env: &Environment<'a>,
  generated: &mut Generated,
  id: usize,
  sig: &Signature<'a>,
) -> Result<Ty> {
  let mut b = Builder::new(env, generated, sig.generics, None);
  b.bind_inputs(id, sig)?;
  b.inferred = Some(Box::default());
  b.block(sig.body, Hint::InferReturn, true)?;
  b.inferred.unwrap().result(sig.name.span)
}

#[derive(Default)]
pub(in crate::check) struct Inferred {
  success: Option<Ty>,
  errors: BTreeSet<Ty>,
}

impl Inferred {
  pub(super) fn failure(&mut self, ty: Ty) {
    self.errors.insert(ty);
  }

  fn success(&mut self, ty: Ty, span: Span) -> Result<()> {
    let Some(previous) = &self.success else {
      self.success = Some(ty);
      return Ok(());
    };
    if previous == &ty || matches!(previous, Ty::Union(ts) if crate::types::fits_union(&ty, ts)) {
      return Ok(());
    }
    self.success = Some(
      if matches!(&ty, Ty::Union(ts) if crate::types::fits_union(previous, ts)) {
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
      },
    );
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
        inferred.failure(value.ty);
        if !other.has_param() {
          inferred.success(other.clone(), expr.span)?;
        }
      }
    }
    Ok(true)
  }
}
