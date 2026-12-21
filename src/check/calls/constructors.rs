//! Explicit collection arguments can describe just one dictionary
//! column. Keep holes in the preview. Lower only concrete types.

use super::*;

impl Builder<'_, '_> {
  // A local dictionary may leave a whole column open. First use the
  // initializer, then direct operations on an empty local. The
  // preview never emits code or changes the order of evaluation.
  pub(in crate::check) fn local_value(
    &mut self,
    pattern: &Pattern,
    annotation: Option<&Type>,
    init: &Expr,
    rest: &[Stmt],
    tail: Option<&Expr>,
  ) -> Result<Value> {
    let empty_call = init.value.call_site().filter(|call| {
      call.positional.is_empty()
        && call.named.is_empty()
        && matches!(&call.callee.value, ExprKind::Var(id)
          if id.value == "dict" && self.lookup_call(id) == Lookup::Prelude)
    });
    let (span, args) = match annotation {
      Some(crate::Spanned {
        value: TypeKind::Named(name, args),
        span,
      }) if name == "dict" && self.partial_types(args) => (*span, args.as_slice()),
      Some(syntax) => {
        let ty = self.ty(syntax)?;
        self.require_type(&ty, syntax.span)?;
        return self.expr(init, Some(&ty));
      }
      None => match &empty_call {
        Some(call) if self.partial_types(call.types) => (call.callee.span, call.types),
        _ => return self.expr(init, None),
      },
    };
    let mut ty = self.collection_type(&span.at("dict".to_owned()), args, 0, span)?;
    let Ty::Dict(key, item) = &mut ty else {
      unreachable!()
    };
    if let Some(Ty::Dict(k, v)) = related::Preview::new(self).collection_shape(init) {
      if **key == Ty::Never && related::usable_hint(&k) {
        *key = k;
      }
      if **item == Ty::Never && related::usable_hint(&v) {
        *item = v;
      }
    }
    if empty_braces(init) || empty_call.is_some() {
      for (arg, (slot, column)) in args.iter().zip([(key, Column::Key), (item, Column::Value)]) {
        if **slot != Ty::Never {
          continue;
        }
        if let PatternKind::Bind(name, _) = &pattern.value
          && let Some(found) = related::Preview::new(self).local_column(name, column, rest, tail)
        {
          **slot = found;
        } else {
          return Err(missing_type(arg.span).help(
            "Replace `_` with a type, supply an initial entry or use the dictionary directly, as in `d[key] = value`.",
          ));
        }
      }
    }
    self.dictionary_initializer(ty, init, span)
  }

  fn dictionary_initializer(&mut self, mut ty: Ty, init: &Expr, span: Span) -> Result<Value> {
    let evaluated = if let Ty::Dict(key, item) = &mut ty
      && (**key == Ty::Never || **item == Ty::Never)
    {
      // Overload selection can finish a type which a preview could not
      // see. Keep the written column fixed through ordinary checking.
      let hint = if **key != Ty::Never {
        Hint::Column(Column::Key, key)
      } else if **item != Ty::Never {
        Hint::Column(Column::Value, item)
      } else {
        Hint::Value(None)
      };
      let value = self.expr_at(init, hint, false)?;
      let Ty::Dict(k, v) = &value.ty else {
        return Err(
          init
            .span
            .error(format!("expected a dictionary, found {}", value.ty)),
        );
      };
      if **key == Ty::Never {
        *key = k.clone();
      }
      if **item == Ty::Never {
        *item = v.clone();
      }
      Some(value)
    } else {
      None
    };
    TypeSize::default().include(&ty, span)?;
    ty.validate_named(false, span, self.generics)?;
    self.require_type(&ty, span)?;
    match evaluated {
      Some(value) => self.coerce(value, Some(&ty), init.span),
      None => self.expr(init, Some(&ty)),
    }
  }

  pub(in crate::check) fn collection_type(
    &self,
    name: &Ident,
    types: &[Type],
    count: usize,
    span: Span,
  ) -> Result<Ty> {
    if !matches!(name.value.as_str(), "list" | "dict" | "set" | "frozenset") {
      return Err(
        name
          .span
          .error(format!("`{}` does not take type arguments", name.value)),
      );
    }
    if count > 1 {
      return Err(span.error(format!("{} takes zero or one argument", name.value)));
    }
    let slots = self.env.type_arity[&name.value];
    let mut bound = self.type_arguments(name, types, slots)?;
    for index in 0..slots {
      bound.entry(index).or_insert(Ty::Never);
    }
    let ty = substitute(&self.env.types[&name.value], &bound, span)?
      .expect("every collection parameter has a position");
    if !related::incomplete(&ty) {
      ty.validate_named(false, span, self.generics)?;
    } else if let Some(key) = ty.key_hint()
      && *key != Ty::Never
    {
      key.collection_key(span, self.generics)?;
    }
    Ok(ty)
  }

  pub(super) fn typed_collection(
    &mut self,
    call: &Call<'_>,
    evaluated: Option<Value>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      name,
      types,
      args,
      prefix,
      span,
      ..
    } = *call;
    let count = args.len() + usize::from(prefix.is_some());
    let ty = self.collection_type(name, types, count, span)?;
    let input = prefix.or_else(|| args.first());
    if !related::incomplete(&ty) {
      let value = self.construct_collection(&name.value, input, evaluated, Some(&ty), span)?;
      return self.coerce(value, Some(&ty), span);
    }
    if input.is_none()
      && expected.is_none()
      && let Some(arg) = types.iter().find(|ty| placeholder(ty))
    {
      return Err(missing_type(arg.span));
    }
    // If every position is open, the ordinary constructor supplies
    // context from the rows or from the expected result.
    let column = match &ty {
      Ty::Dict(key, _) if **key != Ty::Never => Hint::Column(Column::Key, key),
      Ty::Dict(_, value) if **value != Ty::Never => Hint::Column(Column::Value, value),
      _ => return self.construct_collection(&name.value, input, evaluated, expected, span),
    };
    self.partial_dictionary(call, column, evaluated, expected)
  }

  fn partial_dictionary(
    &mut self,
    call: &Call<'_>,
    column: Hint<'_>,
    evaluated: Option<Value>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let span = call.span;
    let input = call.split().map(|(first, _)| first);
    let (key, item) = column.dictionary();
    if let Some(ty) = context::unique(expected, |ty| {
      let Ty::Dict(k, v) = ty else { return None };
      (key.is_none_or(|t| t == k.as_ref()) && item.is_none_or(|t| t == v.as_ref())).then_some(ty)
    }) {
      let value = self.construct_collection("dict", input, evaluated, Some(ty), span)?;
      return self.coerce(value, Some(ty), span);
    }
    // Branches and computed pair sequences accept a whole input type.
    if evaluated.is_none()
      && let Some(expr) = input
      && let Some(target) = related::Preview::new(self).dictionary_target(call.name, expr, column)
    {
      TypeSize::default().include(&target, span)?;
      let value = self.construct_collection("dict", input, None, Some(&target), span)?;
      return self.coerce(value, Some(&target), span);
    }
    let value = if evaluated.is_none()
      && let Some(expr) = input
      && let Some(rows) = projections::DictInput::selected(self, expr, column)
    {
      let rows = self.selected_dict(expr, rows, column, span)?;
      self.materialize(rows)
    } else {
      self.construct_collection("dict", input, evaluated, None, span)?
    };
    let Ty::Dict(k, v) = &value.ty else {
      return Ok(value);
    };
    let ty = Ty::dict(key.unwrap_or(k).clone(), item.unwrap_or(v).clone());
    TypeSize::default().include(&ty, span)?;
    self.coerce(value, Some(&ty), span)
  }
}
