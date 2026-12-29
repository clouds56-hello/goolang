//! Python calls, class references and checks at the host boundary.

mod classes;
pub(super) use classes::check_method_abi;
pub(super) use classes::infer_class_fields;
mod interfaces;
mod literals;
pub(super) use literals::{Literal, is_container_literal};

use super::*;
use crate::ir::{PythonArg, callables};
use crate::resolve::pyi::{
  Callable, Input, Selection, argument, checked_value, supplies_collection,
};
use goo_runtime::Kind;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum Site<'a> {
  Name(&'a Ident),
  Method(&'a Ty, &'a Ident),
  Value(Span),
}

impl Site<'_> {
  fn span(self) -> Span {
    match self {
      Self::Name(name) | Self::Method(_, name) => name.span,
      Self::Value(span) => span,
    }
  }
}

impl related::Preview<'_, '_, '_> {
  pub(super) fn python_function_signature(
    &mut self,
    function: &Ty,
    name: &Ident,
    first: Option<&Ty>,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    locals: Option<&related::Scope<'_>>,
  ) -> Option<Arc<Callable>> {
    let env = self.builder.env;
    let key = name.local_key();
    if self.builder.vars.contains_key(key.as_ref())
      || self.builder.spreads.contains_key(&name.value)
      || locals.is_some_and(|scope| scope.contains_key(key.as_ref()))
    {
      return env.python.invoke(env.scopes, function, name.span);
    }
    env.python.function(env.scopes, name, |path| {
      if expanded(positional, named) {
        return None;
      }
      let prefix = usize::from(first.is_some());
      let count = prefix + positional.len();
      env
        .python
        .iteration_result(env.scopes, name.span, path, count, named, |index| {
          if index < prefix {
            return first.cloned();
          }
          let expr = if index < count {
            &positional[index - prefix]
          } else {
            &named[index - count].1
          };
          self.expr(expr, locals).filter(related::usable_hint)
        })
    })
  }
}

fn expanded(positional: &[Expr], named: &[(Ident, Expr)]) -> bool {
  positional
    .iter()
    .chain(named.iter().map(|(_, expr)| expr))
    .any(|expr| matches!(expr.value, ExprKind::Starred(_)))
}

impl related::Preview<'_, '_, '_> {
  pub(super) fn python_method_signature(
    &mut self,
    receiver: &Ty,
    name: &Ident,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    locals: Option<&related::Scope<'_>>,
  ) -> Option<Arc<Callable>> {
    let env = self.builder.env;
    // Mapping.get accepts computed keys. A TypedDict needs the literal
    // name to select a field. Both use the default's Python type.
    env.python.method(env.scopes, receiver, name, || {
      if !named.is_empty() || expanded(positional, named) {
        return None;
      }
      let (key, rest) = positional.split_first()?;
      let name = match &key.value {
        ExprKind::Str(key) => Some(key.as_str()),
        _ if matches!(receiver, Ty::PythonMapping(..) | Ty::PythonDict(..)) => None,
        _ => return None,
      };
      let default = match rest {
        [] => Ty::NoneType,
        [value] => match self.expr(value, locals).filter(related::usable_hint) {
          Some(ty) => ty,
          None if matches!(receiver, Ty::PythonMapping(..) | Ty::PythonDict(..)) => Ty::PyObject,
          None => return None,
        },
        _ => return None,
      };
      Some((name, default))
    })
  }

  pub(super) fn python_item_signature(
    &mut self,
    ty: &Ty,
    index: &Expr,
    span: Span,
    locals: Option<&related::Scope<'_>>,
  ) -> Option<Arc<Callable>> {
    let env = self.builder.env;
    let literal_key = match &index.value {
      ExprKind::Str(key) => Some(key.as_str()),
      _ => None,
    };
    env.python.getitem(env.scopes, ty, literal_key, span, || {
      self.expr(index, locals).is_some_and(|key| key.is_python())
    })
  }

  pub(super) fn python_item_selection<'s>(
    &mut self,
    signature: &'s Callable,
    span: Span,
    index: &Expr,
    locals: Option<&related::Scope<'_>>,
  ) -> Result<Selection<'s>> {
    let mut selection = self.python_selection(
      signature,
      span,
      None,
      std::slice::from_ref(index),
      &[],
      locals,
    )?;
    // A call can snapshot a list. Doing so on a subscript would lose
    // updates made through a nested read such as rows[i][j] = x.
    if !selection.result.live_python_read() {
      selection.result = &Ty::PyObject;
    }
    Ok(selection)
  }

  pub(super) fn python_selection<'s>(
    &mut self,
    signature: &'s Callable,
    span: Span,
    first: Option<&Ty>,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    locals: Option<&related::Scope<'_>>,
  ) -> Result<Selection<'s>> {
    let count = positional.len() + usize::from(first.is_some());
    let mut evidence = Vec::new();
    if signature.overloaded() {
      if expanded(positional, named) {
        return Ok(signature.expanded());
      }
      if let Some(ty) = first {
        evidence.push(Some(ty.clone()));
      }
      for expr in positional.iter().chain(named.iter().map(|(_, expr)| expr)) {
        evidence.push(
          self
            .expr(expr, locals)
            .filter(|ty| !related::incomplete(ty)),
        );
      }
    }
    let env = self.builder.env;
    signature.select(count, named, span, &evidence, |actual, expected| {
      env.python.accepts(env.scopes, span, actual, expected)
    })
  }
}

// Python arithmetic requires a Python reference. The other value needs
// an unambiguous Python representation even on a native host.
pub(super) fn arithmetic(op: Binary, left: &Ty, right: &Ty) -> bool {
  use Binary::*;
  matches!(
    op,
    Add | Sub | Mul | Div | Rem | Pow | Shl | Shr | BitAnd | BitOr | BitXor
  ) && (left.is_python() || right.is_python())
}

impl Builder<'_, '_> {
  pub(super) fn python_presence(&mut self, left: Reg, name: &str) -> Value {
    let none = self.literal(Constant::None);
    let missing = self.identical(left, none);
    let reg = if name == "is_some" {
      self.op(Op::Unary(Unary::Not, missing))
    } else {
      missing
    };
    Value { reg, ty: Ty::Bool }
  }

  fn identical(&mut self, left: Reg, right: Value) -> Reg {
    let right = PythonArg {
      reg: right.reg,
      ty: right.ty,
    };
    self.op(Op::Python(Box::new(PythonOp::Identical(left, right))))
  }

  pub(super) fn python_identity(&mut self, left: Reg, target: &IsTarget) -> Result<Reg> {
    let (right, span) = match target {
      IsTarget::Bool(value) => (self.value(Ty::Bool, Op::Bool(value.value)), value.span),
      IsTarget::Computed(expr) => (self.expr(expr, None)?, expr.span),
      IsTarget::TypeOrName(ty) => {
        let TypeKind::Named(name, args) = &ty.value else {
          return Err(ty.span.error("Python identity expects a name or singleton"));
        };
        if !args.is_empty() {
          return Err(
            ty.span
              .error("Python identity expects a name without type arguments"),
          );
        }
        let value = if name == "None" {
          self.literal(Constant::None)
        } else {
          self.read(&ty.span.at(name.clone()))?
        };
        (value, ty.span)
      }
    };
    if right.ty == Ty::Never {
      return Ok(right.reg);
    }
    if !right.ty.is_python() && !matches!(right.ty, Ty::Bool | Ty::NoneType) {
      return Err(span.error(format!(
        "Python identity requires a PyObject, bool or None, found {}",
        right.ty
      )));
    }
    Ok(self.identical(left, right))
  }

  pub(super) fn python_contains(&mut self, source: Value, key: Value, span: Span) -> Result<Value> {
    if key.ty == Ty::Never {
      return Ok(key);
    }
    let op = PythonOp::Contains(source.reg, self.host_argument(key, span)?);
    Ok(self.value(Ty::Bool, Op::Python(Box::new(op))))
  }

  pub(super) fn python_binary(
    &mut self,
    op: Binary,
    left: Value,
    right: Value,
    span: Span,
  ) -> Result<Value> {
    if left.ty == Ty::Never || right.ty == Ty::Never {
      return Ok(Value::never());
    }
    let left = self.host_argument(left, span)?;
    let right = self.host_argument(right, span)?;
    Ok(self.python_value(PythonOp::Binary(op, left, right)))
  }

  // A function type has no labels. Only a closure constructed by this
  // expression can supply them. Never recover a name from a prior binding.
  fn callback_labels(
    &self,
    expr: &Expr,
    start: usize,
    value: &Value,
  ) -> Result<Vec<Option<String>>> {
    use ExprKind::*;
    if let Lambda(params, _) = &expr.value {
      return Ok(
        params
          .iter()
          .map(|(pattern, _)| {
            crate::resolve::Parameters::label(pattern).map(|name| name.value.clone())
          })
          .collect(),
      );
    }
    if matches!(
      expr.value,
      Var(_) | Variant(..) | Specialize(..) | Field(..)
    ) && let Some(Inst::Set(dest, Op::Closure(id, _))) =
      self.code.get(start..).and_then(|code| code.last())
      && *dest == value.reg
    {
      if let Some(sig) = self.env.functions.get(*id) {
        return Ok(sig.labels(0));
      }
      let index = *id - self.env.functions.len();
      if let Some(&method) = self.generated.method_sources.get(&index) {
        return Ok(self.env.functions[method].labels(1));
      }
    }
    Err(
      expr
        .span
        .error("named_callback needs an inline lambda, function or bound method")
        .help("Wrap a stored function in a typed lambda to name its arguments."),
    )
  }

  // Resolve names against the callback interface, but evaluate their
  // expressions in the surrounding scope, in registration order.
  fn callback_defaults(
    &mut self,
    params: &[Ty],
    adapter: &Function,
    defaults: &[(Ident, Expr)],
  ) -> Result<Option<Vec<PythonArg>>> {
    if defaults.is_empty() {
      return Ok(Some(vec![]));
    }
    let prefix = adapter.python_positional_only();
    let slots: BTreeMap<_, _> = adapter
      .parameter_labels
      .iter()
      .enumerate()
      .skip(prefix)
      .filter_map(|(i, label)| Some((label.as_deref()?, i)))
      .collect();
    let mut arguments = BTreeMap::new();
    for (name, source) in defaults {
      if matches!(source.value, ExprKind::Starred(_)) {
        return Err(
          source
            .span
            .error("name each Python callback default explicitly"),
        );
      }
      let Some(&slot) = slots.get(name.value.as_str()) else {
        return Err(name.span.error(format!(
          "no keyword parameter `{}` on this Python callback",
          name.value
        )));
      };
      if arguments.contains_key(&slot) {
        return Err(
          name
            .span
            .error(format!("duplicate callback default `{}`", name.value)),
        );
      }
      let ty = &params[slot];
      let arg = if *ty == Ty::PyObject {
        self.python_argument(source)?
      } else {
        let value = self.expr(source, Some(ty))?;
        PythonArg {
          reg: value.reg,
          ty: self
            .env
            .transparent
            .host_type(&value.ty, source.span)?
            .into_owned()
            .into_parameter_value(),
        }
      };
      if arg.ty == Ty::Never {
        return Ok(None);
      }
      arguments.insert(slot, arg);
    }
    if let Some((&first, _)) = arguments.first_key_value()
      && first + arguments.len() != params.len()
    {
      return Err(
        defaults[0]
          .0
          .span
          .error("Python callback defaults must cover trailing parameters"),
      );
    }
    Ok(Some(arguments.into_values().collect()))
  }

  pub(super) fn python_callback(
    &mut self,
    expr: &Expr,
    named: bool,
    defaults: &[(Ident, Expr)],
  ) -> Result<Value> {
    let start = self.code.len();
    let value = self.expr(expr, None)?;
    if value.ty == Ty::Never {
      return Ok(value);
    }
    let Ty::Function(params, result) = &value.ty else {
      return Err(expr.span.error(format!(
        "Python callback requires a Goo function, found {}",
        value.ty
      )));
    };
    let parameter_labels = if named {
      self.callback_labels(expr, start, &value)?
    } else {
      vec![]
    };
    let success = result.result_parts().map_or(result.as_ref(), |(ok, _)| ok);
    if !checked_value(self.env.transparent.host_type(success, expr.span)?.as_ref()) {
      return Err(
        expr
          .span
          .error(format!("unsupported Python callback result `{result}`")),
      );
    }
    // The adapter receives Python objects in the positional slots. Slot
    // zero is the original closure, including its bound receiver if any.
    let mut body = Builder::new(self.env, self.generated, &[], None);
    body.next += params.len() as Reg;
    let mut args = Vec::with_capacity(params.len());
    for (i, ty) in params.iter().enumerate() {
      let position = i + 1;
      let host = self.env.transparent.host_type(ty, expr.span)?;
      let ty = host.as_ref();
      if matches!(ty, Ty::PyObject | Ty::PythonDynamic) {
        args.push(position as Reg);
        continue;
      }
      if !checked_value(ty) {
        return Err(expr.span.error(format!(
          "unsupported Python callback parameter {position} of type `{ty}`"
        )));
      }
      args.push(body.op(Op::Python(Box::new(PythonOp::Checked {
        value: position as Reg,
        ty: ty.clone(),
        message: format!(
          "Python callback argument {position} must be {}",
          match ty {
            Ty::I32 => "an exact Python int for Goo i32".to_owned(),
            Ty::NoneType => "None".to_owned(),
            ty if ty.is_python() => ty.to_string(),
            Ty::List(_) | Ty::Tuple(_) | Ty::Dict(..) | Ty::Union(_) => ty.to_string(),
            _ => format!("an exact Python {ty}"),
          }
        ),
      }))));
    }
    let output = body.op(Op::Invoke(0, args));
    body.emit(Inst::Return(output));
    let adapter = Function {
      name: "$python_callback".into(),
      span: expr.span,
      public: false,
      target: None,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels,
      python_defaults: Default::default(),
      python_method: false,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: body.hints,
      params: vec![Ty::PyObject; params.len()],
      result: self
        .env
        .transparent
        .host_type(result, expr.span)?
        .into_owned(),
      locals: body.next,
      body: body.code,
    };
    let Some(defaults) = self.callback_defaults(params, &adapter, defaults)? else {
      return Ok(Value::never());
    };
    let id = self.generated.prelude_adapter(value.ty, adapter);
    Ok(self.python_value(PythonOp::Callback {
      adapter: self.env.functions.len() + id,
      closure: value.reg,
      defaults,
    }))
  }

  // Use the declaring class even on a subclass instance. Looking up
  // type(self) here would recurse when an override calls its parent.
  pub(super) fn python_super(&mut self, span: Span) -> Result<Value> {
    let owner = self.python_owner.clone().unwrap();
    let function = self.python_value(PythonOp::Imported("builtins.super".to_owned()));
    let class = self.python_value(PythonOp::Imported(owner));
    // The receiver always occupies the first parameter register. A
    // block-local binding named self cannot replace that argument.
    let receiver = PythonArg {
      reg: 1,
      ty: Ty::PyObject,
    };
    Ok(self.python_value(PythonOp::Call {
      function: function.reg,
      args: vec![self.host_argument(class, span)?, receiver],
      keywords: Vec::new(),
    }))
  }

  pub(super) fn python_import(&mut self, name: &Ident) -> Option<Value> {
    if let Some(key) = self.env.python.class_key(self.env.scopes, name) {
      return Some(self.python_value(PythonOp::Imported(crate::ir::PythonClass::binding(key))));
    }
    let (path, member) = self.env.scopes.python_name(name)?;
    let value = self.python_value(PythonOp::Imported(path.to_owned()));
    Some(match member {
      Some(name) => name.split("::").fold(value, |base, field| {
        self.python_value(PythonOp::Attribute(base.reg, field.to_owned()))
      }),
      None => value,
    })
  }

  pub(super) fn python_binding(
    &mut self,
    target: &Ident,
    sig: &crate::resolve::Signature<'_>,
  ) -> Result<Value> {
    let Some((success, ty)) = sig.result.result_parts() else {
      return self.call_binding(target, sig, &sig.result);
    };
    if *ty != Ty::PyObject {
      return Err(
        target
          .span
          .error(format!(
            "a Python binding requires PyObject as the Result error, found {ty}"
          ))
          .help("Import python::PyObject and convert the error in a Goo wrapper if needed."),
      );
    }
    // The caller has already evaluated all arguments, including defaults.
    // Protect just the Python lookup, the call and its return checks.
    self.try_python_operation(|b| b.call_binding(target, sig, success))
  }

  pub(super) fn try_python_operation(
    &mut self,
    run: impl FnOnce(&mut Self) -> Result<Value>,
  ) -> Result<Value> {
    let dest = self.new_reg();
    let error = self.new_reg();
    let (body, success) = self.region(|b| {
      let value = run(b)?;
      let tag = b.op(Op::Int(0));
      b.emit(Inst::Set(dest, Op::Pack(vec![tag, value.reg])));
      Ok(value.ty)
    })?;
    let (handler, ()) = self.scoped(|b| {
      let tag = b.op(Op::Int(1));
      b.emit(Inst::Set(dest, Op::Pack(vec![tag, error])));
    });
    self.emit(Inst::Catch {
      filter: Ty::PyObject,
      body,
      error,
      handler,
    });
    Ok(Value {
      reg: dest,
      ty: Ty::result(success, Ty::PyObject),
    })
  }

  fn call_binding(
    &mut self,
    target: &Ident,
    sig: &crate::resolve::Signature<'_>,
    result: &Ty,
  ) -> Result<Value> {
    // Resolve outside the parameter bindings. A pattern still forwards
    // its original positional slot, even when it discards every field.
    let function = self.python_import(target).ok_or_else(|| {
      target
        .span
        .error("a Python binding requires an imported Python name")
        .help("Import the callable in this file or select a member of an imported Python module.")
    })?;
    let mut args = Vec::with_capacity(sig.params.len());
    for (index, ty) in sig.params.iter().enumerate() {
      args.push(self.host_argument(
        Value {
          reg: 1 + index as Reg,
          ty: ty.clone(),
        },
        sig.patterns[index].span,
      )?);
    }
    let value = self.python_value(PythonOp::Call {
      function: function.reg,
      args,
      keywords: vec![],
    });
    if sig.omitted_result() && *result == Ty::NoneType {
      return Ok(self.unit());
    }
    if !checked_value(
      self
        .env
        .transparent
        .host_type(result, target.span)?
        .as_ref(),
    ) {
      return Err(
        target.span.error(format!("unsupported Python binding result `{result}`"))
          .help("Return unit or a supported value. Scalars, bytearray and PyObject can nest in lists, tuples and dictionaries with str keys."),
      );
    }
    self.python_return(value, result, &target.value, target.span)
  }

  fn python_return(&mut self, value: Value, ty: &Ty, name: &str, span: Span) -> Result<Value> {
    let host = self.env.transparent.host_type(ty, span)?;
    Ok(match callables::result_op(value.reg, &host, name) {
      Some(op) => self.value(ty.clone(), op),
      None => Value {
        ty: ty.clone(),
        ..value
      },
    })
  }

  pub(super) fn python_value(&mut self, op: PythonOp) -> Value {
    self.value(Ty::PyObject, Op::Python(Box::new(op)))
  }

  pub(super) fn ascribe(&mut self, expr: &Expr, target: &Ty, span: Span) -> Result<Value> {
    // Only the result of the selected branch is checked. An ordinary
    // value hint there would reject PyObject before we can inspect it.
    let hint = match &expr.value {
      ExprKind::If(..) | ExprKind::Block(..) | ExprKind::Match(..) | ExprKind::Loop(..) => {
        Hint::Ascribe(target)
      }
      _ => Hint::Value(context::literal(&expr.value, Some(target))),
    };
    let value = self.lower_expr(expr, hint, false)?;
    if !value.ty.is_python() || value.ty == *target || *target == Ty::PyObject {
      return self.coerce(value, Some(target), span);
    }
    if let Ty::Function(params, result) = target {
      return self.python_callable(value.reg, params, result, span);
    }
    let host = self.env.transparent.host_type(target, span)?;
    if !checked_value(&host) {
      return Err(span.error(format!("unsupported Python type check for `{target}`")));
    }
    let checked = self.check_python_result(
      value.reg,
      &host,
      format!("expected {target} at Python type ascription"),
    );
    Ok(Value {
      ty: target.clone(),
      ..checked
    })
  }

  // Capture the already selected Python callable. A Goo closure stores
  // its first captured value at slot one in the hidden environment.
  fn python_callable(
    &mut self,
    value: Reg,
    params: &[Ty],
    result: &Ty,
    span: Span,
  ) -> Result<Value> {
    let ty = Ty::function(params.to_vec(), result.clone());
    let host = self.env.transparent.host_type(&ty, span)?;
    let Ty::Function(params, result) = host.as_ref() else {
      unreachable!()
    };
    callables::validate(params, result, span)?;
    let callable = self.python_value(PythonOp::RequireCallable(value));
    let adapter = callables::adapter(params, result, span);
    let index = self.generated.prelude_adapter(ty.clone(), adapter);
    let closure = Op::Closure(self.env.functions.len() + index, vec![callable.reg]);
    Ok(self.value(ty, closure))
  }

  pub(super) fn check_python_result(&mut self, value: Reg, ty: &Ty, message: String) -> Value {
    let check = PythonOp::Checked {
      value,
      ty: ty.clone(),
      message,
    };
    self.value(ty.clone(), Op::Python(Box::new(check)))
  }

  pub(super) fn python_convert(&mut self, kind: Kind, reg: Reg) -> Value {
    self.value(
      kind.into(),
      Op::Python(Box::new(PythonOp::Convert(kind, reg))),
    )
  }

  pub(super) fn python_argument(&mut self, expr: &Expr) -> Result<PythonArg> {
    self.python_actual(expr, None, |error| error)
  }

  // Bind a Dict handle before widening it to a Mapping or Iterable.
  pub(super) fn shares_dictionary_as(&self, actual: &Ty, target: &Ty, span: Span) -> bool {
    target.is_python_dict() && self.shared_dictionary_matches(actual, target, span)
  }

  // Dispatch can see the same object through any of those handles.
  // Compare their contracts without adding implicit assignments.
  pub(super) fn shared_dictionary_matches(&self, actual: &Ty, target: &Ty, span: Span) -> bool {
    match target {
      Ty::PythonClass(_) => target.is_python_dict() && actual.shared_dictionary(),
      Ty::PythonDict(..) | Ty::PythonMapping(..) | Ty::PythonIterable(_) => {
        actual.shared_dictionary()
          && supplies_collection(actual, target, &|a, b| {
            self.env.python.accepts(self.env.scopes, span, a, b)
          })
      }
      _ => false,
    }
  }

  pub(super) fn dynamic_python_value(&mut self, value: Value, span: Span) -> Result<Value> {
    if value.ty.is_python() {
      return Ok(Value {
        ty: Ty::PythonDynamic,
        ..value
      });
    }
    let arg = self.host_argument(value, span)?;
    Ok(self.value(
      Ty::PythonDynamic,
      Op::Python(Box::new(PythonOp::BoxValue {
        snapshot_dictionaries: !arg.ty.boxes_shared_dictionary(),
        value: arg,
      })),
    ))
  }

  fn python_actual(
    &mut self,
    expr: &Expr,
    input: Option<&Input>,
    explain: impl FnOnce(Diagnostic) -> Diagnostic,
  ) -> Result<PythonArg> {
    if let Some(Input::Python(ty)) = input
      && let Some(mode) = Literal::annotated(expr, ty)
    {
      let value = self
        .expr_at(expr, Hint::PythonLiteral(mode), false)
        .map_err(|mut error| {
          error
            .message
            .push_str(&format!(" (expected {ty} for the Python argument)"));
          explain(error)
        })?;
      return self.host_argument(value, expr.span);
    }
    let value = match input {
      Some(Input::Goo(ty)) => self.expr(expr, Some(ty))?,
      Some(Input::Python(ty)) => {
        // An empty literal has no item evidence of its own. A populated
        // collection keeps its type until we check its Python representation.
        let hint = if !ty.has_collection_input() {
          Some(ty)
        } else if matches!(&expr.value, ExprKind::List(items) if items.is_empty())
          && let Some(item) = context::unique(Some(ty), |t| match t {
            Ty::List(item)
            | Ty::PythonList(item)
            | Ty::PythonIterable(item)
            | Ty::PythonSequence(item) => Some(item),
            _ => None,
          })
        {
          Some(&Ty::List(item.clone()))
        } else if self.empty_dictionary(expr)
          && let Some((key, value)) = context::unique(Some(ty), |t| match t {
            Ty::Dict(k, v) | Ty::PythonMapping(k, v) | Ty::PythonDict(k, v) => Some((k, v)),
            _ => None,
          })
        {
          Some(&Ty::Dict(key.clone(), value.clone()))
        } else {
          None
        };
        let value = self.lower_expr(expr, Hint::Value(hint), false)?;
        self
          .python_input(value, input, expr.span)
          .map_err(explain)?
      }
      _ if is_container_literal(expr) => self.python_argument_literal(expr)?,
      _ => self.expr(expr, None)?,
    };
    self.host_argument(value, expr.span)
  }

  fn host_argument(&self, value: Value, span: Span) -> Result<PythonArg> {
    let ty = match self.env.transparent.host_type(&value.ty, span)? {
      std::borrow::Cow::Borrowed(_) => value.ty,
      std::borrow::Cow::Owned(host) => host,
    };
    argument(&ty, span)?;
    Ok(PythonArg { reg: value.reg, ty })
  }

  fn python_bound(&mut self, expr: Option<&Expr>) -> Result<PythonArg> {
    match expr {
      Some(expr) => self.python_argument(expr),
      None => Ok(PythonArg {
        reg: self.op(Op::Unit),
        ty: Ty::NoneType,
      }),
    }
  }

  pub(super) fn python_slice(&mut self, bounds: &SliceBounds) -> Result<PythonArg> {
    if let std::ops::Bound::Included(end) = &bounds.end {
      return Err(
        end
          .span
          .error("Python slices require an exclusive stop")
          .help(
            "Use `..` in a Python subscript. The receiver interprets negative and missing bounds.",
          ),
      );
    }
    let start = self.python_bound(bounds.start.as_deref())?;
    if start.ty == Ty::Never {
      return Ok(start);
    }
    let stop = self.python_bound(bounds.end_expr())?;
    if stop.ty == Ty::Never {
      return Ok(stop);
    }
    let slice = self.python_value(PythonOp::Slice(start, stop));
    Ok(PythonArg {
      reg: slice.reg,
      ty: slice.ty,
    })
  }

  pub(super) fn python_axes_read(
    &mut self,
    base: &Expr,
    axes: &[Axis],
    span: Span,
  ) -> Result<Value> {
    let receiver = self.expr(base, None)?;
    if receiver.ty == Ty::Never {
      return Ok(receiver);
    }
    if let Some(get) = self.env.operator(&receiver.ty, "getitem", span)? {
      return get.call(self, &receiver, &operators::tuple_key(axes, span)?);
    }
    if !receiver.ty.is_python() {
      return Err(
        base
          .span
          .error("a comma-separated subscript requires a Python object")
          .help("For a tuple key use parentheses, for example `items[(i, j)]`."),
      );
    }
    let key = self.python_axes(axes, span)?;
    Ok(self.python_index(receiver.reg, key))
  }

  // A comma supplies a single tuple key. Retain ordinary tuple
  // conversions for every component, including opaque Python handles.
  pub(super) fn python_axes(&mut self, axes: &[Axis], span: Span) -> Result<PythonArg> {
    let mut fields = Vec::with_capacity(axes.len());
    let mut types = Vec::with_capacity(axes.len());
    let mut size = TypeSize::default();
    for axis in axes {
      let arg = match axis {
        Axis::Key(expr) => self.python_argument(expr)?,
        Axis::Slice(bounds) => self.python_slice(bounds)?,
      };
      if arg.ty == Ty::Never {
        return Ok(arg);
      }
      size.include(&arg.ty, span)?;
      fields.push(arg.reg);
      types.push(arg.ty);
    }
    Ok(PythonArg {
      reg: self.op(Op::Pack(fields)),
      ty: Ty::Tuple(types),
    })
  }

  pub(super) fn python_getitem(&mut self, base: &Value, index: &Expr, span: Span) -> Result<Value> {
    let mut preview = related::Preview::for_call(self);
    let locals = related::Scope::new();
    let Some(sig) = preview.python_item_signature(&base.ty, index, span, Some(&locals)) else {
      let key = self.python_argument(index)?;
      return Ok(self.python_index(base.reg, key));
    };
    let explain = |error| sig.explain(error);
    let selected = preview
      .python_item_selection(&sig, span, index, Some(&locals))
      .map_err(explain)?;
    let key = self.python_actual(index, selected.inputs.first().copied(), explain)?;
    let value = self.python_index(base.reg, key);
    self.signature_result(value, Some(selected), span)
  }

  pub(super) fn python_index(&mut self, base: Reg, key: PythonArg) -> Value {
    if key.ty == Ty::Never {
      return Value::never();
    }
    self.python_value(PythonOp::Index(base, key))
  }

  pub(super) fn python_attribute(&mut self, base: &Value, name: &Ident, ty: Ty) -> Value {
    let value = self.python_value(PythonOp::Attribute(base.reg, name.value.clone()));
    if ty == Ty::PyObject {
      return value;
    }
    let message = format!("{}.{} must be {ty}", base.ty, name.value);
    self.check_python_result(value.reg, &ty, message)
  }

  pub(super) fn python_method(&mut self, base: &Value, call: &calls::Call<'_>) -> Result<Value> {
    let field = self
      .env
      .python
      .attribute(self.env.scopes, &base.ty, call.name);
    let site = match &field {
      None => Site::Method(&base.ty, call.name),
      Some(ty) if ty.is_python() => Site::Value(call.name.span),
      Some(ty) => {
        return Err(call.name.span.error(format!(
          "cannot call Python attribute `{}` of type `{ty}`",
          call.name.value
        )));
      }
    };
    let function = self.python_attribute(base, call.name, field.unwrap_or(Ty::PyObject));
    self.python_call(function, None, call.args, call.labels, call.types, site)
  }

  pub(super) fn python_call(
    &mut self,
    function: Value,
    first: Option<Value>,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    types: &[Type],
    site: Site<'_>,
  ) -> Result<Value> {
    let span = site.span();
    if !types.is_empty() {
      return Err(span.error("a Python call cannot take Goo type arguments"));
    }
    let explicit = named
      .iter()
      .filter(|(_, expr)| !matches!(expr.value, ExprKind::Starred(_)))
      .map(|(name, _)| name);
    crate::resolve::unique(explicit, "named argument")?;
    if let Site::Method(receiver, name) = site
      && let Some(probe) = &mut self.generated.result_probe
      && let Some(id) = self.env.python.method_id(receiver, name)
    {
      probe.call(id, &self.env.functions[id], span)?;
    }
    let signature = match site {
      Site::Name(name) => related::Preview::for_call(self).python_function_signature(
        &function.ty,
        name,
        first.as_ref().map(|value| &value.ty),
        positional,
        named,
        Some(&related::Scope::new()),
      ),
      Site::Value(span) => self.env.python.invoke(self.env.scopes, &function.ty, span),
      Site::Method(receiver, name) => related::Preview::for_call(self).python_method_signature(
        receiver,
        name,
        positional,
        named,
        Some(&related::Scope::new()),
      ),
    };
    let signature = signature.as_deref();
    if expanded(positional, named) {
      let value = self.expanded_call(function.reg, first, positional, named, span)?;
      return self.signature_result(value, signature.map(Callable::expanded), span);
    }
    let count = positional.len() + usize::from(first.is_some());
    let explain = |error| match signature {
      Some(sig) => sig.explain(error),
      None => error,
    };
    let selection = signature
      .map(|sig| {
        related::Preview::for_call(self).python_selection(
          sig,
          span,
          first.as_ref().map(|v| &v.ty),
          positional,
          named,
          Some(&related::Scope::new()),
        )
      })
      .transpose()
      .map_err(explain)?;
    let mut params = selection.iter().flat_map(|s| s.inputs.iter().copied());
    let mut args = Vec::with_capacity(count + named.len());
    if let Some(value) = first {
      let value = self
        .python_input(value, params.next(), span)
        .map_err(explain)?;
      if value.ty == Ty::Never {
        return Ok(value);
      }
      args.push(self.host_argument(value, span)?);
    }
    for expr in positional.iter().chain(named.iter().map(|(_, expr)| expr)) {
      let arg = self.python_actual(expr, params.next(), explain)?;
      if arg.ty == Ty::Never {
        return Ok(Value::never());
      }
      args.push(arg);
    }
    let keywords = named.iter().map(|(name, _)| name.value.clone()).collect();
    let value = self.python_value(PythonOp::Call {
      function: function.reg,
      args,
      keywords,
    });
    self.signature_result(value, selection, span)
  }

  // Unions and iterable parameters can accept several representations.
  // Only inspect the active payload, and pass the original value on
  // so a dynamic mutable argument retains identity.
  fn python_input_members(
    &mut self,
    value: Value,
    target: &Ty,
    members: &[Ty],
    span: Span,
  ) -> Result<Value> {
    if value.ty == Ty::PyObject {
      if members.iter().any(Ty::is_python) {
        self.check_python_result(value.reg, target, format!("expected {target}"));
      }
      return Ok(value);
    }
    let actual = match &value.ty {
      Ty::Union(items) => items.as_slice(),
      ty => std::slice::from_ref(ty),
    };
    let mut checked = Vec::new();
    for (index, ty) in actual.iter().enumerate() {
      // Python sees the payload's type. No retagging is necessary.
      if members.binary_search(ty).is_ok() || (*ty == Ty::I32 && members.contains(&Ty::Int)) {
        continue;
      }
      let accepts = |a: &str, b: &str| self.env.python.accepts(self.env.scopes, span, a, b);
      if members
        .iter()
        .any(|member| ty.widens_python_to(member) || supplies_collection(ty, member, &accepts))
      {
        continue;
      }
      // An ABC check can classify an unknown Python object. It cannot
      // establish that two conflicting item annotations agree.
      if ty.python_class().is_none()
        || !members.iter().any(|member| {
          let unknown = match member {
            Ty::PythonIterable(_)
            | Ty::PythonSequence(_)
            | Ty::PythonList(_)
            | Ty::PythonSet(_) => ty.python_item().is_none(),
            Ty::PythonDict(..) if matches!(ty, Ty::PythonList(_) | Ty::PythonSet(_)) => false,
            Ty::PythonMapping(..) | Ty::PythonDict(..) => {
              !matches!(ty, Ty::PythonMapping(..) | Ty::PythonDict(..))
            }
            _ => false,
          };
          unknown || ty.python_subclass_of(member, accepts)
        })
      {
        return self.coerce(value, Some(target), span);
      }
      if actual.len() == 1 {
        self.check_python_result(value.reg, target, format!("expected {target}"));
        return Ok(value);
      }
      checked.push(index);
    }
    // Share one instance check across all subclass and alias arms.
    if let Some((&first, rest)) = checked.split_first() {
      let tag = self.op(Op::Field(value.reg, 0));
      let arm = self.op(Op::Int(first as i32));
      let mut active = self.op(Op::Binary(Binary::Eq, tag, arm));
      for &index in rest {
        let arm = self.op(Op::Int(index as i32));
        let matches = self.op(Op::Binary(Binary::Eq, tag, arm));
        active = self.op(Op::Binary(Binary::BitOr, active, matches));
      }
      let (body, ()) = self.scoped(|b| {
        let payload = b.op(Op::Field(value.reg, 1));
        b.check_python_result(payload, target, format!("expected {target}"));
      });
      self.emit(Inst::If(active, body, Vec::new()));
    }
    Ok(value)
  }

  fn python_input(&mut self, value: Value, input: Option<&Input>, span: Span) -> Result<Value> {
    if let Some(Input::Python(target @ Ty::Union(members))) = input {
      return self.python_input_members(value, target, members, span);
    }
    if let Some(Input::Python(target)) = input
      && target.has_collection_input()
    {
      return self.python_input_members(value, target, std::slice::from_ref(target), span);
    }
    if let Some(Input::Python(ty)) = input
      && value.ty.python_subclass_of(ty, |a, b| {
        self.env.python.accepts(self.env.scopes, span, a, b)
      })
    {
      return Ok(self.check_python_result(value.reg, ty, format!("expected {ty}")));
    }
    match input {
      // Both integer widths reach CPython as int. A dynamic argument
      // must retain its identity, including when Python mutates it.
      Some(Input::Python(Ty::Int)) if value.ty == Ty::I32 => Ok(value),
      Some(Input::Python(ty)) if value.ty == Ty::PyObject && !ty.is_python() => Ok(value),
      Some(Input::Python(ty) | Input::Goo(ty)) => self.coerce(value, Some(ty), span),
      _ => Ok(value),
    }
  }

  fn signature_result(
    &mut self,
    value: Value,
    signature: Option<Selection<'_>>,
    span: Span,
  ) -> Result<Value> {
    match signature {
      None => Ok(value),
      Some(_) if value.ty == Ty::Never => Ok(value),
      Some(sig) if sig.discard => Ok(self.unit()),
      Some(sig) => self.python_return(value, sig.result, sig.name, span),
    }
  }

  fn keyword_mapping(&mut self, source: &Expr, span: Span) -> Result<PythonArg> {
    let hint = if matches!(source.value, ExprKind::Dict(_)) || calls::empty_braces(source) {
      Hint::PythonLiteral(Literal::Keywords)
    } else {
      Hint::Value(None)
    };
    let value = self.expr_at(source, hint, false)?;
    if value.ty != Ty::Never
      && !value.ty.is_python()
      && !matches!(&value.ty, Ty::Dict(k, _) if **k == Ty::Str)
    {
      return Err(span.error("`**` requires a Python object or a dictionary with string keys"));
    }
    self.host_argument(value, source.span)
  }

  fn expanded_call(
    &mut self,
    function: Reg,
    first: Option<Value>,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Value> {
    // A single mapping has no intervening operands that could observe
    // expansion. Both hosts can prepare the keywords at the call site.
    if first.is_none()
      && positional.is_empty()
      && let [(_, expr)] = named
      && let ExprKind::Starred(source) = &expr.value
    {
      let mapping = self.keyword_mapping(source, expr.span)?;
      if mapping.ty == Ty::Never {
        return Ok(Value::never());
      }
      return Ok(self.python_value(PythonOp::CallKeywords { function, mapping }));
    }
    let list = self.python_value(PythonOp::Positional).reg;
    if let Some(first) = first {
      if first.ty == Ty::Never {
        return Ok(Value::never());
      }
      let value = self.host_argument(first, span)?;
      self.op(Op::Python(Box::new(PythonOp::PushArgument {
        list,
        value,
        expand: false,
      })));
    }
    for expr in positional {
      let (source, expand) = match &expr.value {
        ExprKind::Starred(source) => (source.as_ref(), true),
        _ => (expr, false),
      };
      let value = self.python_argument(source)?;
      if value.ty == Ty::Never {
        return Ok(Value::never());
      }
      if expand
        && !value.ty.is_python()
        && !matches!(
          value.ty,
          Ty::Bytes
            | Ty::Str
            | Ty::ByteArray
            | Ty::MemoryView
            | Ty::Range
            | Ty::List(_)
            | Ty::Tuple(_)
            | Ty::Set(..)
            | Ty::Dict(..)
        )
      {
        return Err(
          expr
            .span
            .error(format!("`*` requires an iterable, found {}", value.ty)),
        );
      }
      self.op(Op::Python(Box::new(PythonOp::PushArgument {
        list,
        value,
        expand,
      })));
    }
    let dict = self.python_value(PythonOp::Keywords).reg;
    for (name, expr) in named {
      let (value, label) = match &expr.value {
        ExprKind::Starred(source) => (self.keyword_mapping(source, expr.span)?, None),
        _ => (self.python_argument(expr)?, Some(name.value.clone())),
      };
      if value.ty == Ty::Never {
        return Ok(Value::never());
      }
      self.op(Op::Python(Box::new(PythonOp::MergeKeywords {
        function,
        dict,
        label,
        value,
      })));
    }
    Ok(self.python_value(PythonOp::CallExpanded {
      function,
      list,
      dict,
    }))
  }
}
