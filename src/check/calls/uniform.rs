//! Both spellings use the same lexical lookup and the same receiver.
//! Keep the dot separate for callable fields and for evaluation order.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lookup {
  Local,
  Declared,
  Prelude,
  Missing,
}

pub(super) enum Member<'p> {
  Absent,
  Check,
  Infer(Targets<'p>),
}

#[derive(Clone, Copy)]
pub(in crate::check) struct Call<'e> {
  pub name: &'e Ident,
  pub prefix: Option<&'e Expr>,
  pub types: &'e [Type],
  pub args: &'e [Expr],
  pub labels: &'e [(Ident, Expr)],
  pub span: Span,
  // The receiver sees the spelling used at the call site, even when
  // the prelude operation has been imported under a different name.
  pub member: Option<&'e Ident>,
}

impl<'e> Call<'e> {
  // A hint from a built-in could choose an operand type before a
  // method or a callable field gets a chance to see the receiver.
  pub(in crate::check) fn prelude_hint<'a>(&self, hint: Option<&'a Ty>) -> Option<&'a Ty> {
    if self.member.is_some() { None } else { hint }
  }

  pub(super) fn split(&self) -> Option<(&'e Expr, &'e [Expr])> {
    self
      .prefix
      .map(|base| (base, self.args))
      .or_else(|| self.args.split_first())
  }
}

pub(super) fn check_value_args(span: Span, types: &[Type], labels: &[(Ident, Expr)]) -> Result<()> {
  if let Some((label, _)) = labels.first() {
    return Err(named_value_error(label));
  }
  if !types.is_empty() {
    return Err(span.error("a local or field cannot take type arguments"));
  }
  Ok(())
}

fn named_value_error(label: &Ident) -> Diagnostic {
  if label.value == "**" {
    return label
      .span
      .error("dynamic argument expansion requires a Python call");
  }
  label
    .span
    .error("named arguments require a declared function")
    .help("Use positional arguments for built-ins, function values and enum constructors.")
}

impl<'p> Builder<'p, '_> {
  pub(in crate::check) fn prelude_name<'a>(&self, name: &'a Ident) -> std::borrow::Cow<'a, Ident> {
    let op = self.env.scopes.operation(&name.value, name.span);
    if op == name.value {
      std::borrow::Cow::Borrowed(name)
    } else {
      std::borrow::Cow::Owned(name.span.at(op.to_owned()))
    }
  }

  pub(super) fn lookup_call(&self, name: &Ident) -> Lookup {
    if self.vars.contains_key(name.local_key().as_ref())
      || self.env.constant(name).is_some()
      || self.env.scopes.python_name(name).is_some()
      || self.env.python.class_key(self.env.scopes, name).is_some()
    {
      Lookup::Local
    } else if self.env.overloads(name).is_some() {
      Lookup::Declared
    } else if Self::builtin(self.env.scopes.operation(&name.value, name.span)) {
      Lookup::Prelude
    } else {
      Lookup::Missing
    }
  }

  // An unrelated method must not take away a formal's literal context.
  // Reserve ambiguous expressions for ordinary checking. In particular,
  // overload selection can be more precise than a result preview.
  pub(super) fn member_lookup(
    &self,
    base: &Expr,
    call: &Call<'_>,
    lookup: Lookup,
  ) -> Result<Member<'p>> {
    use ExprKind as E;
    let name = call.name;
    let field = lookup == Lookup::Prelude
      && call.prefix.is_some()
      && call.types.is_empty()
      && call.labels.is_empty()
      && self.env.has_callable_field(name);
    let python = call.prefix.is_some() && self.env.scopes.python_imports.is_some();
    if !field && !python && !self.env.has_method(name) {
      return Ok(Member::Absent);
    }
    if matches!(
      base.value,
      E::Starred(..)
        | E::List(..)
        | E::Dict(..)
        | E::Set(..)
        | E::Comprehension(..)
        | E::Tuple(..)
        | E::Lambda(..)
        | E::Literal(..)
        | E::Str(..)
        | E::Int(..)
        | E::Bool(..)
        | E::Interpolate(..)
        | E::Range(_)
        | E::Is(..)
    ) {
      return Ok(Member::Absent);
    }
    // An operator or slice can produce a live Python receiver. Its
    // member still takes precedence over a lexical function.
    if !python
      && (matches!(base.value, E::Unary(..) | E::Slice(..))
        || matches!(base.value, E::Binary(op, ..) if self.env.declared_operator(op).is_none()))
    {
      return Ok(Member::Absent);
    }
    let Some(ty) = related::Preview::for_call(self).receiver(base) else {
      return Ok(Member::Check);
    };
    if python && ty.is_python() {
      return Ok(Member::Check);
    }
    if self.required_method(&ty, name)?.is_some() {
      return Ok(Member::Check);
    }
    if let Ty::Struct(key, _) | Ty::Enum(key, _) = &ty {
      // With an empty field or payload the known owner still selects
      // its methods. Let the signature check the receiver together
      // with the remaining arguments before lowering any of them.
      if related::missing(&ty) {
        if let Some(targets) = self.method_targets(&ty, name, call.types)? {
          return Ok(Member::Infer(targets));
        }
      } else if !matches!(
        self
          .env
          .associated(key, name, crate::resolve::MemberAccess::Method),
        Ok(None)
      ) {
        return Ok(Member::Check);
      }
    }
    if lookup == Lookup::Missing || (field && matches!(ty, Ty::Struct(..))) {
      Ok(Member::Check)
    } else {
      Ok(Member::Absent)
    }
  }

  pub(super) fn uniform(
    &mut self,
    call: &Call<'_>,
    lookup: Lookup,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      name,
      prefix,
      types,
      args,
      labels,
      span,
      ..
    } = *call;
    let mut evaluated = None;
    // A direct call reads a mutable local before its arguments. Reading
    // an outer binding would also capture it, so defer immutable reads
    // until we know that this call actually uses the binding.
    let saved = if lookup == Lookup::Local
      && prefix.is_none()
      && self
        .vars
        .get(name.local_key().as_ref())
        .is_some_and(|b| b.mutable && !b.outer)
    {
      Some(self.read(name)?)
    } else {
      None
    };
    if call.member.is_some()
      && let Some((first, _)) = call.split()
    {
      let value = self.expr(first, None)?;
      if let Some(result) = self.receiver_call(&value, call, expected, false)? {
        return Ok(result);
      }
      evaluated = Some(value);
    }
    match lookup {
      Lookup::Declared => {
        let inputs = Arguments::new(prefix, args, labels, evaluated);
        self.direct(
          name,
          self.function_targets(name, types)?,
          inputs,
          expected,
          span,
        )
      }
      Lookup::Prelude => {
        if let Some((label, _)) = labels.first() {
          return Err(named_value_error(label));
        }
        self.typed_collection(call, evaluated, expected)
      }
      Lookup::Local => self.local_call(call, evaluated, saved),
      Lookup::Missing => {
        let Some(base) = prefix else {
          return Err(self.env.unknown_function(name));
        };
        // Diagnose missing declarations (including an import hint)
        // before checking arguments intended for a callable field.
        let value = match evaluated {
          Some(value) => value,
          None => self.expr(base, None)?,
        };
        let f = self.select_member(value, name, data::MemberSite::Call, Hint::Value(None))?;
        if f.ty.is_python() {
          return self.python_call(f, None, args, labels, types, python::Site::Value(name.span));
        }
        check_value_args(name.span, types, labels)?;
        self.invoke(f, name.span, None, args, span)
      }
    }
  }

  fn local_call(
    &mut self,
    call: &Call<'_>,
    evaluated: Option<Value>,
    saved: Option<Value>,
  ) -> Result<Value> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    // A dot expression reads a mutable callback after its receiver.
    // A direct call takes the snapshot before the first argument.
    if let Some(base) = prefix {
      let input = if let Some(value) = evaluated {
        value
      } else {
        let ty = self
          .vars
          .get(name.local_key().as_ref())
          .and_then(|binding| {
            if let Ty::Function(params, _) = &binding.value.ty {
              params.first().cloned()
            } else {
              None
            }
          });
        self.expr(base, ty.as_ref())?
      };
      let f = self.read(name)?;
      if f.ty.is_python() {
        return self.python_call(
          f,
          Some(input),
          args,
          call.labels,
          call.types,
          python::Site::Name(name),
        );
      }
      check_value_args(name.span, call.types, call.labels)?;
      return self.invoke(f, name.span, Some(input), args, span);
    }
    let f = match saved {
      Some(value) => value,
      None => self.read(name)?,
    };
    if f.ty.is_python() {
      let rest = if evaluated.is_some() {
        &args[1..]
      } else {
        args
      };
      return self.python_call(
        f,
        evaluated,
        rest,
        call.labels,
        call.types,
        python::Site::Name(name),
      );
    }
    check_value_args(name.span, call.types, call.labels)?;
    if let Some(value) = evaluated {
      return self.invoke(f, name.span, Some(value), &args[1..], span);
    }
    self.invoke(f, name.span, None, args, span)
  }

  pub(super) fn prelude(&mut self, call: &Call<'_>, hint: Hint<'_>) -> Result<Input> {
    let expected = hint.known();
    let Call { name, span, .. } = *call;
    if primitives::ordering(&name.value) {
      return self.ordering_call(call, expected).map(Input::Value);
    }
    if matches!(
      name.value.as_str(),
      "enumerate" | "pairwise" | "zip" | "reversed"
    ) {
      return self.traversal_call(call, hint);
    }
    if matches!(name.value.as_str(), "keys" | "values" | "items") {
      return self.dictionary_projection(call, expected);
    }
    if let Some(relation) = SetRelation::named(&name.value) {
      return self
        .set_predicate(call, relation, expected)
        .map(Input::Value);
    }
    if matches!(name.value.as_str(), "bytes" | "bytearray") {
      return self.buffer_call(call, expected).map(Input::Value);
    }
    if matches!(
      name.value.as_str(),
      "append" | "extend" | "insert" | "with_byte" | "add" | "remove"
    ) {
      return self.update_call(call, expected).map(Input::Value);
    }
    if name.value == "dict"
      && call.member.is_none()
      && let Some((source, [])) = call.split()
      && let Some(rows) = super::projections::DictInput::selected(self, source, hint)
    {
      return self.selected_dict(source, rows, hint, span);
    }
    if name.value == "get" {
      return self.get_call(call, hint).map(Input::Value);
    }
    if Self::query_arity(&name.value).is_some() {
      return self.query_call(call, hint);
    }
    if matches!(name.value.as_str(), "contains" | "count" | "index") {
      return self.search_call(call, expected).map(Input::Value);
    }
    self.prelude_value(call, hint).map(Input::Value)
  }

  // Keep the temporaries for receiver lookup off the recursive path
  // through traversals, queries and collection updates.
  fn prelude_value(&mut self, call: &Call<'_>, hint: Hint<'_>) -> Result<Value> {
    let expected = hint.known();
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let truth = name.value == "bool"
      && matches!(call.split(), Some((arg, [])) if traversal::can_yield_rows(arg));
    let array = call.member.is_none() && text::array_receiver(&name.value, hint.shape());
    if let Some((first, rest)) = call.split()
      && (prefix.is_some() || call.member.is_some() || array || truth)
    {
      // A constructor can supply context to the whole input, even a
      // nested call or block. Only evaluate it separately if a receiver
      // method or callable field could take priority.
      if matches!(name.value.as_str(), "list" | "dict" | "set" | "frozenset")
        && call.member.is_none()
      {
        if !rest.is_empty() {
          return Err(span.error(format!("{} takes zero or one argument", name.value)));
        }
        return self.builtin_call(
          &name.value,
          std::slice::from_ref(first),
          None,
          expected,
          span,
        );
      }
      let hint = if name.value == "range" {
        Some(&Ty::I32)
      } else if array && related::Preview::new(self).returns_bytes(first) {
        Some(&Ty::ByteArray)
      } else {
        None
      };
      let input = if truth {
        // A direct traversal already has a length. Ordinary values
        // still go through receiver lookup and scalar conversion.
        match self.input(first, None)? {
          Input::Rows(rows) => return Ok(self.nonempty(rows.length)),
          Input::Value(value) => value,
        }
      } else {
        self.expr(first, call.prelude_hint(hint))?
      };
      if let Some(result) = self.member_call(&input, call, expected)? {
        return Ok(result);
      }
      return self.builtin_call(&name.value, rest, Some(input), expected, span);
    }
    self.builtin_call(&name.value, args, None, expected, span)
  }

  // Built-ins can retain uncollected rows. Only ordinary values can
  // have methods. Only an explicit dot can call a stored field.
  pub(in crate::check) fn member_call(
    &mut self,
    base: &Value,
    call: &Call<'_>,
    expected: Option<&Ty>,
  ) -> Result<Option<Value>> {
    self.receiver_call(base, call, expected, true)
  }

  fn receiver_call(
    &mut self,
    base: &Value,
    call: &Call<'_>,
    expected: Option<&Ty>,
    allow_field: bool,
  ) -> Result<Option<Value>> {
    // The input of a prelude reference is a parameter. It cannot
    // redirect an already selected operation to a receiver method.
    let Some(name) = call.member else {
      return Ok(None);
    };
    let result = self.try_receiver(base, &Call { name, ..*call }, expected, allow_field)?;
    if result.is_some()
      && let Some(facts) = &mut self.generated.inspection
    {
      facts.receiver(name);
    }
    Ok(result)
  }

  fn try_receiver(
    &mut self,
    base: &Value,
    call: &Call<'_>,
    expected: Option<&Ty>,
    allow_field: bool,
  ) -> Result<Option<Value>> {
    if call.prefix.is_some() && base.ty.is_python() {
      return self.python_method(base, call).map(Some);
    }
    if let Some(result) = self.interface_call(base, call)? {
      return Ok(Some(result));
    }
    let Call {
      prefix,
      name,
      args,
      span,
      ..
    } = *call;
    if let Some(targets) = self.method_targets(&base.ty, name, call.types)? {
      let (receiver, rest) = call.split().unwrap();
      let inputs = Arguments::new(Some(receiver), rest, call.labels, Some(base.clone()));
      return self.direct(name, targets, inputs, expected, span).map(Some);
    }
    if !allow_field || prefix.is_none() || !matches!(base.ty, Ty::Struct(..)) {
      return Ok(None);
    }
    let Some((index, ty @ Ty::Function(..))) = self.lookup_field(&base.ty, name)? else {
      return Ok(None);
    };
    let field = self.value(ty, Op::Field(base.reg, index as u32));
    self.invoke(field, name.span, None, args, span).map(Some)
  }
}
