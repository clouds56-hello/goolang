//! Store a dispatching function value for a known callback contract.
//! The caller supplies all arguments. A bound receiver is captured at
//! reference creation, while union and Python tests run on invocation.

use super::*;

impl Targets<'_> {
  pub(in crate::check) fn dynamic_reference(&self, b: &Builder<'_, '_>, inputs: &[&Ty]) -> bool {
    b.env.functions[self.choices[0].id].source.is_multi()
      && inputs
        .iter()
        .any(|ty| matches!(ty, Ty::Union(_)) || ty.is_python())
  }

  fn callback_layouts(&self, arity: usize, span: Span) -> Result<Vec<Layout<'_>>> {
    self
      .choices
      .iter()
      .filter(|target| target.params.len() == arity)
      .map(|target| {
        let mut layout = Layout::new(target, vec![], vec![]);
        layout.specialize(&self.initial, span)?;
        Ok(layout)
      })
      .collect()
  }

  // A contextual callback can itself infer the caller's result parameter.
  // Plan using the same layouts without emitting a call or a closure.
  pub(in crate::check::calls) fn preview_multi_callback(
    &self,
    b: &Builder<'_, '_>,
    name: &Ident,
    implicit: usize,
    inputs: &[&Ty],
  ) -> Option<Ty> {
    let span = name.span;
    let layouts = self.callback_layouts(inputs.len() + implicit, span).ok()?;
    let first = layouts.first()?;
    let params: Vec<_> = inputs.iter().copied().cloned().collect();
    let mut actual = params.clone();
    if implicit != 0 {
      actual.insert(0, substitute(&first.params[0], &self.initial, span).ok()??);
    }
    let site = Site {
      name,
      targets: self,
      inputs: &[],
      implicit,
      span,
    };
    let mut generated = Generated::for_results();
    let mut preview = Builder::new(b.env, &mut generated, b.generics, None);
    if !b.generics.is_empty() {
      preview.bind_lambda(&[], &[], &b.vars).ok()?;
    }
    let plan = preview.plan_call(&site, &layouts, &mut actual).ok()?;
    Some(Ty::function(params, plan.result(span).ok()?))
  }
}

impl Builder<'_, '_> {
  pub(in crate::check::calls) fn multi_callback(
    &mut self,
    name: &Ident,
    targets: &Targets<'_>,
    receiver: Option<&Value>,
    inputs: &[&Ty],
    expected: Option<&Ty>,
  ) -> Result<Option<Value>> {
    let implicit = usize::from(receiver.is_some());
    let layouts = targets.callback_layouts(inputs.len() + implicit, name.span)?;
    if layouts.is_empty()
      || matches!(layouts.as_slice(), [layout] if Ty::callback_inputs(&layout.params[implicit..], inputs))
    {
      // The normal path has the diagnostics for missing context or arity,
      // and can reference an exact declaration without an adapter.
      return Ok(None);
    }
    let span = name.span;
    let site = Site {
      name,
      targets,
      inputs: &[],
      implicit,
      span,
    };
    let mut body = Builder::new(self.env, self.generated, self.generics, None);
    body.bind_lambda(&[], &[], &self.vars)?;
    let mut args = Vec::with_capacity(inputs.len() + implicit);
    let params: Vec<_> = inputs.iter().copied().cloned().collect();
    for ty in &params {
      let reg = body.new_reg();
      body.hints.record(reg, ty);
      args.push(Value {
        reg,
        ty: ty.clone(),
      });
    }
    let bound = receiver.map(|x| {
      let reg = body.new_reg();
      body.hints.record(reg, &x.ty);
      args.insert(
        0,
        Value {
          reg,
          ty: x.ty.clone(),
        },
      );
      (reg, x.reg)
    });
    let value = body.dispatch_call(&site, &layouts, args)?;
    if let Some(expected) = expected
      && value.ty != Ty::Never
      && value.ty != *expected
    {
      return Err(span.error(format!(
        "expected callback result {expected}, found {} for `{}`",
        value.ty, name.value
      )));
    }
    body.emit(Inst::Return(value.reg));
    let result = value.ty;
    let ty = Ty::function(params.clone(), result.clone());
    let names = body.finish_captures();
    if let Some((local, _)) = bound {
      body
        .code
        .insert(0, Inst::Set(local, Op::Field(0, names.len() as Reg + 1)));
    }
    let id = self.env.functions.len() + body.generated.functions.len();
    body.generated.functions.push(Function {
      name: format!("$multi_{}_", name.value),
      span,
      public: false,
      target: None,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: body.hints,
      params,
      result,
      locals: body.next,
      body: body.code,
    });
    let mut captures = self.capture_values(names, span)?;
    if let Some((_, outer)) = bound {
      captures.push(outer);
    }
    Ok(Some(self.value(ty, Op::Closure(id, captures))))
  }
}
