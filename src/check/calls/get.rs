//! Required subscripts, optional reads and reads with an explicit
//! default share the same bounds and dictionary lookup rules.

use super::*;

impl Builder<'_, '_> {
  // In a block or branch the shape can supply a complete type to an
  // empty result. Where keys are already typed, only constrain values.
  pub(in crate::check) fn lookup_shape<'t>(&self, expr: &Expr, ty: &'t Ty) -> Hint<'t> {
    use ExprKind as E;
    let Ty::Dict(_, value) = ty else {
      unreachable!()
    };
    match &expr.value {
      E::Block(block) if block.tail.is_some() => Hint::Shape(ty),
      E::If(..) | E::Loop(..) | E::Match(..) => Hint::Shape(ty),
      _ if self.dictionary_literal(expr) => {
        match related::Preview::new(self).collection_shape(expr) {
          Some(Ty::Dict(k, _)) if related::usable_hint(&k) => Hint::Column(Column::Value, value),
          _ => Hint::Value(Some(ty)),
        }
      }
      _ => Hint::Value(Some(ty)),
    }
  }

  // A computed initializer can have a result invisible to preview.
  // Check the key source with just the type of the lookup argument.
  fn with_lookup_key(&mut self, source: &Expr, key: &mut Argument<'_>) -> Result<Value> {
    let mut ty = Ty::Never;
    key.infer(self, &mut ty)?;
    ty.collection_key(key.expr.span, self.generics)?;
    self.expr_at(source, Hint::Column(Column::Key, &ty), false)
  }

  pub(in crate::check) fn dictionary_index(
    &mut self,
    source: &Expr,
    index: &Expr,
    mut key_type: Ty,
    item: Ty,
    span: Span,
  ) -> Result<Value> {
    let mut key = Argument::new(index);
    let data = if key_type == Ty::Never && !related::usable_hint(&item) {
      self.with_lookup_key(source, &mut key)?
    } else {
      key.infer(self, &mut key_type)?;
      key_type.collection_key(index.span, self.generics)?;
      let ty = Ty::dict(key_type, item);
      self.expr_at(source, Hint::Shape(&ty), false)?
    };
    let key = key.read(self, data.ty.key_hint())?;
    if data.ty == Ty::Never || key.ty == Ty::Never {
      return Ok(Value::never());
    }
    self.lookup(data, key, ReadMode::Required, span)
  }

  pub(super) fn get_call(&mut self, call: &Call<'_>, context: Hint<'_>) -> Result<Value> {
    let Call {
      prefix,
      args: written,
      span,
      ..
    } = *call;
    let count = written.len() + usize::from(prefix.is_some());
    let arity = || span.error(format!("get expects 2 or 3 arguments, found {count}"));
    let (first, args) = call.split().ok_or_else(arity)?;
    // Actual methods and callable fields can have a different arity
    // and result type. Give them the receiver before applying hints.
    let resolved = if call.member.is_some() {
      let input = self.input(first, None)?;
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, call, context.known())?
      {
        return Ok(result);
      }
      Some(input)
    } else {
      None
    };
    if !(1..=2).contains(&args.len()) {
      return Err(arity());
    }
    let mut key = Argument::new(&args[0]);
    let mut fallback = args.get(1).map(Argument::new);
    let input = match resolved {
      Some(input) => input,
      None => self.get_input(first, &mut key, fallback.as_mut(), context)?,
    };
    self.get_item(input, key, fallback, span)
  }

  fn get_input(
    &mut self,
    first: &Expr,
    key: &mut Argument<'_>,
    fallback: Option<&mut Argument<'_>>,
    context: Hint<'_>,
  ) -> Result<Input> {
    use related::LookupContext;
    let optional = fallback.is_none();
    let item = if optional {
      let mut hint = context::iterable_element(context.known(), true);
      // A lookup of T? also returns T?. Preserve nullable values in the
      // input literal when using the output to choose literal widths.
      if hint.is_some()
        && let Some(Ty::Dict(_, value) | Ty::List(value)) =
          related::Preview::new(self).collection_shape(first)
        && (value.present_members().is_some() || *value == Ty::NoneType)
      {
        hint = context.known();
      }
      Hint::Value(hint)
    } else {
      context
    };
    let hint = item.known();
    let lookup = related::Preview::new(self).lookup_context(
      first,
      hint,
      fallback.as_ref().map(|arg| arg.expr),
    );
    if matches!(lookup, LookupContext::Independent | LookupContext::Sequence)
      && matches!(item, Hint::Value(Some(_)) | Hint::Callback(..))
      && self.dictionary_literal(first)
    {
      let input = if optional && let Some(ty @ Ty::Union(_)) = hint {
        Hint::Column(Column::Value, ty)
      } else {
        Hint::Select(Selector::Index, &item)
      };
      return self.expr_at(first, input, false).map(Input::Value);
    }
    let mut shape = match lookup {
      LookupContext::Independent => return self.input(first, None),
      LookupContext::Sequence => return self.input(first, hint),
      LookupContext::Key => return self.with_lookup_key(first, key).map(Input::Value),
      LookupContext::Values(ty) => {
        return self
          .expr_at(first, Hint::Shape(&ty), false)
          .map(Input::Value);
      }
      LookupContext::Incomplete(ty) => ty,
    };
    let callback = match (&shape, context) {
      (Ty::Dict(..), Hint::Callback(..)) => Some(context),
      _ => None,
    };
    let item = match &mut shape {
      Ty::Dict(k, v) => {
        key.infer(self, k)?;
        if **k != Ty::Never {
          k.collection_key(key.expr.span, self.generics)?;
        }
        v
      }
      Ty::List(item) | Ty::Set(item, _) => item,
      _ => unreachable!(),
    };
    if let Some(other) = fallback {
      let hint = callback.and_then(|hint| hint.for_item(self, other.expr));
      other.infer_with(self, item, hint)?;
    }
    if !related::usable_hint(&shape) {
      return self.input(first, hint);
    }
    self.contextual_input(first, &shape)
  }

  fn get_item(
    &mut self,
    input: Input,
    key: Argument<'_>,
    fallback: Option<Argument<'_>>,
    span: Span,
  ) -> Result<Value> {
    let target = match input {
      Input::Value(v) if v.ty == Ty::Never => {
        key.read(self, None)?;
        if let Some(other) = fallback {
          other.read(self, None)?;
        }
        return Ok(v);
      }
      Input::Value(v) if matches!(v.ty, Ty::Dict(..)) => Input::Value(v),
      other => Input::Rows(self.prepare_rows(other, span)?),
    };
    let (key_ty, item) = match &target {
      Input::Value(Value {
        ty: Ty::Dict(k, v), ..
      }) => (k.as_ref(), v.as_ref()),
      Input::Rows(rows) => (&Ty::I32, &rows.elem),
      _ => unreachable!(),
    };
    let key = key.read(self, Some(key_ty))?;
    let mode = if let Some(other) = fallback {
      let value = other.read(self, Some(item))?;
      if value.ty == Ty::Never {
        return Ok(value);
      }
      ReadMode::Fallback(value.reg)
    } else {
      ReadMode::Optional
    };
    if key.ty == Ty::Never {
      return Ok(key);
    }
    match target {
      Input::Value(d) => self.lookup(d, key, mode, span),
      Input::Rows(rows) => self.row_at(rows, key.reg, mode),
    }
  }
}
