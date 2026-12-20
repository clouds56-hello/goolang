use super::*;
use goo_runtime::Sequence as Seq;
use std::ops::Bound;
use traversal::Input;

struct Bounds {
  // An omitted start lets a traversal keep its existing offset.
  start: Option<Reg>,
  end: Reg,
  len: Reg,
  inclusive: bool,
}

impl Builder<'_, '_> {
  pub(super) fn range(
    &mut self,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let count = args.len() + usize::from(prefix.is_some());
    if !(1..=3).contains(&count) {
      return Err(span.error("range expects one, two or three arguments"));
    }
    let mut regs = Vec::new();
    if count == 1 {
      regs.push(self.op(Op::Int(0)));
    }
    if let Some(v) = prefix {
      regs.push(self.coerce(v, Some(&Ty::I32), span)?.reg);
    }
    for e in args {
      regs.push(self.expr(e, Some(&Ty::I32))?.reg);
    }
    if count < 3 {
      regs.push(self.op(Op::Int(1)));
    }
    Ok(self.value(Ty::Range, Op::Sequence(Seq::Range, regs)))
  }

  pub(super) fn range_expr(&mut self, bounds: &RangeExpr) -> Result<Value> {
    let start = self.expr(&bounds.start, Some(&Ty::I32))?.reg;
    let end = self.expr(&bounds.end, Some(&Ty::I32))?.reg;
    let one = self.op(Op::Int(1));
    let stop = if bounds.inclusive {
      // Stored ranges expose an exclusive i32 stop. Direct loops use a
      // separate final-element test and can still end at i32::MAX.
      let max = self.op(Op::Int(i32::MAX));
      let overflow = self.op(Op::Binary(Binary::Eq, end, max));
      self.emit(Inst::If(
        overflow,
        vec![Inst::Trap("exclusive range stop exceeds i32")],
        vec![],
      ));
      self.op(Op::Binary(Binary::Add, end, one))
    } else {
      end
    };
    Ok(self.value(Ty::Range, Op::Sequence(Seq::Range, vec![start, stop, one])))
  }

  fn slice_bounds(&mut self, bounds: &SliceBounds, len: Reg) -> Result<Option<Bounds>> {
    let mut bound = |e| self.expr(e, Some(&Ty::I32));
    let start = bounds.start.as_deref().map(&mut bound).transpose()?;
    let end = bounds.end_expr().map(bound).transpose()?;
    if start.iter().chain(&end).any(|v| v.ty == Ty::Never) {
      return Ok(None);
    }
    Ok(Some(Bounds {
      start: start.map(|v| v.reg),
      end: end.map_or(len, |v| v.reg),
      len,
      inclusive: matches!(bounds.end, Bound::Included(_)),
    }))
  }

  // A write checks its bounds after the replacement has run. Return the
  // half-open interval shared by both targets and direct traversals.
  fn check_bounds(&mut self, bounds: &Bounds) -> (Reg, Reg) {
    let zero = self.op(Op::Int(0));
    let begin = bounds.start.unwrap_or(zero);
    let past = if bounds.inclusive {
      Binary::Ge
    } else {
      Binary::Gt
    };
    for (lo, op, hi) in [
      (zero, Binary::Gt, begin),
      (begin, Binary::Gt, bounds.end),
      (bounds.end, past, bounds.len),
    ] {
      if lo != hi || op == Binary::Ge {
        let invalid = self.op(Op::Binary(op, lo, hi));
        self.emit(Inst::If(
          invalid,
          vec![Inst::Trap("invalid slice bounds")],
          vec![],
        ));
      }
    }
    let end = if bounds.inclusive {
      // The last position is strictly below len, so this cannot wrap.
      let one = self.op(Op::Int(1));
      self.op(Op::Binary(Binary::Add, bounds.end, one))
    } else {
      bounds.end
    };
    (begin, end)
  }

  pub(super) fn slice(
    &mut self,
    base: &Expr,
    bounds: &SliceBounds,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Input> {
    let input =
      if primitives::byte_array_hint(expected) && related::Preview::new(self).returns_bytes(base) {
        Input::Value(self.expr(base, Some(&Ty::ByteArray))?)
      } else {
        self.input(base, context::iterable_element(expected, false))?
      };
    // A tuple slice has a runtime length, so it produces a list.
    // Keep the projection as rows for an immediate consumer.
    let input = match input {
      Input::Value(source) if source.ty == Ty::PyObject => {
        let key = self.python_slice(bounds)?;
        return Ok(Input::Value(self.python_index(source.reg, key)));
      }
      Input::Value(ref value) if matches!(value.ty, Ty::Tuple(_)) => {
        Input::Rows(self.prepare_rows(input, base.span)?)
      }
      other => other,
    };
    let len = match &input {
      Input::Rows(rows) => rows.length,
      Input::Value(source) if source.ty.sequence_element().is_some() => {
        self.sequence(source, base.span)?.1
      }
      Input::Value(source) => return Err(span.error(format!("cannot slice {}", source.ty))),
    };
    let Some(bounds) = self.slice_bounds(bounds, len)? else {
      // No slice can run after an unconditional exit. Keep the original
      // sequence type available to the rest of a call chain.
      return Ok(input);
    };
    let (begin, end) = self.check_bounds(&bounds);
    let start = bounds.start;
    let source = match input {
      Input::Rows(rows) => return Ok(Input::Rows(self.window(rows, start, end))),
      Input::Value(source) => source,
    };
    let operation = match source.ty {
      Ty::Range => return Ok(Input::Value(self.range_slice(&source, len, start, end))),
      Ty::Str => Seq::SliceStr,
      Ty::Bytes | Ty::ByteArray => Seq::SliceBytes,
      Ty::MemoryView => Seq::SliceView,
      Ty::List(_) => Seq::SliceList,
      _ => unreachable!("checked sequence"),
    };
    Ok(Input::Value(self.value(
      source.ty,
      Op::Sequence(operation, vec![source.reg, begin, end]),
    )))
  }

  pub(super) fn update_slice(
    &mut self,
    source: Value,
    bounds: &SliceBounds,
    rhs: &Expr,
    span: Span,
  ) -> Result<Value> {
    let (expected, limit) = match &source.ty {
      Ty::List(_) => (Some(&source.ty), i32::MAX),
      Ty::ByteArray => (None, goo_runtime::MAX_SCALAR_BYTES as i32),
      ty => {
        return Err(span.error(format!(
          "slice assignment requires a list or bytearray, found {ty}"
        )));
      }
    };
    let len = self.op(Op::Length(source.reg));
    let bounds = self.slice_bounds(bounds, len)?;
    let value = self.expr(rhs, expected)?;
    let op = match (&source.ty, &value.ty) {
      (_, Ty::Never) => return Ok(value),
      (Ty::List(_), _) => Seq::SpliceList,
      (_, Ty::ByteArray | Ty::Bytes) => Seq::SpliceBytes,
      (_, Ty::MemoryView) => Seq::SpliceFromView,
      (_, ty) => {
        let error = rhs.span.error(format!(
          "bytearray slice assignment requires bytes, bytearray or memoryview, found {ty}"
        ));
        return Err(match ty {
          Ty::Str => error.help("Use `text.encode()` to insert UTF-8 bytes."),
          Ty::List(elem) | Ty::Set(elem, _) if matches!(**elem, Ty::I32 | Ty::Int) => {
            error.help("Use `bytearray(values)` to convert integer elements.")
          }
          Ty::Range => error.help("Use `bytearray(values)` to convert a range of byte values."),
          _ => error,
        });
      }
    };
    let Some(bounds) = bounds else {
      return Ok(Value::never());
    };
    let (begin, end) = self.check_bounds(&bounds);
    // Compare against the remaining space so no intermediate sum can
    // exceed i32, even when a long interval gets shorter.
    let removed = self.op(Op::Binary(Binary::Sub, end, begin));
    let retained = self.op(Op::Binary(Binary::Sub, len, removed));
    let max = self.op(Op::Int(limit));
    let available = self.op(Op::Binary(Binary::Sub, max, retained));
    let extra = self.op(Op::Length(value.reg));
    let too_long = self.op(Op::Binary(Binary::Gt, extra, available));
    self.emit(Inst::If(
      too_long,
      vec![Inst::Trap("slice assignment exceeds the size limit")],
      vec![],
    ));
    Ok(self.value(
      source.ty,
      Op::Sequence(op, vec![source.reg, begin, end, value.reg]),
    ))
  }

  pub(super) fn view(&mut self, source: Value, span: Span) -> Result<Value> {
    let readonly = match source.ty {
      Ty::Bytes => true,
      Ty::ByteArray => false,
      Ty::MemoryView => return Ok(source),
      _ => return Err(span.error("memoryview requires bytes, bytearray or another view")),
    };
    let flag = self.op(Op::Bool(readonly));
    Ok(self.value(
      Ty::MemoryView,
      Op::Sequence(Seq::View, vec![source.reg, flag]),
    ))
  }

  pub(super) fn freeze(&mut self, source: Value) -> Value {
    let op = match source.ty {
      Ty::ByteArray => Seq::Freeze,
      Ty::MemoryView => Seq::ViewBytes,
      _ => return source,
    };
    self.value(Ty::Bytes, Op::Sequence(op, vec![source.reg]))
  }

  pub(super) fn build_buffer(&mut self, source: Value, array: bool, span: Span) -> Result<Value> {
    let data = match &source.ty {
      Ty::Never => return Ok(source),
      Ty::Bytes => source,
      Ty::ByteArray if array => source,
      Ty::ByteArray | Ty::MemoryView => self.freeze(source),
      _ => self.primitive(Operation::ToBytes, source, None, span)?,
    };
    Ok(if array {
      self.value(Ty::ByteArray, Op::Sequence(Seq::Array, vec![data.reg]))
    } else {
      data
    })
  }
}
