//! Value queries share the traversal's logical positions. Text and
//! binary sequences keep their existing pattern search operations.

use super::*;
use crate::check::traversal::Rows;
use goo_runtime::TextMethod;

impl Builder<'_, '_> {
  pub(super) fn search_call(
    &mut self,
    call: &Call<'_>,
    method: TextMethod,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      prefix,
      name,
      args: written,
      span,
      ..
    } = *call;
    let inputs = call.split();
    let member = inputs.is_some_and(|(source, _)| {
      self.may_have_member(source, name, Lookup::Prelude, prefix.is_some())
    });
    let arity =
      || primitives::check_text_arity(method, written.len() + usize::from(prefix.is_some()), span);
    if !member {
      arity()?;
    }
    let (first, args) = inputs.expect("a member or a search has a receiver");
    let (input, saved) = if member {
      let input = self.input(first, None)?;
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, prefix, name, written, expected, span)?
      {
        return Ok(result);
      }
      arity()?;
      (input, None)
    } else {
      self.search_input(first, &args[0])?
    };
    self.search_value(method, input, saved, args, span)
  }

  fn search_input(&mut self, first: &Expr, key: &Expr) -> Result<(Input, Option<Value>)> {
    use related::SearchContext;
    let (elem, saved) = match related::Preview::new(self).search_context(first, key) {
      SearchContext::Independent => return Ok((self.input(first, None)?, None)),
      SearchContext::Element(ty) => (ty, None),
      SearchContext::ResolveKey(item) => {
        // Check a computed key once. Its instructions must run after
        // the receiver, including any assignment to a captured input.
        let saved = self.region(|b| b.search_key(key, &item))?;
        (saved.1.ty.clone(), Some(saved))
      }
    };
    let input = match first.value {
      _ if !related::usable_hint(&elem) => self.input(first, None)?,
      ExprKind::Call(..) | ExprKind::NamedCall(..) | ExprKind::Slice(..) => {
        self.input(first, Some(&elem))?
      }
      _ => Input::Value(self.expr(first, Some(&Ty::list(elem)))?),
    };
    let key = saved.map(|(code, value)| {
      self.code.extend(code);
      value
    });
    Ok((input, key))
  }

  // In a zipped row a computed field may supply one element type
  // while a literal in another field still needs the receiver's hint.
  fn search_key(&mut self, key: &Expr, item: &Ty) -> Result<Value> {
    if related::usable_hint(item) {
      return self.expr(key, Some(item));
    }
    if let (ExprKind::Tuple(items), Ty::Tuple(fields)) = (&key.value, item)
      && items.len() == fields.len()
    {
      let value = self.tuple_from(items, |b, i, e| b.search_key(e, &fields[i]))?;
      TypeSize::default().include(&value.ty, key.span)?;
      return Ok(value);
    }
    self.expr(key, None)
  }

  fn search_value(
    &mut self,
    method: TextMethod,
    input: Input,
    saved: Option<Value>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let rows = match input {
      Input::Rows(rows) => rows,
      Input::Value(seq) if matches!(seq.ty, Ty::List(_) | Ty::Range) => {
        self.prepare_rows(Input::Value(seq), span)?
      }
      Input::Value(seq) if text::source(&seq.ty).is_some() => {
        return self.text_method(method, args, Some(seq), span);
      }
      Input::Value(seq) if seq.ty == Ty::Never => {
        if saved.is_none() {
          self.expr(&args[0], None)?;
        }
        self.search_limits(&args[1..])?;
        return Ok(Value::never());
      }
      Input::Value(seq) => {
        return Err(span.error(format!(
          "`{}` requires a list, range, text or binary sequence, found {}",
          method.name(),
          seq.ty
        )));
      }
    };
    let key = match saved {
      Some(value) => value,
      None => self.equality_operand(&args[0], &rows.elem)?,
    };
    let (start, end) = self.search_limits(&args[1..])?;
    if key.ty == Ty::Never {
      return Ok(Value::never());
    }

    let zero = self.op(Op::Int(0));
    let end = match end {
      Some(bound) => self.limit_position(bound, rows.length, rows.length, zero),
      None => rows.length,
    };
    // Clamp the start to the end as well. An inverted interval visits
    // no rows and cannot start a text cursor outside its source.
    let start = start.map(|bound| self.limit_position(bound, rows.length, end, zero));
    let index = method == TextMethod::Index;
    let result = if let Some(range) = rows.range() {
      self.range_search(
        range,
        &rows,
        key,
        (start.unwrap_or(zero), end),
        index,
        args[0].span,
      )?
    } else {
      self.scan_equal(rows, key, start, end, index, args[0].span)?
    };
    if index {
      self.emit(Inst::RequirePosition(result));
    }
    Ok(Value {
      ty: Ty::I32,
      reg: result,
    })
  }

  fn search_limits(&mut self, args: &[Expr]) -> Result<(Option<Reg>, Option<Reg>)> {
    let mut bound = |arg: &Expr| self.search_bound(arg);
    let start = args.first().map(&mut bound).transpose()?.flatten();
    let end = args.get(1).map(bound).transpose()?.flatten();
    Ok((start, end))
  }

  fn limit_position(&mut self, raw: Reg, length: Reg, high: Reg, zero: Reg) -> Reg {
    // Adding a nonnegative length to a negative bound always fits i32.
    // A parameter or capture can still be in use after this call.
    let pos = self.op(Op::Copy(raw));
    let negative = self.op(Op::Binary(Binary::Lt, raw, zero));
    self.emit(Inst::If(
      negative,
      vec![Inst::Set(pos, Op::Binary(Binary::Add, raw, length))],
      vec![],
    ));
    let low = self.op(Op::Binary(Binary::Lt, pos, zero));
    self.emit(Inst::If(low, vec![Inst::Set(pos, Op::Copy(zero))], vec![]));
    let over = self.op(Op::Binary(Binary::Gt, pos, high));
    self.emit(Inst::If(over, vec![Inst::Set(pos, Op::Copy(high))], vec![]));
    pos
  }

  fn scan_equal(
    &mut self,
    rows: Rows,
    key: Value,
    start: Option<Reg>,
    end: Reg,
    index: bool,
    span: Span,
  ) -> Result<Reg> {
    let result = self.op(Op::Int(if index { -1 } else { 0 }));
    let one = self.op(Op::Int(1));
    self.for_window(rows, start, end, |b, row, next| {
      let item = row.into_value(b);
      let equal = b.binary(Binary::Eq, item, key, span)?;
      let action = if index {
        vec![
          Inst::Set(result, Op::Binary(Binary::Sub, next, one)),
          Inst::Break,
        ]
      } else {
        vec![Inst::Set(result, Op::Binary(Binary::Add, result, one))]
      };
      b.emit(Inst::If(equal.reg, action, vec![]));
      Ok(())
    })?;
    Ok(result)
  }

  // Map the bounds back to ascending row indexes before reversal.
  // For a hit or a miss (-1), subtracting a nonnegative offset fits
  // i32. Reflecting an arbitrary out-of-window candidate might not.
  fn range_search(
    &mut self,
    range: &Value,
    rows: &Rows,
    key: Value,
    (start, end): (Reg, Reg),
    index: bool,
    span: Span,
  ) -> Result<Reg> {
    let source = self.range_position(range.reg, key, span)?;
    let delta = match rows.offset {
      Some(offset) => self.op(Op::Binary(Binary::Sub, source, offset)),
      None => source,
    };
    let (lo, hi) = if rows.reversed() {
      (
        self.op(Op::Binary(Binary::Sub, rows.length, end)),
        self.op(Op::Binary(Binary::Sub, rows.length, start)),
      )
    } else {
      (start, end)
    };
    let at = match rows.stride {
      Some(step) => self.op(Op::Binary(Binary::Div, delta, step)),
      None => delta,
    };
    let after = self.op(Op::Binary(Binary::Ge, at, lo));
    let before = self.op(Op::Binary(Binary::Lt, at, hi));
    let within = self.op(Op::Binary(Binary::BitAnd, after, before));
    let found = if let Some(step) = rows.stride {
      let zero = self.op(Op::Int(0));
      let rem = self.op(Op::Binary(Binary::Rem, delta, step));
      let aligned = self.op(Op::Binary(Binary::Eq, rem, zero));
      self.op(Op::Binary(Binary::BitAnd, within, aligned))
    } else {
      within
    };
    let result = self.op(Op::Int(if index { -1 } else { 0 }));
    let update = if !index {
      Op::Int(1)
    } else if rows.reversed() {
      Op::Binary(Binary::Sub, self.last_index(rows.length), at)
    } else {
      Op::Copy(at)
    };
    self.emit(Inst::If(found, vec![Inst::Set(result, update)], vec![]));
    Ok(result)
  }

  // A range stores i32 elements, but comparisons can also accept other
  // numbers and unions. Project one possible i32, then compare it with
  // the original value so fractions, imaginary parts and tags still matter.
  fn range_position(&mut self, range: Reg, key: Value, span: Span) -> Result<Reg> {
    if key.ty == Ty::I32 {
      return Ok(self.op(Op::Sequence(Sequence::RangePosition, vec![range, key.reg])));
    }
    let candidate = self.value(Ty::I32, Op::Int(0));
    match &key.ty {
      Ty::Int | Ty::Float | Ty::Complex => {
        let real = self.primitive(Operation::Real, key.clone(), None, span)?;
        let min = self.value(Ty::I32, Op::Int(i32::MIN));
        let max = self.value(Ty::I32, Op::Int(i32::MAX));
        let lower = self.binary(Binary::Ge, real.clone(), min, span)?;
        let upper = self.binary(Binary::Le, real.clone(), max, span)?;
        let fits = self.op(Op::Binary(Binary::BitAnd, lower.reg, upper.reg));
        let (convert, ()) = self.region(|b| {
          let word = b.primitive(Operation::ToI32, real, None, span)?;
          b.emit(Inst::Set(candidate.reg, Op::Copy(word.reg)));
          Ok(())
        })?;
        self.emit(Inst::If(fits, convert, vec![]));
      }
      Ty::Union(members) => {
        let tag = members
          .binary_search(&Ty::I32)
          .map_err(|_| span.error(format!("cannot compare i32 and {}", key.ty)))?;
        let ty = self.op(Op::Int(tag as i32));
        let actual = self.op(Op::Field(key.reg, 0));
        let matches = self.op(Op::Binary(Binary::Eq, ty, actual));
        let unpack = Inst::Set(candidate.reg, Op::Field(key.reg, 1));
        self.emit(Inst::If(matches, vec![unpack], vec![]));
      }
      _ => return Err(span.error(format!("cannot compare i32 and {}", key.ty))),
    }
    let equal = self.binary(Binary::Eq, candidate.clone(), key, span)?;
    let pos = self.op(Op::Int(-1));
    let search = Op::Sequence(Sequence::RangePosition, vec![range, candidate.reg]);
    self.emit(Inst::If(equal.reg, vec![Inst::Set(pos, search)], vec![]));
    Ok(pos)
  }
}
