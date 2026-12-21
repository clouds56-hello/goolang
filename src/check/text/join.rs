//! Evaluate parts once. Measure their visible bytes before allocating
//! the output, then replay only the saved positions for direct inputs.

use super::*;
use traversal::{Input, Rows};

fn binary_chunk(ty: &Ty) -> bool {
  match ty {
    Ty::Union(members) => members.iter().all(binary),
    _ => binary(ty),
  }
}

impl Builder<'_, '_> {
  // A binary list can contain a different kind of buffer at every
  // position. Resolve each expression once, in source order. Delay
  // packing the values until we know which tags the list actually needs.
  fn literal_parts(&mut self, items: &[Expr], separator: &Ty) -> Result<Input> {
    let len = self.op(Op::Int(items.len() as i32));
    let list = self.op(Op::ListWithCapacity(len));
    let mut values: Vec<Value> = Vec::new();
    let mut exits = *separator == Ty::Never;
    for item in items {
      let hint = match separator {
        Ty::Str => Some(&Ty::Str),
        Ty::Never => None,
        _ => {
          let fallback = values.first().map_or(&Ty::Bytes, |v| &v.ty);
          related::Preview::new(self).chunk_hint(item, fallback)
        }
      };
      let v = self.expr(item, hint)?;
      if v.ty == Ty::Never {
        exits = true;
      } else if *separator == Ty::Str {
        self.emit(Inst::Push(list, v.reg));
      } else if *separator == Ty::Never || binary_chunk(&v.ty) {
        values.push(v);
      } else {
        return Err(item.span.error(format!(
          "binary `join` expects bytes, bytearray or memoryview items, found {}",
          v.ty
        )));
      }
    }
    if exits {
      return Ok(Input::Value(Value::never()));
    }
    let elem = if *separator == Ty::Str {
      Ty::Str
    } else {
      Ty::union(values.iter().map(|v| v.ty.clone()).collect())
    };
    for (value, item) in values.into_iter().zip(items) {
      let part = self.coerce(value, Some(&elem), item.span)?;
      if let Some(facts) = &mut self.generated.inspection {
        facts.coercion(item, &part.ty, self.generics);
      }
      self.emit(Inst::Push(list, part.reg));
    }
    Ok(Input::Value(Value {
      ty: Ty::list(elem),
      reg: list,
    }))
  }

  fn join_input(&mut self, arg: &Expr, separator: &Ty) -> Result<Input> {
    if let ExprKind::List(items) = &arg.value
      && !items.is_empty()
    {
      let input = self.literal_parts(items, separator)?;
      if let Some(facts) = &mut self.generated.inspection
        && let Input::Value(value) = &input
      {
        facts.typed(arg, &value.ty, self.generics);
      }
      return Ok(input);
    }
    let unicode = *separator == Ty::Str;
    let item = if unicode { Ty::Str } else { Ty::Bytes };
    // An unconstrained result can still take the original list hint.
    // Let a string, overload or concrete collection keep its own shape.
    match related::Preview::new(self).receiver(arg) {
      Some(Ty::Never) => self.contextual_input(arg, &Ty::list(item)),
      Some(Ty::List(t)) if unicode || *t == Ty::Never => {
        self.contextual_input(arg, &Ty::list(item))
      }
      Some(Ty::Set(t, _) | Ty::Dict(t, _)) if *t == Ty::Never => self.key_input(arg, Some(&item)),
      _ => self.input(arg, None),
    }
  }

  pub(super) fn join_text(&mut self, op: Text, separator: Value, arg: &Expr) -> Result<Value> {
    let input = self.join_input(arg, &separator.ty)?;
    let elem = input.element(arg.span)?;
    if separator.ty == Ty::Never || *elem == Ty::Never {
      return Ok(Value::never());
    }
    if !(op.unicode() && *elem == Ty::Str || !op.unicode() && binary_chunk(elem)) {
      let expected = if op.unicode() {
        "text `join` expects str items"
      } else {
        "binary `join` expects bytes, bytearray or memoryview items"
      };
      let error = arg.span.error(format!("{expected}, found {elem}"));
      return Err(match &input {
        Input::Value(v) if matches!(v.ty, Ty::Dict(..)) => {
          error.help("A dictionary yields its keys. Use `parts.values()` to join the values.")
        }
        _ if op.unicode() => {
          error.help("To format each item explicitly, use `parts.map(x => str(x))`.")
        }
        _ if matches!(elem, Ty::I32 | Ty::Int) => {
          error.help("Use `bytes(items)` or `bytearray(items)` to assemble individual octets.")
        }
        _ => error,
      });
    }

    if let Input::Value(text) = &input
      && text.ty == Ty::Str
    {
      return Ok(self.join_scalars(separator.reg, text.reg));
    }
    // Homogeneous buffers and strings already have the layout for
    // the native list join. Keep that path allocation-free until join.
    let list = match &input {
      Input::Value(v)
        if matches!(v.ty, Ty::List(_)) && matches!(elem, Ty::Str | Ty::Bytes | Ty::ByteArray) =>
      {
        Some(v.reg)
      }
      _ => None,
    };
    let rows = self.prepare_rows(input, arg.span)?;
    let space = self.measure_parts(&rows, &separator, op.unicode())?;
    if let Some(list) = list {
      return Ok(self.value(separator.ty, Op::Text(op, vec![separator.reg, list])));
    }
    let limit = self.op(Op::Int(MAX_SCALAR_BYTES as i32));
    let size = self.op(Op::Binary(Binary::Sub, limit, space));
    Ok(self.copy_parts(rows, separator, size))
  }

  // The input is one string. Check the extra bytes per gap before
  // multiplying, without allocating a one-character value for each row.
  fn join_scalars(&mut self, separator: Reg, text: Reg) -> Value {
    let result = self.value(Ty::Str, Op::Copy(text));
    let size = self.text_size(true, text);
    let limit = self.op(Op::Int(MAX_SCALAR_BYTES as i32));
    self.check_join_cost(size, limit);
    let width = self.text_size(true, separator);
    let (with_separator, ()) = self.scoped(|b| {
      let count = b.op(Op::StrLength(text));
      let one = b.op(Op::Int(1));
      let many = b.op(Op::Binary(Binary::Gt, count, one));
      let (assemble, ()) = b.scoped(|b| {
        let gaps = b.op(Op::Binary(Binary::Sub, count, one));
        let space = b.op(Op::Binary(Binary::Sub, limit, size));
        let available = b.op(Op::Binary(Binary::Div, space, gaps));
        b.check_join_cost(width, available);
        let extra = b.op(Op::Binary(Binary::Mul, gaps, width));
        let size = b.op(Op::Binary(Binary::Add, size, extra));
        b.emit(Inst::Set(
          result.reg,
          Op::JoinScalars {
            separator,
            text,
            size,
          },
        ));
      });
      b.emit(Inst::If(many, assemble, vec![]));
    });
    self.emit(Inst::If(width, with_separator, vec![]));
    result
  }

  fn check_join_cost(&mut self, cost: Reg, space: Reg) {
    let excessive = self.op(Op::Binary(Binary::Gt, cost, space));
    self.emit(Inst::If(
      excessive,
      vec![Inst::Trap("join exceeds the resource limit")],
      vec![],
    ));
  }

  fn measure_parts(&mut self, rows: &Rows, separator: &Value, unicode: bool) -> Result<Reg> {
    let space = self.op(Op::Int(MAX_SCALAR_BYTES as i32));
    let width = self.text_size(unicode, separator.reg);
    let gap = self.op(Op::Int(0));
    self.for_rows(rows.clone(), |b, row| {
      let item = row.into_value(b);
      // Buffers and views both start with their visible byte count.
      let reg = if matches!(item.ty, Ty::Union(_)) {
        b.op(Op::Field(item.reg, 1))
      } else {
        item.reg
      };
      let size = b.text_size(unicode, reg);
      for cost in [gap, size] {
        b.check_join_cost(cost, space);
        b.emit(Inst::Set(space, Op::Binary(Binary::Sub, space, cost)));
      }
      b.emit(Inst::Set(gap, Op::Copy(width)));
      Ok(())
    })?;
    Ok(space)
  }

  fn copy_parts(&mut self, rows: Rows, separator: Value, size: Reg) -> Value {
    let empty = self.op(Op::Scalar(Constant::Bytes(vec![])));
    let dest = self.op(Op::ArrayWithPrefix(empty, size));
    let sep = source(&separator.ty).unwrap();
    let one = self.op(Op::Int(1));
    let length = rows.length;
    self.for_window(rows, None, length, |b, row, next| {
      let later = b.op(Op::Binary(Binary::Gt, next, one));
      b.emit(Inst::If(
        later,
        vec![Inst::PushBuffer(dest, separator.reg, sep)],
        vec![],
      ));
      let item = row.into_value(b);
      b.push_chunk(dest, item);
    });
    match separator.ty {
      Ty::ByteArray => Value {
        ty: Ty::ByteArray,
        reg: dest,
      },
      Ty::Str => self.value(Ty::Str, Op::FinishText(dest)),
      _ => self.value(Ty::Bytes, Op::FinishBytes(dest)),
    }
  }

  fn push_chunk(&mut self, dest: Reg, item: Value) {
    let Ty::Union(types) = &item.ty else {
      self.emit(Inst::PushBuffer(dest, item.reg, source(&item.ty).unwrap()));
      return;
    };
    let data = self.op(Op::Field(item.reg, 1));
    let direct = Inst::PushBuffer(dest, data, TextSource::Bytes);
    if let Ok(index) = types.binary_search(&Ty::MemoryView) {
      let tag = self.op(Op::Field(item.reg, 0));
      let view = self.op(Op::Int(index as i32));
      let is_view = self.op(Op::Binary(Binary::Eq, tag, view));
      self.emit(Inst::If(
        is_view,
        vec![Inst::PushBuffer(dest, data, TextSource::View)],
        vec![direct],
      ));
    } else {
      self.emit(direct);
    }
  }
}
