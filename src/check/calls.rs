use super::traversal::Input;
use super::*;
use crate::types::format_types;

mod buffers;
mod builtins;
mod direct;
mod extend;
mod fallible;
mod get;
mod hex;
mod integer_bytes;
mod ordering;
mod outcomes;
mod prelude;
mod projections;
mod queries;
mod ranges;
mod references;
mod search;
mod set_relations;
mod targets;
mod uniform;
mod updates;
mod values;
mod windows;

pub(super) use uniform::Call;
use uniform::{Lookup, Member, check_value_args};

pub(super) use prelude::PreludeArguments;
pub(super) use references::Reference;
pub(super) use set_relations::SetRelation;
pub(super) use targets::Targets;

use crate::types::{Substitution, substitute};

// When an empty collection needs a type from a computed operand,
// check that operand once and put its code in the original position.
struct Argument<'e> {
  expr: &'e Expr,
  saved: Option<(Code, Value)>,
}

impl<'e> Argument<'e> {
  fn new(expr: &'e Expr) -> Self {
    Self { expr, saved: None }
  }

  fn infer(&mut self, b: &mut Builder<'_, '_>, slot: &mut Ty) -> Result<()> {
    self.infer_with(b, slot, None)
  }

  fn infer_with(
    &mut self,
    b: &mut Builder<'_, '_>,
    slot: &mut Ty,
    context: Option<Hint<'_>>,
  ) -> Result<()> {
    if !related::usable_hint(slot) {
      let hint = context.unwrap_or_else(|| Hint::data(slot));
      let saved = b.region(|b| b.expr_at(self.expr, hint, false))?;
      *slot = saved.1.ty.clone();
      self.saved = Some(saved);
    }
    Ok(())
  }

  fn emit(self, b: &mut Builder<'_, '_>) -> Option<Value> {
    let (code, value) = self.saved?;
    b.code.extend(code);
    Some(value)
  }

  fn read(self, b: &mut Builder<'_, '_>, hint: Option<&Ty>) -> Result<Value> {
    let expr = self.expr;
    match self.emit(b) {
      Some(value) => b.coerce(value, hint, expr.span),
      None => b.expr(expr, hint),
    }
  }
}

// A dot supplies a leading expression. Resolving a possible receiver
// may already have produced its value, or its type during a preview.
pub(super) struct Arguments<'e, T = Value> {
  pub prefix: Option<&'e Expr>,
  pub positional: &'e [Expr],
  pub named: &'e [(Ident, Expr)],
  pub first: Option<T>,
}

impl<'e, T> Arguments<'e, T> {
  pub(super) fn new(
    prefix: Option<&'e Expr>,
    positional: &'e [Expr],
    named: &'e [(Ident, Expr)],
    first: Option<T>,
  ) -> Self {
    Self {
      prefix,
      positional,
      named,
      first,
    }
  }

  pub(super) fn positional_inputs(&self) -> Vec<&'e Expr> {
    self.prefix.into_iter().chain(self.positional).collect()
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

  pub(super) fn function_value(
    &mut self,
    name: &Ident,
    args: &[Type],
    hint: Hint<'_>,
  ) -> Result<Value> {
    if self.vars.contains_key(&name.value) || self.env.constant(name).is_some() {
      return Err(
        name
          .span
          .error("a local or constant cannot take type arguments"),
      );
    }
    if !args.is_empty() && Self::builtin(&name.value) && self.env.overloads(name).is_none() {
      return Err(
        name
          .span
          .error(format!(
            "prelude function `{}` cannot take type arguments as a value",
            name.value
          ))
          .help("Give the bare name a function type or wrap the call in a lambda."),
      );
    }
    let (id, ty) = self
      .function_targets(name, args)?
      .reference(name, Reference::Function, hint)?;
    Ok(self.value(ty, Op::Closure(id, vec![])))
  }

  pub(super) fn qualified_value(
    &mut self,
    path: &TypePath,
    name: &Ident,
    types: &[Type],
    hint: Hint<'_>,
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
      let (id, ty) = targets.reference(name, Reference::Function, hint)?;
      return Ok(self.value(ty, Op::Closure(id, vec![])));
    }
    if !types.is_empty() {
      return Err(
        name
          .span
          .error("put enum type arguments before the variant name"),
      );
    }
    self.variant(path, name, &[], hint.known(), span)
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
  pub(super) fn call_expr(&mut self, expr: &Expr, hint: Hint<'_>) -> Result<Input> {
    use ExprKind as E;
    let expected = hint.known();
    let span = expr.span;
    let CallSite {
      callee,
      types,
      positional: args,
      named: labels,
    } = expr.value.call_site().expect("expected a call");
    if let E::Variant(path, member) = &callee.value {
      if let Some(builtin) = self.env.builtin_member(path, member) {
        use crate::resolve::BuiltinMember::*;
        if !types.is_empty() || (!path.args.is_empty() && !matches!(builtin, DictFromKeys(_))) {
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
          DictFromKeys(template) => self.dict_from_keys(path, template, args, hint, span),
          IntFromBytes => self.read_integer(args, span),
          TextMap | ByteMap => self.make_translation(builtin, args, span),
          FloatFromHex | BytesFromHex | ArrayFromHex => {
            self.hex_parse(builtin.result_template(), args, span)
          }
        }
        .map(Input::Value);
      }
      if let Some(targets) = self.associated_targets(path, member, types)? {
        let inputs = Arguments::new(None, args, labels, None);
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
      if labels.is_empty() {
        return self
          .variant(path, member, args, expected, span)
          .map(Input::Value);
      }
    }
    let (name, prefix) = match &callee.value {
      E::Var(name) => (name, None),
      E::Field(base, name) => (name, Some(base.as_ref())),
      _ => {
        check_value_args(callee.span, types, labels)?;
        let f = self.expr(callee, None)?;
        return self
          .invoke(f, callee.span, None, args, span)
          .map(Input::Value);
      }
    };
    let mut call = Call {
      name,
      prefix,
      types,
      args,
      labels,
      span,
      member: false,
    };
    let lookup = self.lookup_call(name);
    if let Some((first, rest)) = call.split() {
      match self.member_lookup(first, &call, lookup)? {
        Member::Absent => {}
        Member::Check => call.member = true,
        Member::Infer(targets) => {
          let inputs = Arguments::new(Some(first), rest, labels, None);
          return self
            .direct(name, targets, inputs, expected, span)
            .map(Input::Value);
        }
      }
    }
    if lookup == Lookup::Prelude && types.is_empty() && labels.is_empty() {
      return self.prelude(&call, hint);
    }
    self.uniform(&call, lookup, expected).map(Input::Value)
  }

  fn invoke(
    &mut self,
    f: Value,
    callee_span: Span,
    first: Option<Value>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let Ty::Function(params, ret) = &f.ty else {
      return Err(callee_span.error(format!("cannot call a value of type {}", f.ty)));
    };
    arity(
      span,
      args.len() + usize::from(first.is_some()),
      params.len(),
    )?;
    let mut regs = Vec::with_capacity(params.len());
    if let Some(input) = first {
      regs.push(self.coerce(input, Some(&params[0]), callee_span)?.reg);
    }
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
      name: "$lambda".into(),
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
