use super::*;
use goo_runtime::IntegerBytes;

impl Builder<'_, '_> {
  // Both directions take the same order and sign arguments.
  fn byte_options(&mut self, args: &[Expr]) -> Result<(Reg, Reg)> {
    let order = match args.first() {
      Some(arg) => self.expr(arg, Some(&Ty::Str))?.reg,
      None => self.op(Op::Str("big".into())),
    };
    let signed = match args.get(1) {
      Some(arg) => self.expr(arg, Some(&Ty::Bool))?.reg,
      None => self.op(Op::Bool(false)),
    };
    Ok((order, signed))
  }

  pub(super) fn read_integer(&mut self, args: &[Expr], span: Span) -> Result<Value> {
    let count = args.len();
    if !crate::resolve::BuiltinMember::IntFromBytes.accepts(count) {
      return Err(span.error(format!(
        "`from_bytes` expects 1 to 3 arguments, got {count}"
      )));
    }
    let (input, rest) = args.split_first().unwrap();
    let data = self.sequence_input(input, None)?;
    let (order, signed) = self.byte_options(rest)?;
    let (op, reg) = match data {
      Input::Value(value) if !Self::octet_source(&value.ty) => match value.ty {
        Ty::Never => return Ok(value),
        Ty::Bytes | Ty::ByteArray => (IntegerBytes::Read, value.reg),
        Ty::MemoryView => (IntegerBytes::ReadView, value.reg),
        ty => {
          return Err(input.span.error(format!(
            "`from_bytes` requires a byte buffer or integer sequence, found {ty}"
          )));
        }
      },
      // The reader accepts a byte array directly. Check the selected
      // octets only after evaluating the order and sign arguments.
      data => (
        IntegerBytes::Read,
        self
          .collect_octets(data, "int::from_bytes", input.span)?
          .reg,
      ),
    };
    Ok(self.value(Ty::Int, Op::IntegerBytes(op, vec![reg, order, signed])))
  }

  pub(super) fn write_integer(
    &mut self,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let count = args.len() + usize::from(prefix.is_some());
    if !(1..=4).contains(&count) {
      return Err(span.error(format!(
        "`to_bytes` expects 1 to 4 arguments including the receiver, got {count}"
      )));
    }
    let (value, rest) = match prefix {
      Some(v) => (v, args),
      None => (self.expr(&args[0], None)?, &args[1..]),
    };
    let op = match value.ty {
      Ty::Never => return Ok(value),
      Ty::I32 => IntegerBytes::WriteI32,
      Ty::Int => IntegerBytes::WriteInt,
      _ => {
        return Err(span.error(format!(
          "`to_bytes` requires i32 or int, found {}",
          value.ty
        )));
      }
    };
    let (width, options) = match rest.split_first() {
      None => (self.op(Op::Int(1)), rest),
      Some((arg, options)) => (self.expr(arg, Some(&Ty::I32))?.reg, options),
    };
    let (order, signed) = self.byte_options(options)?;
    Ok(self.value(
      Ty::Bytes,
      Op::IntegerBytes(op, vec![value.reg, width, order, signed]),
    ))
  }
}
