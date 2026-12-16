//! Stable extrema and sorting share input resolution and comparison keys.
//! Selectors keep one winner. Sorts evaluate a parallel key list once.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn ordering_call(
    &mut self,
    name: &Ident,
    method: bool,
    prefix: Option<&Expr>,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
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
      // Preserve literal context without coercing an unrelated record
      // receiver before resolving a possible callable field.
      Input::Value(self.lower_expr(first, expected, false)?)
    } else {
      let hint = context::unique(expected, |ty| match ty {
        Ty::Enum(key, params) if selection.is_some() && key == "Option" => params.first(),
        Ty::List(elem) if selection.is_none() => Some(elem.as_ref()),
        _ => None,
      });
      self.input(first, hint)?
    };
    if method
      && let Input::Value(base) = &input
      && let Some(field) = self.callable_field(base, name)
    {
      return self.invoke(field, vec![], name.span, None, args, span);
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
    } else if let Input::Value(seq) = &input
      && seq.ty == Ty::Range
    {
      return self.range_extreme(seq, compare);
    }
    let rows = self.prepare_rows(input, first.span)?;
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
      let item = Value {
        ty: elem.clone(),
        reg: row.register(b),
      };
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

  fn range_extreme(&mut self, seq: &Value, compare: Binary) -> Result<Value> {
    let len = self.op(Op::Length(seq.reg));
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, len, zero));
    self.optional(nonempty, Ty::I32, |b| {
      let one = b.op(Op::Int(1));
      let last = b.op(Op::Binary(Binary::Sub, len, one));
      let first = b.element(seq, Ty::I32, zero);
      let end = b.element(seq, Ty::I32, last);
      let best = b.op(Op::Binary(compare, end.reg, first.reg));
      b.emit(Inst::If(
        best,
        vec![Inst::Set(first.reg, Op::Copy(end.reg))],
        vec![],
      ));
      Ok(first.reg)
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
    let input = self.materialize(input)?;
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
