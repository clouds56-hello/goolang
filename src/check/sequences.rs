use super::*;
use goo_runtime::Sequence as Seq;
use traversal::Input;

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
    let zero = self.op(Op::Int(0));
    let start = start
      .map(|e| self.expr(e, Some(&Ty::I32)).map(|v| v.reg))
      .transpose()?;
    let begin = start.unwrap_or(zero);
    let end = if let Some(e) = end {
      self.expr(e, Some(&Ty::I32))?.reg
    } else {
      len
    };
    // Python normally clips slice bounds. Check them before the host
    // operation so both targets enforce the same interval.
    for (lo, hi) in [(zero, begin), (begin, end), (end, len)] {
      if lo != hi {
        let reversed = self.op(Op::Binary(Binary::Gt, lo, hi));
        self.emit(Inst::If(
          reversed,
          vec![Inst::Trap("invalid slice bounds")],
          vec![],
        ));
      }
    }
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

  pub(super) fn replace_byte(
    &mut self,
    source: Value,
    index: &Expr,
    rhs: &Expr,
    span: Span,
  ) -> Result<Value> {
    if source.ty != Ty::ByteArray {
      return Err(span.error(format!(
        "indexed assignment requires a bytearray, found {}",
        source.ty
      )));
    }
    let index = self.expr(index, Some(&Ty::I32))?;
    let value = self.expr(rhs, Some(&Ty::I32))?;
    Ok(self.value(
      Ty::ByteArray,
      Op::Sequence(Seq::Replace, vec![source.reg, index.reg, value.reg]),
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
