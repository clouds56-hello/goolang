use super::traversal::Input;
use super::*;
use crate::types::format_types;

mod builtins;
mod direct;
mod fallible;
mod hex;
mod integer_bytes;
mod ordering;
mod outcomes;
mod queries;
mod ranges;
mod search;
mod targets;
mod windows;

pub(super) use targets::Targets;

use crate::types::{Substitution, substitute};

struct Arguments<'e> {
  prefix: Option<&'e Expr>,
  positional: &'e [Expr],
  named: &'e [(Ident, Expr)],
  receiver: Option<Value>,
}

impl<'e> Arguments<'e> {
  fn method(
    base: &'e Expr,
    receiver: Value,
    positional: &'e [Expr],
    named: &'e [(Ident, Expr)],
  ) -> Self {
    Self {
      prefix: Some(base),
      positional,
      named,
      receiver: Some(receiver),
    }
  }

  fn new(prefix: Option<&'e Expr>, positional: &'e [Expr], named: &'e [(Ident, Expr)]) -> Self {
    Self {
      prefix,
      positional,
      named,
      receiver: None,
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn type_arguments(
    &self,
    name: &Ident,
    args: &[Type],
    slots: usize,
  ) -> Result<Substitution> {
    if args.len() != slots {
      let noun = if slots == 1 { "argument" } else { "arguments" };
      return Err(name.span.error(format!(
        "`{}` expects {slots} type {noun}, found {}",
        name.value,
        args.len()
      )));
    }
    let mut arguments = Substitution::new();
    let mut size = TypeSize::default();
    for (i, arg) in args.iter().enumerate() {
      let ty = self.ty(arg)?;
      size.include(&ty, arg.span)?;
      arguments.insert(i, ty);
    }
    Ok(arguments)
  }

  pub(super) fn function_value(&mut self, name: &Ident, args: &[Type]) -> Result<Value> {
    let (id, ty) = self.function_type(name, args)?;
    Ok(self.value(ty, Op::Closure(id, vec![])))
  }

  pub(super) fn function_type(&self, name: &Ident, args: &[Type]) -> Result<(usize, Ty)> {
    if self.vars.contains_key(&name.value) || self.env.constant(name).is_some() {
      return Err(
        name
          .span
          .error("a local or constant cannot take type arguments"),
      );
    }
    self.function_targets(name, args)?.as_function(name)
  }

  pub(super) fn qualified_value(
    &mut self,
    path: &TypePath,
    name: &Ident,
    types: &[Type],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    if self.env.builtin_member(path, name).is_some() {
      return Err(
        name
          .span
          .error(format!("use a direct call for `{}`", name.value))
          .help("Wrap the call in a lambda to pass it as a callback."),
      );
    }
    if let Some(targets) = self.associated_targets(path, name, types)? {
      let (id, ty) = targets.as_function(name)?;
      return Ok(self.value(ty, Op::Closure(id, vec![])));
    }
    if !types.is_empty() {
      return Err(
        name
          .span
          .error("put enum type arguments before the variant name"),
      );
    }
    self.variant(path, name, &[], expected, span)
  }

  fn typed_collection(
    &mut self,
    name: &Ident,
    types: &[Type],
    args: &[Expr],
    prefix: Option<&Expr>,
    evaluated: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    if !matches!(name.value.as_str(), "list" | "dict" | "set" | "frozenset") {
      return Err(
        name
          .span
          .error(format!("`{}` does not take type arguments", name.value)),
      );
    }
    if args.len() + usize::from(prefix.is_some()) > 1 {
      return Err(span.error(format!("{} takes zero or one argument", name.value)));
    }
    let bound = self.type_arguments(name, types, self.env.type_arity[&name.value])?;
    let ty = substitute(&self.env.types[&name.value], &bound, span)?
      .ok_or_else(|| span.error("unresolved type arguments in collection"))?;
    ty.validate(false, span)?;
    let input = prefix.or_else(|| args.first());
    let value = self.construct_collection(&name.value, input, evaluated, Some(&ty), span)?;
    self.coerce(value, Some(&ty), span)
  }

  // Keep traversal calls uncollected until the caller decides whether
  // it needs a list value or can consume each row directly.
  pub(super) fn call_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Result<Input> {
    use ExprKind as E;
    let span = expr.span;
    let mut labels = &[][..];
    let (callee, args, mut prefix) = match &expr.value {
      E::Call(callee, args) => (callee.as_ref(), args.as_slice(), None),
      E::NamedCall(call) => {
        labels = &call.named;
        (&call.callee, call.positional.as_slice(), None)
      }
      E::Binary(Binary::Pipe, lhs, rhs) => match &rhs.value {
        E::NamedCall(call) => {
          labels = &call.named;
          (&call.callee, call.positional.as_slice(), Some(lhs.as_ref()))
        }
        E::Call(callee, args) => (callee.as_ref(), args.as_slice(), Some(lhs.as_ref())),
        _ => (rhs.as_ref(), &[][..], Some(lhs.as_ref())),
      },
      _ => unreachable!("expected a call or a pipe"),
    };
    let written = callee;
    let (callee, types) = match &callee.value {
      ExprKind::Specialize(base, types) => (base.as_ref(), types.as_slice()),
      _ => (callee, &[][..]),
    };
    if let E::Variant(path, member) = &callee.value {
      if let Some(builtin) = self.env.builtin_member(path, member) {
        if !path.args.is_empty() || !types.is_empty() {
          return Err(
            member
              .span
              .error(format!("`{}` does not take type arguments", member.value)),
          );
        }
        if let Some((label, _)) = labels.first() {
          return Err(
            label
              .span
              .error("named arguments require a declared function"),
          );
        }
        return match builtin {
          crate::resolve::BuiltinMember::IntFromBytes => self.read_integer(args, prefix, span),
          _ => self.hex_parse(builtin.result(), args, prefix, span),
        }
        .map(Input::Value);
      }
      if let Some(targets) = self.associated_targets(path, member, types)? {
        let inputs = Arguments::new(prefix, args, labels);
        return self
          .direct(member, targets, inputs, expected, span)
          .map(Input::Value);
      }
      if !types.is_empty() {
        return Err(
          member
            .span
            .error("put enum type arguments before the variant name"),
        );
      }
      if prefix.is_none() && labels.is_empty() {
        return self
          .variant(path, member, args, expected, span)
          .map(Input::Value);
      }
    }
    let dot = matches!(callee.value, E::Field(..)) && prefix.is_none();
    let name = match &callee.value {
      ExprKind::Var(name)
        if !self.vars.contains_key(&name.value) && self.env.constant(name).is_none() =>
      {
        Some(name)
      }
      ExprKind::Field(base, name)
        if prefix.is_none()
          && (self.env.overloads(name).is_some() || Self::builtin(&name.value)) =>
      {
        prefix = Some(base);
        Some(name)
      }
      _ => None,
    };
    if let Some(name) = name
      && self.env.overloads(name).is_some()
    {
      let inputs = Arguments::new(prefix, args, labels);
      return self
        .direct(
          name,
          self.function_targets(name, types)?,
          inputs,
          expected,
          span,
        )
        .map(Input::Value);
    }
    // Built-ins with ordinary positional arguments supply their own
    // literal context and may consume an uncollected traversal. They
    // resolve member calls once the receiver has been prepared below.
    let mut evaluated = None;
    if let E::Field(base, member) = &callee.value
      && dot
      && (!Self::builtin(&member.value) || !labels.is_empty() || !types.is_empty())
      && self.env.has_method(member)
      && !matches!(base.value, E::List(_) | E::Comprehension(..))
    {
      let value = self.expr(base, None)?;
      if let Some(targets) = self.method_targets(&value.ty, member, types)? {
        let inputs = Arguments::method(base, value, args, labels);
        return self
          .direct(member, targets, inputs, expected, span)
          .map(Input::Value);
      }
      evaluated = Some(value);
    }
    if let Some((label, _)) = labels.first() {
      if let Some(name) = name
        && !Self::builtin(&name.value)
      {
        return Err(
          name
            .span
            .error(format!("unknown function `{}`", name.value)),
        );
      }
      return Err(
        label
          .span
          .error("named arguments require a declared function")
          .help("Use positional arguments for built-ins, function values and enum constructors."),
      );
    }
    if let Some(name) = name {
      if Self::builtin(&name.value) {
        if !types.is_empty() {
          return self
            .typed_collection(name, types, args, prefix, evaluated, span)
            .map(Input::Value);
        }
        if primitives::ordering(&name.value) {
          return self
            .ordering_call(name, dot, prefix, args, expected, span)
            .map(Input::Value);
        }
        if matches!(name.value.as_str(), "enumerate" | "zip" | "reversed") {
          return self.traversal_call(name, dot, prefix, args, expected, span);
        }
        if Self::query_arity(&name.value).is_some() {
          return self.query_call(name, dot, prefix, args, expected, span);
        }
        let input = prefix.map(|expr| self.expr(expr, None)).transpose()?;
        if dot
          && let (Some(base), Some(receiver)) = (&input, prefix)
          && let Some(result) = self.member_call(base, receiver, name, args, expected, span)?
        {
          return Ok(Input::Value(result));
        }
        return self
          .builtin_call(&name.value, args, input, expected, span)
          .map(Input::Value);
      }
      return Err(
        name
          .span
          .error(format!("unknown function `{}`", name.value)),
      );
    }
    if !types.is_empty() && !(prefix.is_some() && matches!(callee.value, E::Field(..))) {
      return Err(
        callee
          .span
          .error("a local or field cannot take type arguments"),
      );
    }
    // The first formal supplies context even when the callee is a
    // function value. Run its code after the piped expression.
    let (callee_code, f) = if let (Some(value), E::Field(_, name)) = (evaluated, &callee.value) {
      (vec![], self.select_member(value, name, &[])?)
    } else if prefix.is_some() {
      self.region(|b| b.expr(written, None))?
    } else {
      (vec![], self.expr(callee, None)?)
    };
    self
      .invoke(f, callee_code, callee.span, prefix, args, span)
      .map(Input::Value)
  }

  // Each built-in path can keep its receiver in the native form it
  // needs. Once an ordinary value exists, give user declarations priority.
  pub(super) fn member_call(
    &mut self,
    base: &Value,
    receiver: &Expr,
    name: &Ident,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Option<Value>> {
    if let Some(targets) = self.method_targets(&base.ty, name, &[])? {
      let inputs = Arguments::method(receiver, base.clone(), args, &[]);
      return self.direct(name, targets, inputs, expected, span).map(Some);
    }
    if !matches!(base.ty, Ty::Struct(..)) {
      return Ok(None);
    }
    let Some((index, ty @ Ty::Function(..))) = self.lookup_field(&base.ty, name)? else {
      return Ok(None);
    };
    let field = self.value(ty, Op::Field(base.reg, index as u32));
    self
      .invoke(field, vec![], name.span, None, args, span)
      .map(Some)
  }

  pub(super) fn invoke(
    &mut self,
    f: Value,
    callee_code: Code,
    callee_span: Span,
    prefix: Option<&Expr>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let Ty::Function(params, ret) = &f.ty else {
      return Err(callee_span.error(format!("cannot call a value of type {}", f.ty)));
    };
    let argc = args.len() + usize::from(prefix.is_some());
    arity(span, argc, params.len())?;
    let mut regs = Vec::new();
    if let Some(expr) = prefix {
      regs.push(self.expr(expr, Some(&params[0]))?.reg);
    }
    self.code.extend(callee_code);
    for arg in args {
      regs.push(self.expr(arg, Some(&params[regs.len()]))?.reg);
    }
    Ok(self.value((**ret).clone(), Op::Invoke(f.reg, regs)))
  }

  pub(super) fn lambda(
    &mut self,
    params: &[(Pattern, Option<Type>)],
    body: &Expr,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let ret = match hint {
      Hint::Value(Some(Ty::Function(types, result))) => {
        arity(span, params.len(), types.len())?;
        Some(result.as_ref().clone())
      }
      Hint::Callback(types, result) => {
        arity(span, params.len(), types.len())?;
        result.cloned()
      }
      _ => None,
    };
    patterns::lambda_bindings(params)?;
    let mut types = Vec::new();
    for (i, (pattern, annotation)) in params.iter().enumerate() {
      let expected = match hint {
        Hint::Value(Some(Ty::Function(types, _))) => Some(&types[i]),
        Hint::Callback(types, _) => types[i].as_ref(),
        _ => None,
      };
      let ty = if let Some(ty) = annotation {
        self.ty(ty)?
      } else if let Some(ty) = expected {
        ty.clone()
      } else {
        let error = match &pattern.value {
          PatternKind::Bind(name, _) => name
            .span
            .error(format!("cannot infer the type of `{}`", name.value))
            .help("Use a typed lambda such as `(x: i32) => x + 1`."),
          _ => pattern
            .span
            .error("cannot infer the input type of this lambda pattern")
            .help("Annotate the whole input, for example `((x, y): (i32, i32)) => x + y`."),
        };
        return Err(error);
      };
      if let Some(expected) = expected
        && *expected != ty
      {
        return Err(
          pattern
            .span
            .error(format!("expected {expected}, found {ty}")),
        );
      }
      types.push(ty);
    }
    let mut b = Builder::new(self.env, self.generated, self.generics, ret.clone());
    // Reserve every parameter position before unpacking any fields.
    let slots: Vec<_> = types.iter().map(|_| b.new_reg()).collect();
    for (((pattern, _), ty), reg) in params.iter().zip(&types).zip(slots) {
      b.bind_pattern(
        pattern,
        traversal::Row::Item(Value {
          reg,
          ty: ty.clone(),
        }),
      )?;
    }
    for (name, binding) in &self.vars {
      b.vars.entry(name.clone()).or_insert_with(|| Binding {
        value: binding.value.clone(),
        mutable: false,
        outer: true,
      });
    }
    let value = b.expr_at(body, Hint::Value(ret.as_ref()), ret.is_some())?;
    if value.ty != Ty::Never {
      b.emit(Inst::Return(value.reg));
    }
    let result = ret.unwrap_or(value.ty);
    let id = self.env.functions.len() + b.generated.functions.len();
    let ty = Ty::function(types.clone(), result.clone());
    // Hoist captured reads ahead of all branches. A first use in an
    // untaken branch must not leave a later read uninitialized.
    let body = b
      .captures
      .values()
      .enumerate()
      .map(|(i, &reg)| Inst::Set(reg, Op::Field(0, i as u32 + 1)))
      .chain(b.code)
      .collect();
    b.generated.functions.push(Function {
      name: format!("lambda{id}"),
      span,
      public: false,
      params: types,
      result,
      locals: b.next,
      body,
    });
    let captures = b
      .captures
      .into_keys()
      .map(|name| Ok(self.read(&span.at(name))?.reg))
      .collect::<Result<_>>()?;
    Ok(self.value(ty, Op::Closure(id, captures)))
  }
}

fn arity(span: Span, got: usize, expected: usize) -> Result<()> {
  if got == expected {
    Ok(())
  } else {
    let noun = if expected == 1 {
      "argument"
    } else {
      "arguments"
    };
    Err(span.error(format!("expected {expected} {noun}, found {got}")))
  }
}
