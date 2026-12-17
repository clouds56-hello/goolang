//! Type-check text and buffer methods once. Both emitters consume the
//! same evaluated operands, size checks and split limits.

use super::*;
use goo_runtime::{MAX_SCALAR_BYTES, MAX_SPLIT_PARTS, Text, TextMethod, TextPattern, TextSource};

mod translation;

pub(super) fn source(ty: &Ty) -> Option<TextSource> {
  match ty {
    Ty::Str => Some(TextSource::Str),
    Ty::Bytes | Ty::ByteArray => Some(TextSource::Bytes),
    Ty::MemoryView => Some(TextSource::View),
    _ => None,
  }
}

pub(super) fn binary(ty: &Ty) -> bool {
  matches!(ty, Ty::Bytes | Ty::ByteArray | Ty::MemoryView)
}

pub(super) fn result_type(method: TextMethod, source: &Ty) -> Option<Ty> {
  use TextMethod::*;
  let field = match source {
    Ty::Str | Ty::Bytes | Ty::ByteArray => source.clone(),
    Ty::MemoryView => Ty::Bytes,
    Ty::Never if method.takes_width() || method == Translate => Ty::Never,
    _ => return None,
  };
  Some(match method {
    StartsWith | EndsWith => Ty::Bool,
    Find | RFind | Index | RIndex | Count => Ty::I32,
    Split | RSplit | SplitLines => Ty::list(field),
    Partition | RPartition => Ty::tuple(vec![field; 3]),
    Replace | RemovePrefix | RemoveSuffix | Strip | LStrip | RStrip | Join | LJust | RJust
    | Center | ZFill | ExpandTabs | Translate => field,
  })
}

impl Builder<'_, '_> {
  pub(super) fn text_method(
    &mut self,
    method: TextMethod,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    use TextMethod::*;
    let name = method.name();
    let count = args.len() + usize::from(prefix.is_some());
    primitives::check_text_arity(method, count, span)?;
    let (receiver, args) = match prefix {
      Some(v) => (v, args),
      None => (self.expr(&args[0], None)?, &args[1..]),
    };
    let ty = result_type(method, &receiver.ty).ok_or_else(|| {
      span.error(format!(
        "`{name}` requires text or a binary sequence, found {}",
        receiver.ty
      ))
    })?;
    if method == Translate {
      return self.translate(receiver, args, ty, span);
    }
    let receiver = if receiver.ty == Ty::MemoryView && !method.search() {
      self.freeze(receiver)
    } else {
      receiver
    };
    let unicode = receiver.ty == Ty::Str;
    let mut op = Text::new(method, unicode);
    if method.takes_width() {
      return self.width_method(op, receiver.reg, args, ty);
    }
    if method == Join {
      return self.join_text(op, receiver, &args[0]);
    }
    if matches!(method, Split | RSplit) {
      return self.split_text(op, receiver.reg, args, ty);
    }
    if method.search() {
      if receiver.ty == Ty::MemoryView {
        op.source = TextSource::View;
      }
      let pattern = self.search_pattern(&mut op, &args[0])?;
      let mut operands = vec![receiver.reg, pattern];
      for (arg, default) in args[1..].iter().zip([0, i32::MAX]) {
        let bound = self
          .search_bound(arg)?
          .unwrap_or_else(|| self.op(Op::Int(default)));
        operands.push(bound);
      }
      // Unit contributes no alternatives. Still evaluate both bounds.
      return Ok(if op.pattern == TextPattern::Tuple(0) {
        self.value(ty, Op::Bool(false))
      } else {
        self.value(ty, Op::Text(op, operands))
      });
    }
    let mut operands = vec![receiver.reg];
    for (i, arg) in args.iter().enumerate() {
      let reg = match method {
        SplitLines => self.expr(arg, Some(&Ty::Bool))?.reg,
        Replace if i == 2 => self.expr(arg, Some(&Ty::I32))?.reg,
        _ => self.text_argument(arg, unicode, false)?,
      };
      operands.push(reg);
    }
    if method == Replace {
      self.check_replacement(unicode, &operands)?;
    }
    Ok(self.value(ty, Op::Text(op, operands)))
  }

  fn width_method(&mut self, op: Text, receiver: Reg, args: &[Expr], ty: Ty) -> Result<Value> {
    let width = match args.first() {
      Some(arg) => self.expr(arg, Some(&Ty::I32))?,
      None => self.value(Ty::I32, Op::Int(primitives::DEFAULT_TAB_SIZE)),
    };
    let mut operands = vec![receiver, width.reg];
    if let Some(arg) = args.get(1) {
      let fill = self.expr(arg, None)?;
      let fill = match &fill.ty {
        Ty::Never => return Ok(fill),
        Ty::Str if op.unicode() || ty == Ty::Never => fill,
        t if binary(t) && !op.unicode() => self.freeze(fill),
        t => {
          let expected = match ty {
            Ty::Str => "str",
            Ty::Never => "str or a binary sequence",
            _ => "bytes, bytearray or memoryview",
          };
          return Err(
            arg
              .span
              .error(format!("expected {expected} as fill, found {t}")),
          );
        }
      };
      operands.push(fill.reg);
    }
    if width.ty == Ty::Never || ty == Ty::Never {
      return Ok(Value::never());
    }
    Ok(self.value(ty, Op::Text(op, operands)))
  }

  fn search_pattern(&mut self, op: &mut Text, arg: &Expr) -> Result<Reg> {
    use TextPattern as P;
    let value = self.expr(arg, None)?;
    let octets = !op.unicode() && op.method.accepts_octet();
    let compatible = |ty: &Ty| {
      if op.unicode() {
        *ty == Ty::Str
      } else {
        binary(ty)
      }
    };
    let expected = if op.unicode() {
      "str"
    } else {
      "bytes, bytearray or memoryview"
    };
    match &value.ty {
      Ty::I32 if octets => op.pattern = P::I32,
      Ty::Int if octets => op.pattern = P::Int,
      Ty::Unit if op.method.affix() => op.pattern = P::Tuple(0),
      Ty::Tuple(fields) if op.method.affix() => {
        for (i, ty) in fields.iter().enumerate() {
          if *ty != Ty::Never && !compatible(ty) {
            let span = match &arg.value {
              ExprKind::Tuple(items) => items[i].span,
              _ => arg.span,
            };
            return Err(span.error(format!(
              "`{}` candidate {} expected {expected}, found {ty}",
              op.method.name(),
              i + 1
            )));
          }
        }
        if fields.contains(&Ty::MemoryView) {
          // Retain the original tuple. Wasm needs to know which slots
          // carry view descriptors, even when the tuple came from a host.
          op.pattern = P::Mixed;
          let flags = fields
            .iter()
            .map(|ty| u8::from(*ty == Ty::MemoryView))
            .collect();
          let views = self.op(Op::Scalar(Constant::Bytes(flags)));
          return Ok(self.op(Op::Pack(vec![value.reg, views])));
        }
        op.pattern = P::Tuple(fields.len() as u16);
      }
      Ty::MemoryView if !op.unicode() => op.pattern = P::View,
      Ty::Never => (),
      ty if compatible(ty) => (),
      ty => {
        let err = arg.span.error(format!("expected {expected}, found {ty}"));
        return Err(if octets {
          err.help("A single byte can also be an i32 or int in 0..=255.")
        } else if op.method.affix() {
          err.help("Use one sequence or a tuple of compatible sequences.")
        } else {
          err
        });
      }
    }
    Ok(value.reg)
  }

  pub(super) fn search_bound(&mut self, arg: &Expr) -> Result<Option<Reg>> {
    let bound = self.expr(arg, None)?;
    match bound.ty {
      Ty::I32 | Ty::Never => Ok(Some(bound.reg)),
      Ty::NoneType => Ok(None),
      ty => Err(arg.span.error(format!("expected i32 or None, found {ty}"))),
    }
  }

  fn text_argument(&mut self, arg: &Expr, unicode: bool, allow_none: bool) -> Result<Reg> {
    let value = self.expr(arg, None)?;
    if allow_none && value.ty == Ty::NoneType {
      return Ok(value.reg);
    }
    if unicode && value.ty == Ty::Str {
      return Ok(value.reg);
    }
    if !unicode && binary(&value.ty) {
      return Ok(self.freeze(value).reg);
    }
    let expected = if unicode {
      "str"
    } else {
      "bytes, bytearray or memoryview"
    };
    Err(
      arg
        .span
        .error(format!("expected {expected}, found {}", value.ty)),
    )
  }

  fn text_size(&mut self, unicode: bool, reg: Reg) -> Reg {
    if unicode {
      self.op(Op::Sequence(Sequence::Utf8Size, vec![reg]))
    } else {
      self.op(Op::Length(reg))
    }
  }

  fn check_replacement(&mut self, unicode: bool, args: &[Reg]) -> Result<()> {
    let (input, old, new) = (args[0], args[1], args[2]);
    let before = self.text_size(unicode, old);
    let after = self.text_size(unicode, new);
    let grows = self.op(Op::Binary(Binary::Gt, after, before));
    // Count only when replacement can grow. Divide the available space
    // by the per-match cost so that even huge products cannot wrap i32.
    let (check, ()) = self.region(|b| {
      let space = b.op(Op::Int(MAX_SCALAR_BYTES as i32));
      let size = b.text_size(unicode, input);
      let left = b.op(Op::Binary(Binary::Sub, space, size));
      let cost = b.op(Op::Binary(Binary::Sub, after, before));
      let limit = b.op(Op::Binary(Binary::Div, left, cost));
      let (count, ()) = b.region(|b| {
        let op = Text::new(TextMethod::Count, unicode);
        let matches = b.op(Op::Text(op, vec![input, old]));
        let too_many = b.op(Op::Binary(Binary::Gt, matches, limit));
        b.emit(Inst::If(
          too_many,
          vec![Inst::Trap("replacement exceeds the resource limit")],
          vec![],
        ));
        Ok(())
      })?;
      if let Some(&n) = args.get(3) {
        // A small enough cap proves the result fits without a search.
        let zero = b.op(Op::Int(0));
        let unlimited = b.op(Op::Binary(Binary::Lt, n, zero));
        let large = b.op(Op::Binary(Binary::Gt, n, limit));
        let needs_count = b.op(Op::Binary(Binary::BitOr, unlimited, large));
        b.emit(Inst::If(needs_count, count, vec![]));
      } else {
        b.code.extend(count);
      }
      Ok(())
    })?;
    self.emit(Inst::If(grows, check, vec![]));
    Ok(())
  }

  fn split_text(&mut self, op: Text, receiver: Reg, args: &[Expr], ty: Ty) -> Result<Value> {
    let separator = match args.first() {
      None => self.op(Op::Unit),
      Some(arg) => self.text_argument(arg, op.unicode(), true)?,
    };
    // Ask for at most one excess field. That extra field distinguishes
    // overflow from an input with exactly the allowed number of fields.
    let cap = self.op(Op::Int(MAX_SPLIT_PARTS as i32));
    let cuts = if let Some(arg) = args.get(1) {
      let n = self.expr(arg, Some(&Ty::I32))?.reg;
      let cuts = self.op(Op::Copy(n));
      let zero = self.op(Op::Int(0));
      for (op, bound) in [(Binary::Lt, zero), (Binary::Gt, cap)] {
        let out = self.op(Op::Binary(op, n, bound));
        self.emit(Inst::If(out, vec![Inst::Set(cuts, Op::Copy(cap))], vec![]));
      }
      cuts
    } else {
      cap
    };
    let result = self.value(ty, Op::Text(op, vec![receiver, separator, cuts]));
    let fields = self.op(Op::Length(result.reg));
    let excessive = self.op(Op::Binary(Binary::Gt, fields, cap));
    self.emit(Inst::If(
      excessive,
      vec![Inst::Trap("split exceeds the field limit")],
      vec![],
    ));
    Ok(result)
  }

  fn join_text(&mut self, op: Text, separator: Value, arg: &Expr) -> Result<Value> {
    let empty = matches!(&arg.value, ExprKind::List(xs) if xs.is_empty());
    let hint = if op.unicode() {
      Some(Ty::list(Ty::Str))
    } else {
      empty.then(|| Ty::list(Ty::Bytes))
    };
    let list = self.expr(arg, hint.as_ref())?;
    let elem = match &list.ty {
      Ty::List(elem) if op.unicode() || binary(elem) => *elem.clone(),
      _ => {
        return Err(arg.span.error(format!(
          "binary `join` expects a list of bytes, bytearray or memoryview, found {}",
          list.ty
        )));
      }
    };
    let count = self.op(Op::Length(list.reg));
    let copies = (elem == Ty::MemoryView).then(|| self.op(Op::ListWithCapacity(count)));
    let space = self.op(Op::Int(MAX_SCALAR_BYTES as i32));
    let width = self.text_size(op.unicode(), separator.reg);
    let gap = self.op(Op::Int(0));
    self.for_elements(&list, elem, count, |b, item| {
      let size = b.text_size(op.unicode(), item.reg);
      for cost in [gap, size] {
        let excessive = b.op(Op::Binary(Binary::Gt, cost, space));
        b.emit(Inst::If(
          excessive,
          vec![Inst::Trap("join exceeds the resource limit")],
          vec![],
        ));
        b.emit(Inst::Set(space, Op::Binary(Binary::Sub, space, cost)));
      }
      b.emit(Inst::Set(gap, Op::Copy(width)));
      if let Some(parts) = copies {
        let bytes = b.freeze(item);
        b.emit(Inst::Push(parts, bytes.reg));
      }
      Ok(())
    })?;
    Ok(self.value(
      separator.ty,
      Op::Text(op, vec![separator.reg, copies.unwrap_or(list.reg)]),
    ))
  }
}
