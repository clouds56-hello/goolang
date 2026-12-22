//! Resolve members before passing context to a collection update.
//! A single receiver preview distinguishes updates to dictionaries
//! and sets from updates to lists and byte arrays.

use super::*;
use traversal::Rows;

impl Builder<'_, '_> {
  pub(super) fn update_call(&mut self, call: &Call<'_>, expected: Option<&Ty>) -> Result<Value> {
    let Call { name, span, .. } = *call;
    let count = match name.value.as_str() {
      "with_byte" | "insert" => 3,
      _ => 2,
    };
    let Some((first, rest)) = call.split() else {
      return Err(span.error(format!("expected {count} arguments, found 0")));
    };
    let resolved = if call.member.is_some() {
      let input = if name.value == "add" {
        Input::Value(self.expr(first, None)?)
      } else {
        self.input(first, None)?
      };
      if let Input::Value(value) = &input
        && let Some(result) = self.member_call(value, call, expected)?
      {
        return Ok(result);
      }
      Some(input)
    } else {
      None
    };
    arity(span, 1 + rest.len(), count)?;
    if name.value == "extend" {
      self.extend_call(first, resolved, &rest[0], expected, span)
    } else {
      self.update_item(call, first, rest, resolved, expected)
    }
  }

  fn update_item(
    &mut self,
    call: &Call<'_>,
    first: &Expr,
    rest: &[Expr],
    resolved: Option<Input>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call { name, span, .. } = *call;
    let replace = name.value == "with_byte";
    let insert = name.value == "insert";
    let remove = name.value == "remove";
    let add = name.value == "add";
    // A bare pair of braces can construct a dictionary where the
    // operation requires one. Preview callback inputs before asking
    // the updated item to complete a genuinely missing component.
    let shape = if resolved.is_some() {
      None
    } else if (insert || remove) && empty_braces(first) {
      Some(Ty::dict(Ty::Never, Ty::Never))
    } else {
      related::Preview::new(self).receiver(first)
    };
    let keyed = |ty: &Ty| match ty {
      Ty::Dict(..) => insert || remove,
      Ty::Set(..) => remove,
      _ => false,
    };
    if add || shape.as_ref().is_some_and(keyed) {
      return self.keyed_update(call, resolved, shape, expected);
    }
    let mut item = Argument::new(&rest[rest.len() - 1]);
    let input = match resolved {
      Some(input) => input,
      None => self.update_receiver(first, &name.value, shape, &mut item, expected)?,
    };
    let value = match input {
      Input::Rows(rows) if remove => return self.remove_row(rows, item),
      Input::Rows(rows) if insert => {
        let pos = self.expr(&rest[0], Some(&Ty::I32))?;
        let extra = item.read(self, Some(&rows.elem))?;
        if pos.ty == Ty::Never || extra.ty == Ty::Never {
          // Only the type can reach a sibling branch. Do not collect
          // an unreachable traversal to recover its list type.
          let zero = self.op(Op::Int(0));
          return Ok(self.value(Ty::list(rows.elem), Op::ListWithCapacity(zero)));
        }
        return Ok(self.insert_row(rows, pos.reg, extra.reg));
      }
      other => self.materialize(other),
    };
    // An overload can hide its result until ordinary checking.
    if keyed(&value.ty) {
      return self.keyed_update(call, Some(Input::Value(value)), None, expected);
    }
    if value.ty == Ty::Never {
      if replace {
        self.expr(&rest[0], Some(&Ty::I32))?;
        self.byte_operand(item.expr)?;
      } else {
        if insert {
          // This could also be a dictionary key.
          self.expr(&rest[0], None)?;
        }
        item.read(self, None)?;
      }
      return Ok(value);
    }
    if remove {
      return self.remove_item(value, item, span);
    }
    if replace {
      if value.ty != Ty::ByteArray {
        return Err(first.span.error("with_byte requires a bytearray"));
      }
      return self.update_index(value, &rest[0], None, item.expr, span);
    }
    let position = if insert {
      if !matches!(value.ty, Ty::List(_) | Ty::ByteArray) {
        return Err(span.error(format!("cannot call `insert` on {}", value.ty)));
      }
      Some(self.expr(&rest[0], Some(&Ty::I32))?)
    } else {
      None
    };
    self.add_item(value, position, item, first.span)
  }

  fn update_receiver(
    &mut self,
    first: &Expr,
    method: &str,
    shape: Option<Ty>,
    item: &mut Argument<'_>,
    expected: Option<&Ty>,
  ) -> Result<Input> {
    match shape {
      Some(Ty::Bytes) => self.expr(first, Some(&Ty::ByteArray)).map(Input::Value),
      Some(Ty::List(elem)) if method != "with_byte" => {
        if let Some(elem) = context::iterable_element(expected, false) {
          let list = Ty::list(elem.clone());
          if !matches!(method, "insert" | "remove") {
            return self.expr(first, Some(&list)).map(Input::Value);
          }
          // Check the receiver before the argument even when its
          // elements have not been collected into a list.
          return match self.contextual_input(first, &list)? {
            Input::Value(v) => self.coerce(v, Some(&list), first.span).map(Input::Value),
            Input::Rows(rows) if rows.elem != *elem => Err(
              first
                .span
                .error(format!("expected {list}, found [{}]", rows.elem)),
            ),
            rows => Ok(rows),
          };
        }
        self.list_input(first, *elem, item)
      }
      _ if matches!(method, "insert" | "remove") => self.input(first, None),
      _ => self.expr(first, None).map(Input::Value),
    }
  }

  fn add_item(
    &mut self,
    value: Value,
    position: Option<Value>,
    item: Argument<'_>,
    span: Span,
  ) -> Result<Value> {
    let extra = match &value.ty {
      Ty::List(elem) => item.read(self, Some(elem))?,
      Ty::ByteArray => self.byte_operand(item.expr)?,
      ty => return Err(span.error(format!("append requires a list or bytearray, found {ty}"))),
    };
    if extra.ty == Ty::Never || position.as_ref().is_some_and(|pos| pos.ty == Ty::Never) {
      // No update will run. Keep its established result type for other
      // branches, e.g. if flag { [1n].append({ return; }) } else { [2] }.
      return Ok(value);
    }
    if let Some(pos) = position {
      return Ok(self.insert_item(value, pos.reg, extra.reg));
    }
    let one = self.op(Op::Int(1));
    let dest = self.copy_prefix(value, one);
    self.push_item(&dest, extra.reg);
    Ok(dest)
  }

  // Direct rows can be much longer than a list. Check the final size
  // before reserving any slots and visit each source row exactly once.
  fn insert_row(&mut self, rows: Rows, raw: Reg, item: Reg) -> Value {
    let len = rows.length;
    let zero = self.op(Op::Int(0));
    let one = self.op(Op::Int(1));
    self.extension_size(len, one, false);
    let pos = self.limit_position(raw, len, len, zero);
    let cap = self.op(Op::Binary(Binary::Add, len, one));
    let result = self.value(Ty::list(rows.elem.clone()), Op::ListWithCapacity(cap));
    let insert = |b: &mut Self, index| {
      let here = b.op(Op::Binary(Binary::Eq, pos, index));
      b.emit(Inst::If(here, vec![Inst::Push(result.reg, item)], vec![]));
    };
    insert(self, zero);
    self.for_window(rows, None, len, |b, row, next| {
      let value = row.register(b);
      b.emit(Inst::Push(result.reg, value));
      insert(b, next);
    });
    result
  }

  fn insert_item(&mut self, source: Value, raw: Reg, item: Reg) -> Value {
    let len = self.op(Op::Length(source.reg));
    let zero = self.op(Op::Int(0));
    let one = self.op(Op::Int(1));
    let pos = self.limit_position(raw, len, len, zero);
    let array = source.ty == Ty::ByteArray;
    self.extension_size(len, one, array);

    // Inserting at a boundary replaces an empty slice. Build a single
    // replacement element so both targets use the ordinary splice.
    let (op, single) = if array {
      let empty = self.op(Op::Scalar(Constant::Bytes(vec![])));
      (Sequence::SpliceBytes, Op::ArrayWithPrefix(empty, one))
    } else {
      (Sequence::SpliceList, Op::ListWithCapacity(one))
    };
    let single = self.value(source.ty.clone(), single);
    self.push_item(&single, item);
    self.value(
      source.ty,
      Op::Sequence(op, vec![source.reg, pos, pos, single.reg]),
    )
  }

  pub(super) fn copy_prefix(&mut self, value: Value, extra: Reg) -> Value {
    let op = match &value.ty {
      Ty::List(_) => Op::ListWithPrefix,
      Ty::ByteArray => Op::ArrayWithPrefix,
      _ => unreachable!("checked sequence prefix"),
    };
    self.value(value.ty, op(value.reg, extra))
  }

  pub(super) fn push_item(&mut self, dest: &Value, item: Reg) {
    let push = match &dest.ty {
      Ty::List(_) => Inst::Push,
      Ty::ByteArray => Inst::PushByte,
      _ => unreachable!("checked sequence prefix"),
    };
    self.emit(push(dest.reg, item));
  }
}
