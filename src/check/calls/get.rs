//! Required subscripts, optional reads and reads with an explicit
//! default share the same bounds and dictionary lookup rules.

use super::*;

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
    if !related::usable_hint(slot) {
      let saved = b.region(|b| b.item_argument(self.expr, slot))?;
      *slot = saved.1.ty.clone();
      self.saved = Some(saved);
    }
    Ok(())
  }

  fn read(self, b: &mut Builder<'_, '_>, hint: Option<&Ty>) -> Result<Value> {
    if let Some((code, value)) = self.saved {
      b.code.extend(code);
      return b.coerce(value, hint, self.expr.span);
    }
    b.expr(self.expr, hint)
  }
}

impl Builder<'_, '_> {
  pub(super) fn get_call(&mut self, call: &Call<'_>, expected: Option<&Ty>) -> Result<Value> {
    let Call {
      name,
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
    let resolved = if self.may_have_member(first, name, Lookup::Prelude, prefix.is_some()) {
      let input = self.input(first, None)?;
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, prefix, name, written, expected, span)?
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
      None => self.get_input(first, &mut key, fallback.as_mut(), expected)?,
    };
    self.get_item(input, key, fallback, span)
  }

  fn get_input(
    &mut self,
    first: &Expr,
    key: &mut Argument<'_>,
    fallback: Option<&mut Argument<'_>>,
    expected: Option<&Ty>,
  ) -> Result<Input> {
    let hint = if fallback.is_some() {
      expected
    } else {
      context::iterable_element(expected, true)
    };
    use related::LookupContext;
    let mut shape = match related::Preview::new(self).lookup_context(first, hint) {
      LookupContext::Independent => return self.input(first, None),
      LookupContext::Sequence => return self.input(first, hint),
      LookupContext::Incomplete(ty) => ty,
    };
    let item = match &mut shape {
      Ty::Dict(k, v) => {
        key.infer(self, k)?;
        if **k != Ty::Never {
          k.key_kind(key.expr.span)?;
        }
        v
      }
      Ty::List(item) | Ty::Set(item, _) => item,
      _ => unreachable!(),
    };
    if let Some(other) = fallback {
      other.infer(self, item)?;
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
