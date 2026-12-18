//! Append the visible rows of a traversal to a fresh list or byte array.
//! Large compact sources must pass the size check before collection.

use super::*;
use related::ItemContext;
use traversal::Rows;

impl Builder<'_, '_> {
  pub(super) fn extend_call(
    &mut self,
    first: &Expr,
    resolved: Option<Input>,
    other: &Expr,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let mut saved = None;
    let prefix = match resolved {
      Some(value) => value,
      None => self.extension_prefix(first, other, expected, &mut saved)?,
    };
    let list_item = match &prefix {
      Input::Rows(rows) => Some(&rows.elem),
      Input::Value(value) => match &value.ty {
        Ty::List(item) => Some(item.as_ref()),
        Ty::ByteArray => None,
        Ty::Never => {
          if saved.is_none() {
            self.input(other, None)?;
          }
          return Ok(Value::never());
        }
        ty => {
          return Err(
            first
              .span
              .error(format!("extend requires a list or bytearray, found {ty}")),
          );
        }
      },
    };
    let input = match saved {
      Some((code, input)) => {
        self.code.extend(code);
        input
      }
      None => self.sequence_input(other, list_item)?,
    };
    let elem = input.element(other.span)?;
    if *elem == Ty::Never {
      return Ok(Value::never());
    }
    match list_item {
      Some(item) if item != elem => {
        return Err(other.span.error(format!(
          "extend expects elements of type {item}, found {elem}"
        )));
      }
      None if !matches!(elem, Ty::I32 | Ty::Int) => {
        let error = other.span.error(format!(
          "bytearray extension requires i32 or int elements, found {elem}"
        ));
        return Err(if matches!(&input, Input::Value(v) if v.ty == Ty::Str) {
          error.help("Use `text.encode()` to append UTF-8 bytes.")
        } else {
          error
        });
      }
      _ => {}
    }
    self.extend_rows(prefix, input, span)
  }

  fn extension_prefix(
    &mut self,
    first: &Expr,
    other: &Expr,
    expected: Option<&Ty>,
    saved: &mut Option<(Code, Input)>,
  ) -> Result<Input> {
    let item = match related::Preview::new(self).receiver(first) {
      Some(Ty::Bytes) => return self.expr(first, Some(&Ty::ByteArray)).map(Input::Value),
      Some(Ty::List(item)) => *item,
      _ => return self.input(first, None),
    };
    let hint = if let Some(elem) = context::iterable_element(expected, false) {
      Some(elem.clone())
    } else {
      match related::Preview::new(self).item_context(item, other, true) {
        ItemContext::Independent => None,
        ItemContext::Element(ty) => Some(ty),
        ItemContext::ResolveArgument(item) => {
          // An overloaded call can supply a missing element type. Check
          // it once, saving both its code and any uncollected rows.
          let (code, input) = self.region(|b| b.input(other, Some(&item)))?;
          let elem = input.element(other.span)?.clone();
          *saved = Some((code, input));
          (elem != Ty::Never).then_some(elem)
        }
      }
    };
    match hint {
      Some(elem) => self.contextual_input(first, &Ty::list(elem)),
      None => self.input(first, None),
    }
  }

  // List consumers can provide a known item type. A byte consumer
  // accepts either integer width and can default a missing one.
  pub(super) fn sequence_input(&mut self, expr: &Expr, list_item: Option<&Ty>) -> Result<Input> {
    let shape = related::Preview::new(self).receiver(expr);
    let item = match list_item {
      Some(item) => item,
      // Integer sources of either width keep their type. Supply i32
      // only when the source has no element of its own.
      None
        if matches!(
          &shape,
          Some(Ty::List(t) | Ty::Set(t, _) | Ty::Dict(t, _)) if **t == Ty::Never
        ) =>
      {
        &Ty::I32
      }
      _ => return self.input(expr, None),
    };
    match shape {
      Some(Ty::List(_)) => self.contextual_input(expr, &Ty::list(item.clone())),
      Some(Ty::Tuple(_)) => self.input(expr, Some(item)),
      Some(Ty::Set(..) | Ty::Dict(..)) => self.key_input(expr, Some(item)),
      _ => self.input(expr, None),
    }
  }

  fn extend_rows(&mut self, prefix: Input, input: Input, span: Span) -> Result<Value> {
    // Two compatible materialized inputs can use a bulk copy. Keep
    // the direct view operation so it still checks its backing range.
    if let (Input::Value(left), Input::Value(right)) = (&prefix, &input)
      && (left.ty == right.ty || left.ty == Ty::ByteArray && text::binary(&right.ty))
    {
      let len = self.op(Op::Length(left.reg));
      let extra = self.op(Op::Length(right.reg));
      self.extension_size(len, extra, left.ty == Ty::ByteArray);
      return self.binary(Binary::Add, left.clone(), right.clone(), span);
    }
    let rows = self.prepare_rows(input, span)?;
    let dest = match prefix {
      Input::Value(value) => {
        let len = self.op(Op::Length(value.reg));
        self.extension_size(len, rows.length, value.ty == Ty::ByteArray);
        self.copy_prefix(value, rows.length)
      }
      Input::Rows(left) => {
        // A direct traversal is logically a list. Reserve just the
        // combined storage, even for a large range on the left.
        self.extension_size(left.length, rows.length, false);
        let cap = self.op(Op::Binary(Binary::Add, left.length, rows.length));
        let list = self.value(Ty::list(left.elem.clone()), Op::ListWithCapacity(cap));
        self.push_rows(&list, left, span)?;
        list
      }
    };
    self.push_rows(&dest, rows, span)?;
    Ok(dest)
  }

  pub(super) fn push_rows(&mut self, dest: &Value, rows: Rows, span: Span) -> Result<()> {
    self.for_rows(rows, |b, row| {
      let value = row.into_value(b);
      let item = if dest.ty == Ty::ByteArray {
        b.byte_word(value, span)?
      } else {
        value
      };
      b.push_item(dest, item.reg);
      Ok(())
    })
  }

  pub(super) fn extension_size(&mut self, len: Reg, extra: Reg, array: bool) {
    let (max, message) = if array {
      (
        goo_runtime::MAX_SCALAR_BYTES as i32,
        "extended bytearray exceeds the size limit",
      )
    } else {
      (
        list_ops::MAX_LIST_EXPANSION,
        "extended list exceeds the element limit",
      )
    };
    self.check_growth(len, extra, max, message);
  }

  pub(super) fn check_growth(&mut self, len: Reg, extra: Reg, max: i32, message: &'static str) {
    // A negative remaining size rejects an oversized prefix even if
    // the suffix is empty. Adding the lengths directly could overflow.
    let max = self.op(Op::Int(max));
    let space = self.op(Op::Binary(Binary::Sub, max, len));
    let too_long = self.op(Op::Binary(Binary::Gt, extra, space));
    self.emit(Inst::If(too_long, vec![Inst::Trap(message)], vec![]));
  }
}
