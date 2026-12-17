use super::*;
use goo_runtime::Sequence as Seq;
use traversal::Input;

struct Bounds {
  // An omitted start lets a traversal keep its existing offset.
  start: Option<Reg>,
  end: Reg,
  len: Reg,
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

  fn slice_bounds(
    &mut self,
    start: Option<&Expr>,
    end: Option<&Expr>,
    len: Reg,
  ) -> Result<Option<Bounds>> {
    let mut bound = |e| self.expr(e, Some(&Ty::I32));
    let start = start.map(&mut bound).transpose()?;
    let end = end.map(bound).transpose()?;
    if start.iter().chain(&end).any(|v| v.ty == Ty::Never) {
      return Ok(None);
    }
    Ok(Some(Bounds {
      start: start.map(|v| v.reg),
      end: end.map_or(len, |v| v.reg),
      len,
    }))
  }

  // Both targets use strict half-open intervals. The write checks its
  // bounds after evaluating the replacement, so keep this step separate.
  fn check_bounds(&mut self, bounds: &Bounds) -> Reg {
    let zero = self.op(Op::Int(0));
    let begin = bounds.start.unwrap_or(zero);
    for (lo, hi) in [(zero, begin), (begin, bounds.end), (bounds.end, bounds.len)] {
      if lo != hi {
        let reversed = self.op(Op::Binary(Binary::Gt, lo, hi));
        self.emit(Inst::If(
          reversed,
          vec![Inst::Trap("invalid slice bounds")],
          vec![],
        ));
      }
    }
    begin
  }

  pub(super) fn slice(
    &mut self,
    base: &Expr,
    start: Option<&Expr>,
    end: Option<&Expr>,
    elem: Option<&Ty>,
    span: Span,
  ) -> Result<Input> {
    let input = self.input(base, elem)?;
    let len = match &input {
      Input::Rows(rows) => rows.length,
      Input::Value(source) if source.ty.sequence_element().is_some() => {
        self.sequence(source, base.span)?.1
      }
      Input::Value(source) => return Err(span.error(format!("cannot slice {}", source.ty))),
    };
    let Some(bounds) = self.slice_bounds(start, end, len)? else {
      // No slice can run after an unconditional exit. Keep the original
      // sequence type available to the rest of a call chain.
      return Ok(input);
    };
    let begin = self.check_bounds(&bounds);
    let Bounds { start, end, .. } = bounds;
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
    start: Option<&Expr>,
    end: Option<&Expr>,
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
    let bounds = self.slice_bounds(start, end, len)?;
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
    let begin = self.check_bounds(&bounds);
    // Compare against the remaining space so no intermediate sum can
    // exceed i32, even when a long interval gets shorter.
    let removed = self.op(Op::Binary(Binary::Sub, bounds.end, begin));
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
      Op::Sequence(op, vec![source.reg, begin, bounds.end, value.reg]),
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
    let bytes = match &source.ty {
      Ty::Bytes => source,
      Ty::ByteArray | Ty::MemoryView => self.freeze(source),
      Ty::List(_) | Ty::Range | Ty::Set(..) => {
        if source.ty == Ty::Range {
          // A nonzero step produces distinct values. At most 256 can be
          // bytes. Reject impossible inputs before materializing a list.
          let len = self.op(Op::Length(source.reg));
          let limit = self.op(Op::Int(256));
          let too_long = self.op(Op::Binary(Binary::Gt, len, limit));
          self.emit(Inst::If(
            too_long,
            vec![Inst::Trap("range contains values outside the byte range")],
            vec![],
          ));
        }
        let xs = self.collect_list(source, span)?;
        let Ty::List(elem) = xs.ty.clone() else {
          unreachable!()
        };
        let items = match *elem {
          Ty::I32 => xs.reg,
          Ty::Int => {
            let len = self.op(Op::Length(xs.reg));
            let dest = self.op(Op::ListWithCapacity(len));
            self.for_elements(&xs, Ty::Int, len, |b, x| {
              let byte = b.primitive(Operation::ToI32, x, None, span)?;
              b.emit(Inst::Push(dest, byte.reg));
              Ok(())
            })?;
            dest
          }
          _ => return Err(span.error("bytes requires integer elements")),
        };
        self.value(Ty::Bytes, Op::BytesFromList(items))
      }
      _ => self.primitive(Operation::ToBytes, source, None, span)?,
    };
    Ok(if array {
      self.value(Ty::ByteArray, Op::Sequence(Seq::Array, vec![bytes.reg]))
    } else {
      bytes
    })
  }
}
