//! A list and the new item can help type each other. A byte literal
//! has only one applicable buffer type. Resolve members before giving
//! either kind of receiver the prelude operation's context.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn sequence_update(
    &mut self,
    call: &Call<'_>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let replace = name.value == "with_byte";
    let count = if replace { 3 } else { 2 };
    let Some((first, rest)) = call.split() else {
      return Err(span.error(format!("expected {count} arguments, found 0")));
    };
    let resolved = if self.may_have_member(first, name, Lookup::Prelude, prefix.is_some()) {
      let value = self.expr(first, None)?;
      if let Some(result) = self.member_call(&value, prefix, name, args, expected, span)? {
        return Ok(result);
      }
      Some(value)
    } else {
      None
    };
    arity(span, 1 + rest.len(), count)?;
    let mut item = Argument::new(&rest[rest.len() - 1]);
    let value = match resolved {
      Some(value) => value,
      None => self.update_receiver(first, replace, &mut item, expected)?,
    };
    if value.ty == Ty::Never {
      if replace {
        self.expr(&rest[0], Some(&Ty::I32))?;
      }
      item.read(self, replace.then_some(&Ty::I32))?;
      return Ok(value);
    }
    if replace {
      if value.ty != Ty::ByteArray {
        return Err(first.span.error("with_byte requires a bytearray"));
      }
      return self.update_index(value, &rest[0], None, item.expr, span);
    }
    self.append_item(value, item, first.span)
  }

  fn update_receiver(
    &mut self,
    first: &Expr,
    replace: bool,
    item: &mut Argument<'_>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    match related::Preview::new(self).receiver(first) {
      Some(Ty::Bytes) => self.expr(first, Some(&Ty::ByteArray)),
      Some(Ty::List(elem)) if !replace => {
        if let Some(elem) = context::iterable_element(expected, false) {
          return self.expr(first, Some(&Ty::list(elem.clone())));
        }
        let input = self.list_input(first, *elem, item)?;
        Ok(self.materialize(input))
      }
      _ => self.expr(first, None),
    }
  }

  fn append_item(&mut self, value: Value, item: Argument<'_>, span: Span) -> Result<Value> {
    let elem = match &value.ty {
      Ty::List(elem) => elem.as_ref(),
      Ty::ByteArray => &Ty::I32,
      ty => return Err(span.error(format!("append requires a list or bytearray, found {ty}"))),
    };
    let extra = item.read(self, Some(elem))?;
    if extra.ty == Ty::Never {
      // No append will run. Keep its established result type for other
      // branches, e.g. if flag { [1n].append({ return; }) } else { [2] }.
      return Ok(value);
    }
    if value.ty == Ty::ByteArray {
      let len = self.op(Op::Int(1));
      let data = self.op(Op::ListWithCapacity(len));
      self.emit(Inst::Push(data, extra.reg));
      let suffix = self.op(Op::BytesFromList(data));
      return Ok(self.value(Ty::ByteArray, Op::Concat(value.reg, suffix)));
    }
    let len = self.op(Op::Length(value.reg));
    let one = self.op(Op::Int(1));
    let cap = self.op(Op::Binary(Binary::Add, len, one));
    let dest = self.value(value.ty.clone(), Op::ListWithCapacity(cap));
    self.for_elements(&value, elem.clone(), len, |b, v| {
      b.emit(Inst::Push(dest.reg, v.reg));
      Ok(())
    })?;
    self.emit(Inst::Push(dest.reg, extra.reg));
    Ok(dest)
  }
}
