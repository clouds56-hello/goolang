use super::*;
use goo_runtime::{Hex, HexOutput, TextSource};

impl Builder<'_, '_> {
  pub(super) fn hex_parse(
    &mut self,
    result: Ty,
    args: &[Expr],
    prefix: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    arity(span, args.len() + usize::from(prefix.is_some()), 1)?;
    let input = prefix.unwrap_or_else(|| &args[0]);
    if result == Ty::Float {
      let data = self.expr(input, Some(&Ty::Str))?;
      if data.ty == Ty::Never {
        return Ok(data);
      }
      return self.primitive(Operation::FloatFromHex, data, None, span);
    }
    let data = self.expr(input, None)?;
    if data.ty == Ty::Never {
      return Ok(data);
    }
    let source = text::source(&data.ty).ok_or_else(|| {
      input.span.error(format!(
        "`fromhex` requires str, bytes, bytearray or memoryview, found {}",
        data.ty
      ))
    })?;
    let output = match result {
      Ty::Bytes => HexOutput::Bytes,
      Ty::ByteArray => HexOutput::ByteArray,
      _ => unreachable!(),
    };
    Ok(self.value(result, Op::Hex(Hex { source, output }, vec![data.reg])))
  }

  pub(super) fn hex_format(
    &mut self,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let count = args.len() + usize::from(prefix.is_some());
    if !(1..=3).contains(&count) {
      return Err(span.error(format!(
        "`hex` expects 1 to 3 arguments including the receiver, got {count}"
      )));
    }
    let (data, args) = match prefix {
      Some(value) => (value, args),
      None => (self.expr(&args[0], None)?, &args[1..]),
    };
    if data.ty == Ty::Never {
      return Ok(data);
    }
    if matches!(data.ty, Ty::I32 | Ty::Int | Ty::Float) {
      if !args.is_empty() {
        return Err(span.error("numeric `hex` takes no separator or group size"));
      }
      return self.primitive(Operation::Hex, data, None, span);
    }
    let source = text::source(&data.ty)
      .filter(|s| *s != TextSource::Str)
      .ok_or_else(|| {
        span.error(format!(
          "`hex` requires i32, int, float, bytes, bytearray or memoryview, found {}",
          data.ty
        ))
      })?;
    let mut operands = vec![data.reg];
    if let Some(sep) = args.first() {
      let value = self.expr(sep, None)?;
      if !matches!(value.ty, Ty::Str | Ty::Bytes | Ty::Never) {
        return Err(sep.span.error(format!(
          "hex separator must be str or bytes, found {}",
          value.ty
        )));
      }
      operands.push(value.reg);
      operands.push(match args.get(1) {
        Some(group) => self.expr(group, Some(&Ty::I32))?.reg,
        None => self.op(Op::Int(1)),
      });
    }
    let op = Hex {
      source,
      output: HexOutput::Text,
    };
    Ok(self.value(Ty::Str, Op::Hex(op, operands)))
  }
}
