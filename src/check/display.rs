//! Format from static types while they are still available. Both targets
//! run the same loops, field projections, union checks and ordering rules.

mod data;

use super::*;
use goo_runtime::{Text, TextMethod};

struct Parts {
  list: Reg,
  remaining: Reg,
  separator: &'static str,
}

impl Builder<'_, '_> {
  // Credit the first separator up front. Checking while collecting avoids
  // retaining an oversized rendering of many references to shared data.
  fn parts(&mut self, count: Reg, separator: &'static str) -> Parts {
    Parts {
      list: self
        .value(Ty::List(Box::new(Ty::Str)), Op::ListWithCapacity(count))
        .reg,
      remaining: self.op(Op::Int(
        (goo_runtime::MAX_SCALAR_BYTES + separator.len()) as i32,
      )),
      separator,
    }
  }

  fn push_part(&mut self, parts: &Parts, text: Reg) {
    let size = self.op(Op::Sequence(Sequence::Utf8Size, vec![text]));
    let left = self.op(Op::Binary(Binary::Sub, parts.remaining, size));
    let gap = self.op(Op::Int(parts.separator.len() as i32));
    let excessive = self.op(Op::Binary(Binary::Lt, left, gap));
    let message = if parts.separator.is_empty() {
      "formatted text exceeds the resource limit"
    } else {
      "collection display exceeds the resource limit"
    };
    self.emit(Inst::If(excessive, vec![Inst::Trap(message)], vec![]));
    self.emit(Inst::Set(
      parts.remaining,
      Op::Binary(Binary::Sub, left, gap),
    ));
    self.emit(Inst::Push(parts.list, text));
  }

  fn join_parts(&mut self, parts: Parts) -> Reg {
    let sep = self.op(Op::Str(parts.separator.into()));
    let op = Text::new(TextMethod::Join, true);
    self.op(Op::Text(op, vec![sep, parts.list]))
  }

  pub(super) fn interpolate(&mut self, fields: &[FormatPart]) -> Result<Value> {
    let count = self.op(Op::Int(fields.len() as i32));
    let parts = self.parts(count, "");
    let mut diverges = false;
    for field in fields {
      let value = self.expr(&field.value, None)?;
      if value.ty == Ty::Never {
        // A block may leave the surrounding function or loop. Check
        // subsequent expressions but never try to display a missing value.
        diverges = true;
        continue;
      }
      let format = primitives::field_format(field, value.ty.scalar())?;
      let mut text = if format.is_none() || field.conversion.is_some() {
        self.convert_display(value, primitives::field_conversion(field), field.value.span)?
      } else {
        value
      };
      if let Some(format) = format {
        text = self.value(Ty::Str, Op::Format(format, text.reg));
      }
      if !diverges {
        self.push_part(&parts, text.reg);
      }
    }
    if diverges {
      return Ok(Value::never());
    }
    Ok(Value {
      ty: Ty::Str,
      reg: self.join_parts(parts),
    })
  }

  pub(super) fn convert_display(
    &mut self,
    value: Value,
    op: Operation,
    span: Span,
  ) -> Result<Value> {
    if value.ty == Ty::Never {
      return Ok(value);
    }
    let text = self.render_value(value, op != Operation::ToStr, span)?;
    if op == Operation::EscapeAscii {
      self.primitive(op, text, None, span)
    } else {
      Ok(text)
    }
  }

  pub(super) fn render_value(&mut self, v: Value, nested: bool, span: Span) -> Result<Value> {
    Ok(match &v.ty {
      ty if ty.widens_exception_to(&Ty::EXCEPTION) => {
        let error = self.widen_exception(&v, &Ty::EXCEPTION);
        self.value(Ty::Str, Op::ExceptionMessage(error.reg))
      }
      ty if ty.is_python() && nested => {
        self.value(Ty::Str, Op::Python(Box::new(PythonOp::Repr(v.reg))))
      }
      ty if ty.is_python() => self.python_convert(goo_runtime::Kind::Str, v.reg),
      Ty::Str if nested => self.primitive(Operation::Repr, v, None, span)?,
      Ty::Str => v,
      Ty::I32 => self.value(Ty::Str, Op::IntToStr(v.reg)),
      Ty::NoneType => self.value(Ty::Str, Op::Str("None".into())),
      Ty::Int | Ty::Float | Ty::Complex | Ty::Bytes => {
        self.primitive(Operation::ToStr, v, None, span)?
      }
      Ty::Bool => self.text_choice(v.reg, "true", "false"),
      Ty::Range => self.value(Ty::Str, Op::Sequence(Sequence::RangeText, vec![v.reg])),
      Ty::ByteArray | Ty::MemoryView => {
        let prefix = if v.ty == Ty::ByteArray {
          "bytearray("
        } else {
          "memoryview("
        };
        let bytes = self.freeze(v);
        let text = self.primitive(Operation::ToStr, bytes, None, span)?;
        self.surround(prefix, text.reg, ")")
      }
      Ty::List(_) | Ty::Set(..) | Ty::Dict(..) => self.render_collection(v, span)?,
      Ty::Struct(..) | Ty::Enum(..) => {
        self.derived_call(generated::Derived::Display, v.ty, vec![v.reg], span)?
      }
      Ty::Tuple(fields) => {
        let n = self.op(Op::Int(fields.len() as i32));
        let parts = self.parts(n, ", ");
        for (i, ty) in fields.iter().enumerate() {
          let field = self.value(ty.clone(), Op::Field(v.reg, i as u32));
          let text = self.render_value(field, true, span)?;
          self.push_part(&parts, text.reg);
        }
        let body = self.join_parts(parts);
        self.surround("(", body, if fields.len() == 1 { ",)" } else { ")" })
      }
      Ty::Union(members) => {
        let tag = self.op(Op::Field(v.reg, 0));
        let result = self.new_reg();
        let mut arms = Vec::with_capacity(members.len());
        for ty in members {
          let (body, _) = self.region(|b| {
            let member = b.value(ty.clone(), Op::Field(v.reg, 1));
            let text = b.render_value(member, nested, span)?;
            b.emit(Inst::Set(result, Op::Copy(text.reg)));
            Ok(())
          })?;
          arms.push(body);
        }
        let code = self.display_arms(tag, 0, &mut arms);
        self.code.extend(code);
        Value {
          reg: result,
          ty: Ty::Str,
        }
      }
      _ => {
        return Err(
          span
            .error(format!("cannot display {}", v.ty))
            .help("Select a scalar field or use a match to format each case."),
        );
      }
    })
  }

  // A checked union always selects one arm. Independent comparisons
  // would give SSA a spurious path with no definition for the text.
  // Split large unions in half to keep nesting logarithmic.
  fn display_arms(&mut self, tag: Reg, start: usize, arms: &mut [Code]) -> Code {
    match arms {
      [] => vec![Inst::Trap("invalid union tag")],
      [body] => std::mem::take(body),
      _ => {
        let (left, right) = arms.split_at_mut(arms.len() / 2);
        let split = start + left.len();
        let mid = self.new_reg();
        let before = self.new_reg();
        let yes = self.display_arms(tag, start, left);
        let no = self.display_arms(tag, split, right);
        vec![
          Inst::Set(mid, Op::Int(split as i32)),
          Inst::Set(before, Op::Binary(Binary::Lt, tag, mid)),
          Inst::If(before, yes, no),
        ]
      }
    }
  }

  fn render_collection(&mut self, value: Value, span: Span) -> Result<Value> {
    let rows = match value.ty {
      Ty::List(_) => value.clone(),
      _ => self.entries(&value, span)?,
    };
    let (elem, len) = self.sequence(&rows, span)?;
    let parts = self.parts(len, ", ");
    self.for_elements(&rows, elem, len, |b, row| {
      let text = if let Ty::Dict(key, val) = &value.ty {
        let k = b.value((**key).clone(), Op::Field(row.reg, 0));
        let v = b.value((**val).clone(), Op::Field(row.reg, 1));
        let left = b.render_value(k, true, span)?;
        let right = b.render_value(v, true, span)?;
        let colon = b.op(Op::Str(": ".into()));
        let start = b.op(Op::Concat(left.reg, colon));
        b.op(Op::Concat(start, right.reg))
      } else {
        b.render_value(row, true, span)?.reg
      };
      b.push_part(&parts, text);
      Ok(())
    })?;
    let body = self.join_parts(parts);
    Ok(match value.ty {
      Ty::List(_) => self.surround("[", body, "]"),
      Ty::Dict(..) => self.surround("{", body, "}"),
      Ty::Set(_, frozen) => {
        let one = self.op(Op::Int(1));
        let single = self.op(Op::Binary(Binary::Eq, len, one));
        let comma = self.text_choice(single, ",", "");
        let body = self.op(Op::Concat(body, comma.reg));
        let (open, close, empty) = if frozen {
          ("frozenset({", "})", "frozenset()")
        } else {
          ("{", "}", "set()")
        };
        let result = self.surround(open, body, close);
        let zero = self.op(Op::Int(0));
        let is_empty = self.op(Op::Binary(Binary::Eq, len, zero));
        self.emit(Inst::If(
          is_empty,
          vec![Inst::Set(result.reg, Op::Str(empty.into()))],
          vec![],
        ));
        result
      }
      _ => unreachable!(),
    })
  }

  fn surround(&mut self, left: &str, body: Reg, right: &str) -> Value {
    let start = self.op(Op::Str(left.into()));
    let end = self.op(Op::Str(right.into()));
    let prefix = self.op(Op::Concat(start, body));
    self.value(Ty::Str, Op::Concat(prefix, end))
  }

  fn text_choice(&mut self, cond: Reg, yes: &str, no: &str) -> Value {
    let reg = self.new_reg();
    self.emit(Inst::If(
      cond,
      vec![Inst::Set(reg, Op::Str(yes.into()))],
      vec![Inst::Set(reg, Op::Str(no.into()))],
    ));
    Value { reg, ty: Ty::Str }
  }
}
