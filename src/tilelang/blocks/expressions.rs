//! Scalar expressions in a tiled program. Device predicates stay in
//! the IR, including masks for a partial key tile.
use super::*;
use goo_runtime::Scalar;

impl Checker {
  pub(super) fn access(&mut self, expr: &Expr) -> Result<(String, Vec<String>)> {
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
    let shape = &self.memory.buffers[*slot].shape;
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
      self.memory.facts.typed(key.span, "i32");
      indices.push(id.value.clone());
    }
    Ok((name.value.clone(), indices))
  }

  pub(super) fn bind_value(&mut self, pat: &Pattern, expr: &Expr) -> Result<Op> {
    let name = binding(pat)?;
    let (value, kind) = self.value(expr)?;
    self.define(name, Binding::Scalar(kind))?;
    Ok(Op::Bind {
      name: name.value.clone(),
      ty: kind,
      value,
    })
  }

  pub(super) fn number(&mut self, expr: &Expr) -> Result<Value> {
    Ok(self.numeric(expr)?.0)
  }

  fn numeric(&mut self, expr: &Expr) -> Result<(Value, ScalarKind)> {
    let (value, kind) = self.value(expr)?;
    if kind == ScalarKind::Bool {
      return Err(expr.span.error("expected a numeric tile value"));
    }
    Ok((value, kind))
  }

  pub(super) fn index(&mut self, expr: &Expr) -> Result<Value> {
    let (value, kind) = self.value(expr)?;
    if kind != ScalarKind::Index {
      return Err(expr.span.error("expected an integer tile index"));
    }
    Ok(value)
  }

  fn predicate(&mut self, expr: &Expr) -> Result<Value> {
    let (value, kind) = self.value(expr)?;
    if kind != ScalarKind::Bool {
      return Err(expr.span.error("expected a boolean tile condition"));
    }
    Ok(value)
  }

  fn value(&mut self, expr: &Expr) -> Result<(Value, ScalarKind)> {
    let (value, kind) = self.expression(expr)?;
    self.memory.facts.typed(expr.span, kind.name());
    Ok((value, kind))
  }

  fn expression(&mut self, expr: &Expr) -> Result<(Value, ScalarKind)> {
    use ExprKind as E;
    use ScalarKind::{Bool, Float, Index};

    let binary = |method, lhs, rhs| Value::Binary {
      method,
      lhs: Box::new(lhs),
      rhs: Box::new(rhs),
    };
    let promote = |a, b| {
      if a == Index && b == Index {
        Index
      } else {
        Float
      }
    };
    let value = match &expr.value {
      E::Var(name) => {
        let kind = match self.names.get(&name.value) {
          Some(Binding::Constant(n)) => return Ok((Value::Int { value: *n as i32 }, Index)),
          Some(Binding::Dimension | Binding::Block(_) | Binding::Lane(..)) => Index,
          Some(Binding::Scalar(kind)) => *kind,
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
          kind,
        ));
      }
      E::Bool(value) => return Ok((Value::Bool { value: *value }, Bool)),
      E::Int(n) => {
        let value =
          i32::try_from(*n).map_err(|_| expr.span.error("expected a 32-bit index literal"))?;
        return Ok((Value::Int { value }, Index));
      }
      E::Literal(Scalar::Float(bits)) => {
        let value = f64::from_bits(*bits) as f32;
        if !value.is_finite() {
          return Err(expr.span.error("expected a finite float32 literal"));
        }
        Value::Float { value }
      }
      E::Index(..) | E::Axes(..) => {
        let (name, indices) = self.access(expr)?;
        self.memory.access(&name, Access::Read, expr.span)?;
        Value::Load { name, indices }
      }
      // As in the general checker, the smallest signed literal is
      // representable even though its positive magnitude is not.
      E::Unary(Unary::Neg, arg) if matches!(arg.value, E::Int(2147483648)) => {
        return Ok((Value::Int { value: i32::MIN }, Index));
      }
      E::Unary(Unary::Neg, arg) => {
        let (arg, kind) = self.numeric(arg)?;
        return Ok((
          Value::Unary {
            method: "neg",
            arg: Box::new(arg),
          },
          kind,
        ));
      }
      E::Unary(Unary::Not, arg) => {
        return Ok((
          Value::Unary {
            method: "not",
            arg: Box::new(self.predicate(arg)?),
          },
          Bool,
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
        if matches!(op, And | Or) {
          return Ok((binary(method, self.predicate(a)?, self.predicate(b)?), Bool));
        }
        let (lhs, left) = self.numeric(a)?;
        let (rhs, right) = self.numeric(b)?;
        let kind = match op {
          Add | Sub | Mul => promote(left, right),
          Div => Float,
          _ => Bool,
        };
        return Ok((binary(method, lhs, rhs), kind));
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
        let test = Box::new(self.predicate(test)?);
        let (yes, a) = self.numeric(yes.tail.as_ref().ok_or_else(error)?)?;
        let (no, b) = self.numeric(no.tail.as_ref().ok_or_else(error)?)?;
        let kind = promote(a, b);
        return Ok((
          Value::Select {
            index: kind == Index,
            test,
            yes: Box::new(yes),
            no: Box::new(no),
          },
          kind,
        ));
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
          ("min" | "max", [a, b]) => {
            let (lhs, left) = self.numeric(a)?;
            let (rhs, right) = self.numeric(b)?;
            let method = if name == "min" { "min" } else { "max" };
            return Ok((binary(method, lhs, rhs), promote(left, right)));
          }
          ("ceildiv" | "floordiv", [a, b]) => {
            let method = if name == "ceildiv" {
              "ceildiv"
            } else {
              "floordiv"
            };
            let size = Value::Int {
              value: self.fixed(b)? as i32,
            };
            return Ok((binary(method, self.index(a)?, size), Index));
          }
          ("infinity", []) => Value::Infinity,
          _ => return Err(expr.span.error("unknown tile scalar operation")),
        }
      }
      _ => return Err(expr.span.error("unsupported expression in a tile block")),
    };
    Ok((value, Float))
  }
}
