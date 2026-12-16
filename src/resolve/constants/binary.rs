//! Constant forms of the binary conversion routines. Skipped branches
//! still check signatures without validating input-dependent ranges.

use super::*;
use goo_runtime::IntegerFormat;

impl Evaluator<'_> {
  pub(super) fn hex_parse(&self, args: &[Expr], live: bool, span: Span) -> Result<Constant> {
    let [arg] = args else {
      return Err(span.error("`fromhex` expects one argument"));
    };
    let input = match self.expression(arg, live, None)? {
      Constant::Bytes(raw) => raw,
      Constant::Str(s) => s.into_bytes(),
      _ => {
        return Err(
          arg
            .span
            .error("`fromhex` requires str or bytes in a constant"),
        );
      }
    };
    let result = if live {
      goo_runtime::hex::decode(&input).map_err(|e| span.error(format!("{e} in constant")))?
    } else {
      Vec::new()
    };
    Ok(Constant::Bytes(result))
  }

  pub(super) fn hex_format<'a>(
    &self,
    mut inputs: impl Iterator<Item = &'a Expr>,
    live: bool,
    span: Span,
  ) -> Result<Constant> {
    let Some(input) = inputs.next() else {
      return Err(span.error("`hex` requires bytes in a constant"));
    };
    let Constant::Bytes(raw) = self.expression(input, live, None)? else {
      return Err(input.span.error("`hex` requires bytes in a constant"));
    };
    let separator = if let Some(arg) = inputs.next() {
      Some(match self.expression(arg, live, None)? {
        Constant::Bytes(raw) => raw,
        Constant::Str(s) => s.into_bytes(),
        _ => return Err(arg.span.error("hex separator must be str or bytes")),
      })
    } else {
      None
    };
    let group = if let Some(arg) = inputs.next() {
      let Constant::I32(group) = self.expression(arg, live, Some(&Ty::I32))? else {
        return Err(arg.span.error("hex group size must be i32"));
      };
      group
    } else {
      1
    };
    if inputs.next().is_some() {
      return Err(span.error("`hex` takes at most 3 arguments including the receiver"));
    }
    let result = if live {
      goo_runtime::hex::encode(&raw, separator.as_deref(), group)
        .map_err(|e| span.error(format!("{e} in constant")))?
    } else {
      String::new()
    };
    Ok(Constant::Str(result))
  }

  fn byte_options<'a>(
    &self,
    mut args: impl Iterator<Item = &'a Expr>,
    live: bool,
    span: Span,
  ) -> Result<Option<IntegerFormat>> {
    let order = if let Some(arg) = args.next() {
      let Constant::Str(s) = self.expression(arg, live, Some(&Ty::Str))? else {
        return Err(arg.span.error("byte order must be str"));
      };
      s
    } else {
      "big".into()
    };
    let signed = if let Some(arg) = args.next() {
      let Constant::Bool(b) = self.expression(arg, live, Some(&Ty::Bool))? else {
        return Err(arg.span.error("signed flag must be bool"));
      };
      b
    } else {
      false
    };
    if args.next().is_some() {
      return Err(span.error("too many arguments for integer byte conversion"));
    }
    if !live {
      return Ok(None);
    }
    IntegerFormat::new(order.as_bytes(), signed)
      .map(Some)
      .map_err(|e| span.error(format!("{e} in constant")))
  }

  pub(super) fn read_integer(&self, args: &[Expr], live: bool, span: Span) -> Result<Constant> {
    if !BuiltinMember::IntFromBytes.accepts(args.len()) {
      return Err(span.error("`from_bytes` expects 1 to 3 arguments"));
    }
    let Constant::Bytes(raw) = self.expression(&args[0], live, None)? else {
      return Err(
        args[0]
          .span
          .error("`from_bytes` requires bytes in a constant"),
      );
    };
    let Some(format) = self.byte_options(args[1..].iter(), live, span)? else {
      return Ok(Kind::Int.default_value());
    };
    format
      .decode(&raw)
      .map_err(|e| span.error(format!("{e} in constant")))
  }

  pub(super) fn write_integer<'a>(
    &self,
    mut args: impl Iterator<Item = &'a Expr>,
    live: bool,
    span: Span,
  ) -> Result<Constant> {
    let Some(arg) = args.next() else {
      return Err(span.error("`to_bytes` requires an integer"));
    };
    let value = self.expression(arg, live, None)?;
    if !value.kind().integer() {
      return Err(arg.span.error("`to_bytes` requires i32 or int"));
    }
    let length = if let Some(arg) = args.next() {
      let Constant::I32(n) = self.expression(arg, live, Some(&Ty::I32))? else {
        return Err(arg.span.error("byte count must be i32"));
      };
      n
    } else {
      1
    };
    let Some(format) = self.byte_options(args, live, span)? else {
      return Ok(Kind::Bytes.default_value());
    };
    format
      .encode(&value, length)
      .map(Constant::Bytes)
      .map_err(|e| span.error(format!("{e} in constant")))
  }
}
