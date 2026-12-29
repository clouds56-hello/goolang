//! Scalar expressions in a tiled program. Device predicates stay in
//! the IR, including masks for a partial key tile.
use super::*;
use goo_runtime::Scalar;

impl Checker {
  pub(super) fn access(&self, expr: &Expr) -> Result<(String, Vec<String>)> {
    let (base, keys) = match &expr.value {
      ExprKind::Index(base, key) => (base.as_ref(), vec![key.as_ref()]),
      ExprKind::Axes(base, axes) => {
        let [Axis::Key(row), Axis::Key(col)] = &axes[..] else {
          return Err(expr.span.error("expected a two-dimensional scratch access"));
        };
        (base.as_ref(), vec![row, col])
      }
      _ => return Err(expr.span.error("expected an indexed scratch element")),
    };
    let name = ident(base)?;
    let Some(Binding::Scratch(slot)) = self.names.get(&name.value) else {
      return Err(base.span.error("access global tensors with `tile::copy`"));
    };
    let shape = &self.scratch[*slot].shape;
    if keys.len() != shape.len() {
      return Err(expr.span.error("index each scratch axis once"));
    }
    let mut indices = Vec::new();
    for (i, (key, dim)) in keys.iter().zip(shape).enumerate() {
      let id = ident(key)?;
      let Some(Binding::Lane(position, size)) = self.names.get(&id.value) else {
        return Err(key.span.error("expected a parallel loop index"));
      };
      // A vector can broadcast along either axis. A matrix uses the
      // lane's own indices in order, even for a square tile.
      if size != dim || (keys.len() == 2 && *position != i) {
        return Err(
          key
            .span
            .error("parallel axes must match the scratch extents in order"),
        );
      }
      indices.push(id.value.clone());
    }
    Ok((name.value.clone(), indices))
  }

  pub(super) fn bind_value(&mut self, pat: &Pattern, expr: &Expr) -> Result<Op> {
    let name = binding(pat)?;
    let (value, boolean) = self.value(expr)?;
    self.define(name, Binding::Scalar { boolean })?;
    Ok(Op::Bind {
      name: name.value.clone(),
      value,
    })
  }

  pub(super) fn number(&self, expr: &Expr) -> Result<Value> {
    let (value, boolean) = self.value(expr)?;
    if boolean {
      return Err(expr.span.error("expected a numeric tile value"));
    }
    Ok(value)
  }

  fn predicate(&self, expr: &Expr) -> Result<Value> {
    let (value, boolean) = self.value(expr)?;
    if !boolean {
      return Err(expr.span.error("expected a boolean tile condition"));
    }
    Ok(value)
  }

  fn value(&self, expr: &Expr) -> Result<(Value, bool)> {
    use ExprKind as E;
    let binary = |method, left: &Expr, right: &Expr, logic: bool| -> Result<Value> {
      let operand = |e| {
        if logic {
          self.predicate(e)
        } else {
          self.number(e)
        }
      };
      Ok(Value::Binary {
        method,
        lhs: Box::new(operand(left)?),
        rhs: Box::new(operand(right)?),
      })
    };
    let value = match &expr.value {
      E::Var(name) => {
        let boolean = match self.names.get(&name.value) {
          Some(Binding::Constant(n)) => return Ok((Value::Int { value: *n as i32 }, false)),
          Some(Binding::Dimension | Binding::Block(_) | Binding::Lane(..)) => false,
          Some(Binding::Scalar { boolean }) => *boolean,
          _ => {
            return Err(
              name
                .span
                .error(format!("unknown tile scalar `{}`", name.value)),
            );
          }
        };
        return Ok((
          Value::Var {
            name: name.value.clone(),
          },
          boolean,
        ));
      }
      E::Bool(value) => return Ok((Value::Bool { value: *value }, true)),
      E::Int(n) => Value::Int {
        value: i32::try_from(*n).map_err(|_| expr.span.error("expected a 32-bit index literal"))?,
      },
      E::Literal(Scalar::Float(bits)) => {
        let value = f64::from_bits(*bits) as f32;
        if !value.is_finite() {
          return Err(expr.span.error("expected a finite float32 literal"));
        }
        Value::Float { value }
      }
      E::Index(..) | E::Axes(..) => {
        let (name, indices) = self.access(expr)?;
        self.initialized(&name, expr.span)?;
        Value::Load { name, indices }
      }
      E::Unary(Unary::Neg, arg) => Value::Unary {
        method: "neg",
        arg: Box::new(self.number(arg)?),
      },
      E::Unary(Unary::Not, arg) => {
        return Ok((
          Value::Unary {
            method: "not",
            arg: Box::new(self.predicate(arg)?),
          },
          true,
        ));
      }
      E::Binary(op, a, b) => {
        use Binary::*;
        let method = match op {
          Add => "add",
          Sub => "sub",
          Mul => "mul",
          Div => "div",
          Eq => "eq",
          Ne => "ne",
          Lt => "lt",
          Le => "le",
          Gt => "gt",
          Ge => "ge",
          And => "and",
          Or => "or",
          _ => return Err(expr.span.error("unsupported tile operator")),
        };
        let value = binary(method, a, b, matches!(op, And | Or))?;
        return Ok((value, !matches!(op, Add | Sub | Mul | Div)));
      }
      E::If(conditions, yes, Some(no)) => {
        let error = || {
          expr
            .span
            .error("use a tile predicate with a scalar value in each branch")
        };
        let [Condition::Bool(test)] = &conditions[..] else {
          return Err(error());
        };
        let E::Block(no) = &no.value else {
          return Err(error());
        };
        if !yes.stmts.is_empty() || !no.stmts.is_empty() {
          return Err(error());
        }
        Value::Select {
          test: Box::new(self.predicate(test)?),
          yes: Box::new(self.number(yes.tail.as_ref().ok_or_else(error)?)?),
          no: Box::new(self.number(no.tail.as_ref().ok_or_else(error)?)?),
        }
      }
      E::Call(callee, args)
        if args.is_empty()
          && let E::Field(base, name) = &callee.value =>
      {
        let method = ["exp", "exp2", "log", "sqrt", "rsqrt", "abs", "tanh"]
          .into_iter()
          .find(|&s| s == name.value)
          .ok_or_else(|| name.span.error("unknown tile scalar method"))?;
        Value::Unary {
          method,
          arg: Box::new(self.number(base)?),
        }
      }
      _ if let Some((name, call)) = intrinsic(expr)
        && plain(&call) =>
      {
        match (name, call.positional) {
          ("max", [a, b]) => binary("max", a, b, false)?,
          ("min", [a, b]) => binary("min", a, b, false)?,
          ("infinity", []) => Value::Infinity,
          _ => return Err(expr.span.error("unknown tile scalar operation")),
        }
      }
      _ => return Err(expr.span.error("unsupported expression in a tile block")),
    };
    Ok((value, false))
  }
}
