//! Constant forms of the binary conversion routines. Skipped branches
//! still check signatures without validating input-dependent ranges.

use super::*;
use goo_runtime::IntegerFormat;
use goo_runtime::translation::{ByteTranslation, byte_table};

impl Evaluator<'_> {
  fn bytes(&self, arg: &Expr, live: bool) -> Result<Vec<u8>> {
    match self.expression(arg, live, Some(&Ty::Bytes))? {
      Constant::Bytes(raw) => Ok(raw),
      value => Err(arg.span.error(format!(
        "expected bytes in constant, found {}",
        Ty::from(value.kind())
      ))),
    }
  }

  pub(super) fn byte_map(&self, args: &[Expr], live: bool, span: Span) -> Result<Constant> {
    let [from, to] = args else {
      return Err(span.error("binary `maketrans` expects two binary sequences"));
    };
    let from = self.bytes(from, live)?;
    let to = self.bytes(to, live)?;
    if !live {
      return Ok(Kind::Bytes.default_value());
    }
    let table = byte_table(from.into_iter(), to.into_iter())
      .map_err(|e| span.error(format!("{e} in constant")))?;
    Ok(Constant::Bytes(table.into()))
  }

  pub(super) fn translate_bytes(
    &self,
    prefix: Option<&Expr>,
    args: &[Expr],
    live: bool,
    span: Span,
  ) -> Result<Constant> {
    crate::primitives::check_text_arity(
      goo_runtime::TextMethod::Translate,
      args.len() + usize::from(prefix.is_some()),
      span,
    )?;
    let (source, args) = match prefix {
      Some(v) => (v, args),
      None => (&args[0], &args[1..]),
    };
    let data = self.bytes(source, live)?;
    let table = match self.expression(&args[0], live, None)? {
      Constant::Bytes(raw) => Some(raw),
      Constant::None => None,
      _ => {
        return Err(
          args[0]
            .span
            .error("expected bytes or None as a constant translation table"),
        );
      }
    };
    let delete = args.get(1).map(|arg| self.bytes(arg, live)).transpose()?;
    if !live {
      return Ok(Kind::Bytes.default_value());
    }
    let error = |e| span.error(format!("{e} in constant"));
    let mut map = ByteTranslation::new(table.as_deref()).map_err(error)?;
    if let Some(raw) = delete {
      map.delete(&raw);
    }
    let mut out = Vec::new();
    map.append(&mut out, &data).map_err(error)?;
    Ok(Constant::Bytes(out))
  }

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
    raw: Vec<u8>,
    mut inputs: impl Iterator<Item = &'a Expr>,
    live: bool,
    span: Span,
  ) -> Result<Constant> {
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
