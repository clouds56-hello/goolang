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
      let input = self.input(first, None)?;
      if let Input::Value(value) = &input
        && let Some(result) = self.member_call(value, prefix, name, args, expected, span)?
      {
        return Ok(result);
      }
      Some(input)
    } else {
      None
    };
    arity(span, 1 + rest.len(), count)?;
    if name.value == "extend" {
      return self.extend_call(first, resolved, &rest[0], expected, span);
    }
    let mut item = Argument::new(&rest[rest.len() - 1]);
    let value = match resolved {
      Some(input) => self.materialize(input),
      None => self.update_receiver(first, replace, &mut item, expected)?,
    };
    if value.ty == Ty::Never {
      if replace {
        self.expr(&rest[0], Some(&Ty::I32))?;
        self.byte_operand(item.expr)?;
      } else {
        item.read(self, None)?;
      }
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
    let extra = match &value.ty {
      Ty::List(elem) => item.read(self, Some(elem))?,
      Ty::ByteArray => self.byte_operand(item.expr)?,
      ty => return Err(span.error(format!("append requires a list or bytearray, found {ty}"))),
    };
    if extra.ty == Ty::Never {
      // No append will run. Keep its established result type for other
      // branches, e.g. if flag { [1n].append({ return; }) } else { [2] }.
      return Ok(value);
    }
    let one = self.op(Op::Int(1));
    let dest = self.copy_prefix(value, one);
    self.push_item(&dest, extra.reg);
    Ok(dest)
  }

  pub(super) fn copy_prefix(&mut self, value: Value, extra: Reg) -> Value {
    let op = match &value.ty {
      Ty::List(_) => Op::ListWithPrefix,
      Ty::ByteArray => Op::ArrayWithPrefix,
      _ => unreachable!("checked sequence prefix"),
    };
    self.value(value.ty, op(value.reg, extra))
  }

  pub(super) fn push_item(&mut self, dest: &Value, item: Reg) {
    let push = match &dest.ty {
      Ty::List(_) => Inst::Push,
      Ty::ByteArray => Inst::PushByte,
      _ => unreachable!("checked sequence prefix"),
    };
    self.emit(push(dest.reg, item));
  }
}
