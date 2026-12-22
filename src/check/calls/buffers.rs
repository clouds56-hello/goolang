//! Byte constructors share the checked row path with byte-array
//! extension. Keep compact inputs as traversals until the final write.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn buffer_call(&mut self, call: &Call<'_>, expected: Option<&Ty>) -> Result<Value> {
    let Call { name, span, .. } = *call;
    let array = name.value == "bytearray";
    let Some((source, rest)) = call.split() else {
      let empty = self.literal(Constant::Bytes(vec![]));
      return self.build_buffer(empty, array, span);
    };
    let arity_error = || span.error(format!("{} takes zero or one argument", name.value));
    if !rest.is_empty() && call.member.is_none() {
      return Err(arity_error());
    }
    let input = self.sequence_input(source, None)?;
    if let Input::Value(base) = &input
      && let Some(result) = self.member_call(base, call, expected)?
    {
      return Ok(result);
    }
    if !rest.is_empty() {
      return Err(arity_error());
    }
    match input {
      Input::Value(value) if !array && value.ty.is_python() => {
        Ok(self.python_convert(goo_runtime::Kind::Bytes, value.reg))
      }
      Input::Value(value) if value.ty == Ty::Str => Err(
        source
          .span
          .error(format!("invalid operand for {}, found str", name.value))
          .help("Use `text.encode()` to obtain UTF-8 bytes."),
      ),
      Input::Value(value) if !Self::octet_source(&value.ty) => {
        self.build_buffer(value, array, span)
      }
      input => self.collect_octets(input, &name.value, source.span),
    }
  }

  pub(super) fn octet_source(ty: &Ty) -> bool {
    matches!(
      ty,
      Ty::List(_) | Ty::Tuple(_) | Ty::Set(..) | Ty::Dict(..) | Ty::Range
    )
  }

  // Both emitters have a native conversion from a stored i32 list.
  // A direct traversal or an int list can fill fresh storage without
  // building an intermediate list of i32 values.
  pub(super) fn collect_octets(&mut self, input: Input, name: &str, span: Span) -> Result<Value> {
    let item = input.element(span)?;
    if !matches!(item, Ty::I32 | Ty::Int) {
      let error = span.error(format!("{name} requires integer elements, found {item}"));
      return Err(
        if matches!(&input, Input::Value(v) if matches!(v.ty, Ty::Dict(..))) {
          error.help("A dictionary yields its keys. Use `data.values()` for integer values.")
        } else {
          error
        },
      );
    }
    // int::from_bytes accepts the freshly built array directly.
    let array = name != "bytes";
    if let Input::Value(value) = &input
      && matches!(&value.ty, Ty::List(item) if **item == Ty::I32)
    {
      return Ok(if array {
        self.value(Ty::ByteArray, Op::ArrayFromList(value.reg))
      } else {
        self.value(Ty::Bytes, Op::BytesFromList(value.reg))
      });
    }
    let rows = self.prepare_rows(input, span)?;
    if rows.range().is_some() {
      // A range step is nonzero. Any selected window with more
      // than 256 distinct values must contain an invalid byte.
      let limit = self.op(Op::Int(256));
      let too_long = self.op(Op::Binary(Binary::Gt, rows.length, limit));
      self.emit(Inst::If(
        too_long,
        vec![Inst::Trap("range contains values outside the byte range")],
        vec![],
      ));
    }
    let empty = self.op(Op::Scalar(Constant::Bytes(vec![])));
    let data = self.value(Ty::ByteArray, Op::ArrayWithPrefix(empty, rows.length));
    self.push_rows(&data, rows, span)?;
    Ok(if array {
      data
    } else {
      self.value(Ty::Bytes, Op::FinishBytes(data.reg))
    })
  }

  pub(in crate::check) fn byte_operand(&mut self, expr: &Expr) -> Result<Value> {
    // Keep i32 as the default for literals and generic results. A
    // computed int is narrowed at the write, never at the index.
    let value = self.expr_at(expr, Hint::Octet, false)?;
    self.byte_word(value, expr.span)
  }

  // PushByte and Replace perform the final unsigned octet check.
  pub(super) fn byte_word(&mut self, value: Value, span: Span) -> Result<Value> {
    match value.ty {
      Ty::I32 | Ty::Never => Ok(value),
      Ty::Int => self.primitive(Operation::ToI32, value, None, span),
      ty => Err(span.error(format!("expected i32 or int for a byte, found {ty}"))),
    }
  }
}
