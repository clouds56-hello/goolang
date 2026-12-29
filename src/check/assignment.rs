//! Goo updates rebind a local. Python writes affect the referenced object.
//! Save the receiver before evaluating the key and the right operand.

use super::*;

pub(super) enum Target<'a> {
  Local(Option<Binary>),
  Index(&'a Expr, Option<Binary>),
  Slice(&'a SliceBounds),
}

impl Builder<'_, '_> {
  pub(super) fn assign_access(
    &mut self,
    access: &Expr,
    op: Option<Binary>,
    rhs: &Expr,
    span: Span,
  ) -> Result<bool> {
    use ExprKind as E;
    let (base, local) = match &access.value {
      E::Index(base, index) => (base, Some(Target::Index(index, op))),
      E::Slice(base, bounds) => (base, Some(Target::Slice(bounds))),
      E::Field(base, _) | E::Axes(base, _) => (base, None),
      _ => unreachable!("the parser checks assignment targets"),
    };
    // Preserve contextual typing and mutability diagnostics for a Goo
    // collection. A local shadows an imported Python name.
    if let (Some(target), E::Var(name)) = (local, &base.value) {
      let through_receiver = match self.vars.get(name.local_key().as_ref()) {
        Some(var) => {
          var.value.ty.is_python()
            || matches!((&var.value.ty, &target), (Ty::Struct(owner, _) | Ty::Enum(owner, _), Target::Index(..))
            if self.env.protocol_method(owner, "setitem").is_some())
        }
        None => {
          self.env.scopes.python_name(name).is_some()
            || self.env.python.class_key(self.env.scopes, name).is_some()
            || self.spreads.contains_key(&name.value)
        }
      };
      if !through_receiver {
        if let Some(facts) = &mut self.generated.inspection
          && let Some(var) = self.vars.get(name.local_key().as_ref())
        {
          facts.access(access, base, &var.value.ty, self.generics);
        }
        return self.assign(name, target, rhs, span);
      }
    }

    let receiver = self.expr(base, None)?;
    if receiver.ty == Ty::Never {
      return Ok(true);
    }
    if matches!(access.value, E::Index(..) | E::Axes(..))
      && let Some(set) = self.env.operator(&receiver.ty, "setitem", span)?
    {
      let tuple;
      let index = match &access.value {
        E::Index(_, index) => index.as_ref(),
        E::Axes(_, axes) => {
          tuple = operators::tuple_key(axes, span)?;
          &tuple
        }
        _ => unreachable!(),
      };
      if op.is_some() {
        return Err(span.error("protocol `setitem` supports simple assignment only"));
      }
      return set.assign(self, &receiver, index, rhs);
    }
    if !receiver.ty.is_python() {
      let message = match access.value {
        E::Index(..) => "indexed assignment requires a variable or a Python object",
        E::Slice(..) => "slice assignment requires a variable or a Python object",
        E::Axes(..) => "a comma-separated subscript requires a Python object",
        _ => "field assignment requires a Python object",
      };
      return Err(base.span.error(format!("{message}, found {}", receiver.ty)));
    }
    if op.is_some() {
      return Err(
        access
          .span
          .error("Python object assignment only supports `=`"),
      );
    }
    let key = match &access.value {
      E::Field(_, name) => {
        if name.value.starts_with(|c: char| c.is_ascii_digit()) {
          return Err(name.span.error("a Python attribute needs a name"));
        }
        None
      }
      E::Index(_, index) => Some(self.python_argument(index)?),
      E::Slice(_, bounds) => Some(self.python_slice(bounds)?),
      E::Axes(_, axes) => Some(self.python_axes(axes, access.span)?),
      _ => unreachable!(),
    };
    if key.as_ref().is_some_and(|k| k.ty == Ty::Never) {
      return Ok(true);
    }
    let value = self.python_argument(rhs)?;
    if value.ty == Ty::Never {
      return Ok(true);
    }
    let write = match (key, &access.value) {
      (Some(key), _) => PythonOp::SetItem(receiver.reg, key, value),
      (None, E::Field(_, name)) => PythonOp::SetAttribute(receiver.reg, name.value.clone(), value),
      _ => unreachable!(),
    };
    self.value(Ty::NoneType, Op::Python(Box::new(write)));
    Ok(false)
  }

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
    if let Some(role) = op.operator_role()
      && let Some(add) = self.env.operator(&old.ty, role, span)?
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
