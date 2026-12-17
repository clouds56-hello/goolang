//! A text table is an ordinary dictionary. Binary tables have one
//! output per octet, regardless of the type of the input buffers.

use super::*;
use crate::resolve::BuiltinMember;

impl Builder<'_, '_> {
  pub(in crate::check) fn make_translation(
    &mut self,
    method: BuiltinMember<'_>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let text = matches!(method, BuiltinMember::TextMap);
    if !method.accepts(args.len()) {
      return Err(span.error(if text {
        "`str::maketrans` expects a dictionary or two strings and an optional deletion string"
      } else {
        "binary `maketrans` expects two binary sequences"
      }));
    }
    if let [mapping] = args {
      return self.text_mapping(mapping, span);
    }
    let mut operands = Vec::new();
    let mut exits = false;
    for arg in args {
      let value = if text {
        self.expr(arg, Some(&Ty::Str))?
      } else {
        self.translation_buffer(arg, false)?
      };
      exits |= value.ty == Ty::Never;
      operands.push(value.reg);
    }
    if exits {
      return Ok(Value::never());
    }
    let op = if text {
      Sequence::TextMap
    } else {
      Sequence::ByteMap
    };
    Ok(self.value(method.result_template(), Op::Sequence(op, operands)))
  }

  // Convert each character key with the ordinary scalar check. Retain
  // the strings themselves, including expansions and empty replacements.
  fn text_mapping(&mut self, expr: &Expr, span: Span) -> Result<Value> {
    let mapping = self.expr(expr, Some(&Ty::dict(Ty::Str, Ty::Str)))?;
    if mapping.ty == Ty::Never {
      return Ok(mapping);
    }
    let rows = self.entries(&mapping, span)?;
    let (elem, len) = self.sequence(&rows, span)?;
    let pairs = self.op(Op::ListWithCapacity(len));
    self.for_elements(&rows, elem, len, |b, row| {
      let key = b.value(Ty::Str, Op::Field(row.reg, 0));
      let code = b.primitive(Operation::Ord, key, None, span)?;
      let replacement = b.op(Op::Field(row.reg, 1));
      let pair = b.op(Op::Pack(vec![code.reg, replacement]));
      b.emit(Inst::Push(pairs, pair));
      Ok(())
    })?;
    self.collect_table(BuiltinMember::TextMap.result_template(), pairs, span)
  }

  fn translation_buffer(&mut self, arg: &Expr, optional: bool) -> Result<Value> {
    let value = self.expr(arg, None)?;
    match value.ty {
      Ty::MemoryView => Ok(self.freeze(value)),
      Ty::ByteArray | Ty::Bytes | Ty::Never => Ok(value),
      Ty::NoneType if optional => Ok(value),
      _ => {
        let expected = if optional {
          "a binary table or None"
        } else {
          "a binary sequence"
        };
        Err(
          arg
            .span
            .error(format!("expected {expected}, found {}", value.ty)),
        )
      }
    }
  }

  pub(super) fn translate(
    &mut self,
    receiver: Value,
    args: &[Expr],
    ty: Ty,
    span: Span,
  ) -> Result<Value> {
    if ty == Ty::Never {
      for arg in args {
        self.expr(arg, None)?;
      }
      return Ok(receiver);
    }
    let mut op = Text::new(TextMethod::Translate, ty == Ty::Str);
    let mut operands = vec![receiver.reg];
    if ty == Ty::Str {
      let [arg] = args else {
        return Err(span.error("text `translate` expects one dictionary of type dict<i32, str>"));
      };
      let table = self.expr(arg, Some(&BuiltinMember::TextMap.result_template()))?;
      if table.ty == Ty::Never {
        return Ok(table);
      }
      operands.push(table.reg);
    } else {
      if receiver.ty == Ty::MemoryView {
        op.source = TextSource::View;
      }
      let mut exits = false;
      for (index, arg) in args.iter().enumerate() {
        let value = self.translation_buffer(arg, index == 0)?;
        exits |= value.ty == Ty::Never;
        operands.push(value.reg);
      }
      if exits {
        return Ok(Value::never());
      }
    }
    Ok(self.value(ty, Op::Text(op, operands)))
  }
}
