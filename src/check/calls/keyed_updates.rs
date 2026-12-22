//! Keyed updates only need evidence for an empty key or value column.
//! Save a computed argument until its original position in the call.

use super::*;

pub(in crate::check) fn empty_braces(expr: &Expr) -> bool {
  matches!(&expr.value, ExprKind::Block(b) if b.stmts.is_empty() && b.tail.is_none())
}

impl Builder<'_, '_> {
  pub(super) fn keyed_update(
    &mut self,
    call: &Call<'_>,
    resolved: Option<Input>,
    shape: Option<Ty>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let name = call.name.value.as_str();
    let span = call.span;
    let (first, args) = call.split().unwrap();
    let mut key = Argument::new(&args[0]);
    let mut extra = args.get(1).map(Argument::new);
    let source = match (resolved, shape) {
      (Some(input), _) => self.materialize(input),
      (_, Some(ty @ Ty::Dict(..))) if name != "add" => {
        self.table_receiver(first, ty, &mut key, extra.as_mut(), expected)?
      }
      (_, Some(ty @ Ty::Set(..))) => self.table_receiver(first, ty, &mut key, None, expected)?,
      _ => self.expr(first, None)?,
    };
    if source.ty == Ty::Never {
      key.read(self, None)?;
      if let Some(value) = extra {
        value.read(self, None)?;
      }
      return Ok(source);
    }
    let hint = source.ty.key_hint();
    let (addition, removal) = match (name, &source.ty) {
      ("remove", Ty::Dict(..) | Ty::Set(..)) => (None, Some(key.read(self, hint)?)),
      ("add", Ty::Set(..)) => (Some(key.read(self, hint)?.reg), None),
      ("insert", Ty::Dict(_, ty)) => {
        let k = key.read(self, hint)?;
        let v = extra.unwrap().read(self, Some(ty))?;
        return self.insert_entry(source, k.reg, v.reg, span);
      }
      _ => return Err(span.error(format!("cannot call `{name}` on {}", source.ty))),
    };
    self.update_table(source, addition, removal, span)
  }

  pub(super) fn dict_constructor(&self, callee: &ExprKind) -> bool {
    callee.call_name().is_some_and(|call| {
      call.prefix.is_none()
        && self.env.scopes.operation(&call.name.value, call.name.span) == "dict"
        && self.lookup_call(call.name) == Lookup::Prelude
    })
  }

  pub(in crate::check) fn empty_dictionary(&self, expr: &Expr) -> bool {
    let ExprKind::Call(callee, args) = &expr.value else {
      return empty_braces(expr);
    };
    args.is_empty() && self.dict_constructor(&callee.value)
  }

  fn table_receiver(
    &mut self,
    first: &Expr,
    mut shape: Ty,
    key: &mut Argument<'_>,
    extra: Option<&mut Argument<'_>>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    // A fresh set literal can take either kind. A constructor or
    // stored set keeps its own kind even when the key is missing.
    let literal_set = matches!(shape, Ty::Set(..))
      && expected.is_some()
      && related::Preview::new(self).literal_set(first);
    let target = context::unique(expected, |ty| match (&shape, ty) {
      (Ty::Dict(..), Ty::Dict(..)) => Some(ty),
      (Ty::Set(_, a), Ty::Set(_, b)) if a == b || literal_set => Some(ty),
      _ => None,
    });
    if target.is_some() || !related::missing(&shape) {
      return self.expr(first, target);
    }

    let (key_ty, item_ty) = match &mut shape {
      Ty::Set(k, _) => (k, None),
      Ty::Dict(k, v) => (k, Some(v)),
      _ => unreachable!(),
    };
    if **key_ty == Ty::Never {
      key.infer(self, key_ty)?;
      if **key_ty != Ty::Never {
        key_ty.collection_key(key.expr.span, self.generics)?;
      }
    }
    if extra.is_none()
      && item_ty.as_deref().is_some_and(|ty| **ty == Ty::Never)
      && self.empty_dictionary(first)
    {
      return Err(
        first
          .span
          .error("cannot infer the value type of the empty dictionary")
          .help("Removing a key gives no value type. Annotate the result or use `dict::<K, V>()`."),
      );
    }
    if let (Some(arg), Some(ty)) = (extra, item_ty)
      && related::missing(ty)
    {
      arg.infer(self, ty)?;
    }
    let hint = match &shape {
      ty if related::usable_hint(ty) => Hint::Value(Some(ty)),
      Ty::Dict(k, _) if related::usable_hint(k) => Hint::Column(Column::Key, k),
      Ty::Dict(_, v) if related::usable_hint(v) => Hint::Column(Column::Value, v),
      _ => Hint::Value(None),
    };
    self.expr_at(first, hint, false)
  }
}
