//! Reassignment replaces one local. Snapshot the original value before
//! evaluating the index or right operand, either of which can rebind it.

use super::*;

pub(super) enum Target<'a> {
  Local(Option<Binary>),
  Index(&'a Expr, Option<Binary>),
  Slice(&'a SliceBounds),
}

impl Builder<'_, '_> {
  pub(super) fn assign(
    &mut self,
    name: &Ident,
    target: Target<'_>,
    rhs: &Expr,
    span: Span,
  ) -> Result<bool> {
    let Some(var) = self.vars.get(name.local_key().as_ref()).cloned() else {
      return Err(name.span.error(format!("unknown local `{}`", name.value)));
    };
    if !matches!(target, Target::Local(_)) && var.value.ty == Ty::Bytes {
      let kind = if matches!(target, Target::Slice(..)) {
        "slice"
      } else {
        "indexed"
      };
      return Err(
        name
          .span
          .error(format!("{kind} assignment requires a bytearray, found bytes"))
          .help(format!(
            "For a literal use `let mut {}: bytearray = b\"...\";`. For an existing value use `bytearray(value)`.",
            name.value
          )),
      );
    }
    if !var.mutable {
      return Err(
        name
          .span
          .error(format!("cannot assign to immutable `{}`", name.value))
          .help("Declare a mutable local with `let mut`."),
      );
    }
    let value = match target {
      Target::Local(None) => self.expr(rhs, Some(&var.value.ty))?,
      Target::Local(Some(op)) => {
        let original = self.read(name)?;
        self.compound(original, op, rhs, span)?
      }
      Target::Index(index, op) => {
        let source = self.read(name)?;
        self.update_index(source, index, op, rhs, span)?
      }
      Target::Slice(bounds) => {
        let source = self.read(name)?;
        self.update_slice(source, bounds, rhs, span)?
      }
    };
    if value.ty == Ty::Never {
      return Ok(true);
    }
    self.emit(Inst::Set(var.value.reg, Op::Copy(value.reg)));
    Ok(false)
  }

  fn compound(&mut self, old: Value, op: Binary, rhs: &Expr, span: Span) -> Result<Value> {
    if op == Binary::Add
      && let Some(add) = self.env.operator(&old.ty, "add", span)?
    {
      let result = add.call(self, &old, rhs)?;
      return self.coerce(result, Some(&old.ty), span);
    }
    let operand_start = self.code.len();
    let operand = match (op, &old.ty) {
      (Binary::Add, Ty::List(_)) | (Binary::BitOr, Ty::Dict(..)) => {
        self.expr(rhs, Some(&old.ty))?
      }
      (Binary::BitOr | Binary::BitAnd | Binary::BitXor | Binary::Sub, Ty::Set(..)) => {
        self.set_operand(rhs, &old.ty)?
      }
      _ => self.expr(rhs, None)?,
    };
    if operand.ty == Ty::Never {
      return Ok(operand);
    }
    let target = old.ty.clone();
    let value = if op == Binary::Mul
      && matches!(old.ty, Ty::Tuple(_))
      && matches!(operand.ty, Ty::I32 | Ty::Int)
    {
      self.repeat_tuple(old, rhs, Some((operand_start, operand.reg)))?
    } else {
      self.binary(op, old, operand, span)?
    };
    self.coerce(value, Some(&target), span).map_err(|err| {
      match (op, target) {
        (Binary::Add, Ty::Tuple(_)) => err.help(
          "Adding tuples changes the number of fields. Bind the result to a new variable.",
        ),
        (Binary::Mul, Ty::Tuple(_)) => err.help(
          "Repeating a tuple changes its width. Bind the result to a new variable.",
        ),
        (Binary::Pow, Ty::I32) => err.help(
          "A power always produces an `int`. Use an `int` destination or convert the result explicitly with `i32(base ** exponent)`.",
        ),
        (Binary::Shl | Binary::Shr, Ty::I32) => err.help(
          "An `int` shift count produces an `int` result. Use an `i32` count for a 32-bit shift.",
        ),
        _ => err,
      }
    })
  }

  pub(super) fn update_index(
    &mut self,
    source: Value,
    index: &Expr,
    op: Option<Binary>,
    rhs: &Expr,
    span: Span,
  ) -> Result<Value> {
    let (key_ty, elem): (&Ty, &Ty) = match &source.ty {
      Ty::ByteArray => (&Ty::I32, &Ty::I32),
      Ty::List(item) => (&Ty::I32, item),
      Ty::Dict(key, item) => (key, item),
      ty => {
        return Err(span.error(format!(
          "indexed assignment requires a bytearray, list or dictionary, found {ty}"
        )));
      }
    };
    let key = self.expr(index, Some(key_ty))?;
    let value = if let Some(op) = op {
      // Compound assignment needs the old element. Lookup can fail
      // before the right operand runs, even when that operand exits.
      let old = if matches!(source.ty, Ty::Dict(..)) {
        self.lookup(source.clone(), key.clone(), ReadMode::Required, index.span)?
      } else {
        self.element(&source, elem.clone(), key.reg)
      };
      self.compound(old, op, rhs, span)?
    } else if source.ty == Ty::ByteArray {
      self.byte_operand(rhs)?
    } else {
      self.expr(rhs, Some(elem))?
    };
    if key.ty == Ty::Never || value.ty == Ty::Never {
      return Ok(Value::never());
    }
    let replace = match source.ty {
      Ty::ByteArray => Sequence::Replace,
      Ty::List(_) => Sequence::ReplaceList,
      Ty::Dict(..) => return self.insert_entry(source, key.reg, value.reg, span),
      _ => unreachable!(),
    };
    Ok(self.value(
      source.ty,
      Op::Sequence(replace, vec![source.reg, key.reg, value.reg]),
    ))
  }
}
