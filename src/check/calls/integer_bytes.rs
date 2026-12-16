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

  pub(super) fn read_integer(
    &mut self,
    args: &[Expr],
    prefix: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    let count = args.len() + usize::from(prefix.is_some());
    if !crate::resolve::BuiltinMember::IntFromBytes.accepts(count) {
      return Err(span.error(format!(
        "`from_bytes` expects 1 to 3 arguments, got {count}"
      )));
    }
    let (input, rest) = prefix
      .map(|arg| (arg, args))
      .or_else(|| args.split_first())
      .unwrap();
    let empty = matches!(&input.value, ExprKind::List(items) if items.is_empty());
    let hint = empty.then(|| Ty::list(Ty::I32));
    let data = self.expr(input, hint.as_ref())?;
    let (order, signed) = self.byte_options(rest)?;
    let (op, reg) = match &data.ty {
      Ty::Never => return Ok(data),
      Ty::Bytes | Ty::ByteArray => (IntegerBytes::Read, data.reg),
      Ty::MemoryView => (IntegerBytes::ReadView, data.reg),
      Ty::List(_) | Ty::Set(..) | Ty::Range => (
        IntegerBytes::Read,
        self.build_buffer(data, false, input.span)?.reg,
      ),
      _ => {
        return Err(input.span.error(format!(
          "`from_bytes` requires a byte buffer or integer sequence, found {}",
          data.ty
        )));
      }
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
