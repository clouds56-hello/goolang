//! Stable extrema and sorting share input resolution and comparison keys.
//! Selectors keep one winner. Sorts evaluate a parallel key list once.

use super::*;
use crate::check::traversal::Rows;

impl Builder<'_, '_> {
  pub(super) fn ordering_call(&mut self, call: &Call<'_>, expected: Option<&Ty>) -> Result<Value> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let selection = primitives::extremum(&name.value);
    let (first, rest) = if let Some(receiver) = prefix {
      (receiver, args)
    } else {
      args
        .split_first()
        .ok_or_else(|| span.error(format!("{} needs an input", name.value)))?
    };
    let explicit = matches!(selection, Some((_, false))) && !rest.is_empty();
    let input = if explicit {
      let hint = call.prelude_hint(expected);
      Input::Value(self.lower_expr(first, Hint::Value(hint), false)?)
    } else {
      let hint = context::iterable_element(expected, selection.is_some());
      self.input(first, call.prelude_hint(hint))?
    };
    if let Input::Value(base) = &input
      && let Some(result) = self.member_call(base, call, expected)?
    {
      return Ok(result);
    }
    let Some((compare, by_key)) = selection else {
      return self.sorted(input, name, rest, span);
    };
    if explicit {
      let Input::Value(value) = input else {
        unreachable!()
      };
      let mut values = vec![value];
      for expr in rest {
        let next = self.expr(expr, Some(&values[0].ty))?;
        values.push(next);
      }
      return self.select_values(compare, values, span);
    }
    if by_key {
      arity(span, rest.len() + 1, 2)?;
    }
    // Only an unprojected binary sequence has this exact contiguous
    // layout. Key functions and traversal windows keep normal row order.
    if !by_key
      && let Input::Value(data) = &input
      && matches!(data.ty, Ty::Bytes | Ty::ByteArray | Ty::MemoryView)
    {
      let operation = match (data.ty == Ty::MemoryView, compare == Binary::Lt) {
        (false, true) => Sequence::ByteMin,
        (false, false) => Sequence::ByteMax,
        (true, true) => Sequence::ViewMin,
        (true, false) => Sequence::ViewMax,
      };
      let len = self.op(Op::Length(data.reg));
      let zero = self.op(Op::Int(0));
      let seen = self.op(Op::Binary(Binary::Gt, len, zero));
      return self.optional(seen, Ty::I32, |b| {
        Ok(b.op(Op::Sequence(operation, vec![data.reg])))
      });
    }
    let rows = self.prepare_rows(input, first.span)?;
    if !by_key && let Some(seq) = rows.range() {
      return self.range_extreme(seq, &rows, compare);
    }
    let elem = rows.elem.clone();
    let function = rest
      .first()
      .map(|f| self.callback(f, std::slice::from_ref(&elem), None))
      .transpose()?;
    // Both registers are live across loop back edges. Give them harmless
    // initial roots before any iteration can overwrite a temporary slot.
    let winner = self.op(Op::Unit);
    let best = self.op(Op::Unit);
    let seen = self.op(Op::Bool(false));
    self.for_rows(rows, |b, row| {
      let item = row.into_value(b);
      let key = match function {
        Some((callback, ty)) => b.value(ty, Op::Invoke(callback, vec![item.reg])),
        None => item.clone(),
      };
      let key = b.order_key(key, span)?;
      let take = b.new_reg();
      let (compare_keys, ()) = b.region(|b| {
        let previous = Value {
          ty: key.ty.clone(),
          reg: best,
        };
        let better = b.binary(compare, key.clone(), previous, span)?;
        b.emit(Inst::Set(take, Op::Copy(better.reg)));
        Ok(())
      })?;
      b.emit(Inst::If(
        seen,
        compare_keys,
        vec![Inst::Set(take, Op::Bool(true))],
      ));
      b.emit(Inst::If(
        take,
        vec![
          Inst::Set(winner, Op::Copy(item.reg)),
          Inst::Set(best, Op::Copy(key.reg)),
          Inst::Set(seen, Op::Bool(true)),
        ],
        vec![],
      ));
      Ok(())
    })?;
    self.optional(seen, elem, |_| Ok(winner))
  }

  fn range_extreme(&mut self, seq: &Value, rows: &Rows, compare: Binary) -> Result<Value> {
    let len = rows.length;
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, len, zero));
    self.optional(nonempty, Ty::I32, |b| {
      let (first, end) = b.range_bounds(seq, rows, zero);
      let best = b.op(Op::Binary(compare, end, first));
      b.emit(Inst::If(
        best,
        vec![Inst::Set(first, Op::Copy(end))],
        vec![],
      ));
      Ok(first)
    })
  }

  fn select_values(&mut self, compare: Binary, values: Vec<Value>, span: Span) -> Result<Value> {
    // All arguments have been evaluated before the first key is checked.
    let mut values = values.into_iter();
    let first = values.next().unwrap();
    let result = self.value(first.ty.clone(), Op::Copy(first.reg));
    let key = self.order_key(first, span)?;
    let best = self.value(key.ty, Op::Copy(key.reg));
    for item in values {
      let key = self.order_key(item.clone(), span)?;
      let better = self.binary(compare, key.clone(), best.clone(), span)?;
      self.emit(Inst::If(
        better.reg,
        vec![
          Inst::Set(result.reg, Op::Copy(item.reg)),
          Inst::Set(best.reg, Op::Copy(key.reg)),
        ],
        vec![],
      ));
    }
    Ok(result)
  }

  fn sorted(&mut self, input: Input, name: &Ident, rest: &[Expr], span: Span) -> Result<Value> {
    let by_key = name.value == "sorted_by";
    let required = usize::from(by_key);
    if !(required..=required + 1).contains(&rest.len()) {
      return Err(span.error(format!(
        "{} expects {} or {} arguments including the input",
        name.value,
        required + 1,
        required + 2
      )));
    }
    let input = self.materialize(input);
    let items = self.collect_list(input, span)?;
    let (elem, len) = self.sequence(&items, span)?;
    let callback = if by_key {
      Some(self.callback(&rest[0], std::slice::from_ref(&elem), None)?)
    } else {
      None
    };
    let reverse = if let Some(flag) = rest.get(required) {
      self.expr(flag, Some(&Ty::Bool))?.reg
    } else {
      self.op(Op::Bool(false))
    };

    let separate =
      callback.is_some() || matches!(elem, Ty::ByteArray | Ty::MemoryView | Ty::NoneType);
    let (keys, kind) = if separate {
      let keys = self.op(Op::ListWithCapacity(len));
      let kind = self.for_elements(&items, elem, len, |b, item| {
        let key = match callback {
          Some((function, ty)) => b.value(ty, Op::Invoke(function, vec![item.reg])),
          None => item,
        };
        let normalized = b.order_key(key, span)?;
        b.emit(Inst::Push(keys, normalized.reg));
        Ok(normalized.ty.scalar().unwrap())
      })?;
      (Some(keys), kind)
    } else {
      let kind = elem.key_kind(span)?;
      if elem == Ty::Float {
        self.for_elements(&items, elem, len, |b, value| {
          b.check_key(kind, value.reg);
          Ok(())
        })?;
      }
      (None, kind)
    };
    Ok(self.value(
      items.ty,
      Op::Sorted {
        items: items.reg,
        keys,
        kind,
        reverse,
      },
    ))
  }

  fn order_key(&mut self, item: Value, span: Span) -> Result<Value> {
    let key = self.freeze(item);
    let kind = key.ty.key_kind(span)?;
    self.check_key(kind, key.reg);
    Ok(match key.ty {
      Ty::Bool => self.primitive(Operation::ToI32, key, None, span)?,
      Ty::NoneType => self.value(Ty::I32, Op::Int(0)),
      _ => key,
    })
  }
}
