//! Give a prelude operation a concrete parameter list before checking it.
//! There is no host function to look up and no receiver to bind.

use super::*;

pub(in crate::check) struct PreludeArguments {
  pub names: Vec<Ident>,
  pub args: Vec<Expr>,
}

impl PreludeArguments {
  pub fn new(span: Span, count: usize) -> Self {
    let names: Vec<_> = (0..count).map(|i| span.at(format!("$arg{i}"))).collect();
    let args = names
      .iter()
      .map(|id| span.at(ExprKind::Var(id.clone())))
      .collect();
    Self { names, args }
  }
}

impl Builder<'_, '_> {
  pub(super) fn prelude_function(
    &mut self,
    name: &Ident,
    inputs: &[&Ty],
    expected: Option<&Ty>,
  ) -> Result<Function> {
    let span = name.span;
    let params = PreludeArguments::new(span, inputs.len());
    let mut body = Builder::new(self.env, self.generated, self.generics, None);
    for (arg, ty) in params.names.iter().zip(inputs) {
      body.param(arg, (*ty).clone());
    }
    let call = Call {
      name,
      prefix: None,
      types: &[],
      args: &params.args,
      labels: &[],
      span,
      member: false,
    };
    let input = body.prelude(&call, Hint::Value(expected))?;
    let value = body.materialize(input);
    if let Some(result) = expected
      && *result != value.ty
    {
      return Err(span.error(format!("expected {result}, found {}", value.ty)));
    }
    body.emit(Inst::Return(value.reg));
    Ok(Function {
      name: format!("$prelude_{}_", name.value),
      span,
      public: false,
      params: inputs.iter().copied().cloned().collect(),
      result: value.ty,
      locals: body.next,
      body: body.code,
    })
  }
}
