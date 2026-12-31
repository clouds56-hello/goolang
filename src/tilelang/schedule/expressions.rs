//! Validate whole-row transfers, one-lane accesses and scalar arithmetic.
use super::*;
use goo_runtime::Scalar;

impl Builder {
  pub(super) fn value(&mut self, op: impl FnOnce(usize) -> Op) -> usize {
    let id = self.values;
    self.values += 1;
    self.body.push(op(id));
    id
  }

  // With the grid bound to rows and each loop bound to columns, these
  // three forms establish bounds and unique ownership of every store.
  pub(super) fn access(&mut self, expr: &Expr) -> Result<usize> {
    let buffer = match &expr.value {
      ExprKind::Index(base, lane) => match self.lookup(base)? {
        Local::Buffer(slot)
          if self.memory.buffers[slot].space == Space::Output
            && self.output == Some(Shape::Rows)
            && !self.in_loop =>
        {
          self.index(lane, Index::Row, "current row index")?;
          slot
        }
        Local::Buffer(slot) if self.in_loop && self.memory.buffers[slot].space != Space::Output => {
          self.index(lane, Index::Column, "current parallel index")?;
          if slot < self.inputs.len() {
            self.input(slot, Shape::Vector, expr.span)?;
          }
          slot
        }
        _ => {
          return Err(expr.span.error(
            "expected a vector or scratch access inside `tile::parallel`, or `out[row]` outside it",
          ));
        }
      },
      ExprKind::Axes(base, axes) if self.in_loop => {
        let [Axis::Key(row), Axis::Key(col)] = &axes[..] else {
          return Err(
            expr
              .span
              .error("expected a matrix access `tensor[row, column]`"),
          );
        };
        self.index(row, Index::Row, "current row index")?;
        self.index(col, Index::Column, "current parallel index")?;
        self.matrix_buffer(base)?
      }
      _ => {
        return Err(
          expr
            .span
            .error("access a matrix inside `tile::parallel` with `tensor[row, column]`"),
        );
      }
    };
    Ok(buffer)
  }

  fn matrix_buffer(&mut self, base: &Expr) -> Result<usize> {
    match self.lookup(base)? {
      Local::Buffer(slot)
        if self.memory.buffers[slot].space == Space::Output
          && self.output == Some(Shape::Matrix) =>
      {
        Ok(slot)
      }
      Local::Buffer(slot) if slot < self.inputs.len() => {
        self.input(slot, Shape::Matrix, base.span)?;
        Ok(slot)
      }
      _ => Err(base.span.error("expected a matrix buffer")),
    }
  }

  fn region(&mut self, expr: &Expr) -> Result<Spanned<Region>> {
    let error = || {
      expr
        .span
        .error("expected a complete row `tensor[row, ..]`, vector or scratch buffer")
    };
    let (slot, offsets) = if let ExprKind::Axes(base, axes) = &expr.value {
      let [Axis::Key(row), Axis::Slice(slice)] = &axes[..] else {
        return Err(error());
      };
      if slice.start.is_some() || slice.end_expr().is_some() {
        return Err(error());
      }
      self.index(row, Index::Row, "current row index")?;
      (
        self.matrix_buffer(base)?,
        vec![self.row_axis.clone().map(Origin::Block), None],
      )
    } else {
      match self.lookup(expr)? {
        Local::Buffer(slot) if slot < self.inputs.len() => {
          self.input(slot, Shape::Vector, expr.span)?;
          (slot, vec![None])
        }
        Local::Buffer(slot) if self.memory.buffers[slot].space != Space::Output => (slot, vec![]),
        _ => return Err(error()),
      }
    };
    Ok(expr.span.at(Region {
      name: self.memory.buffers[slot].name.clone(),
      offsets,
    }))
  }

  pub(super) fn copy(&mut self, expr: &Expr) -> Result<()> {
    let error = || {
      expr
        .span
        .error("expected `tile::copy(source, destination)`")
    };
    let Some(("copy", call)) = intrinsic(expr) else {
      return Err(error());
    };
    let [source, dest] = call.positional else {
      return Err(error());
    };
    if !plain(&call) {
      return Err(error());
    }
    let from = self.region(source)?;
    let to = self.region(dest)?;
    if from.value.name == to.value.name {
      return Err(dest.span.error("copy requires distinct buffers"));
    }
    let call = self.memory.call(Contract::COPY, [from, to], expr.span)?;
    self.body.push(Op::Call { call, id: None });
    Ok(())
  }

  pub(super) fn expr(&mut self, expr: &Expr) -> Result<usize> {
    use ExprKind as E;
    let id = match &expr.value {
      E::Var(_) => match self.lookup(expr)? {
        Local::Value(value) => value,
        Local::Scalar(slot) => self.value(|id| Op::Scalar { id, slot }),
        Local::LaunchConstant => return Err(expr.span.error("a row kernel uses tile constants for `threads`")),
        Local::Index(index) => self.value(|id| Op::Index { id, index }),
        Local::Buffer(_) => return Err(expr.span.error("index a buffer or pass it to a tile reduction")),
      },
      E::Index(..) | E::Axes(..) => {
        let slot = self.access(expr)?;
        let from = self.memory.buffers[slot].name.clone();
        self.memory.access(&from, Access::Read, expr.span)?;
        self.value(|id| Op::Load { id, from })
      }
      E::Literal(Scalar::Float(bits)) => {
        let value = f64::from_bits(*bits) as f32;
        if !value.is_finite() {
          return Err(expr.span.error("tile literal is outside the finite float32 range"));
        }
        self.value(|id| Op::Literal { id, value })
      }
      E::Int(n) => self.value(|id| Op::Literal { id, value: *n as f32 }),
      E::Unary(Unary::Neg, arg) => {
        let input = self.expr(arg)?;
        self.value(|id| Op::Unary { id, method: "neg", input })
      }
      E::Binary(op, a, b) => {
        let method = match op {
          Binary::Add => "add",
          Binary::Sub => "sub",
          Binary::Mul => "mul",
          Binary::Div => "div",
          _ => return Err(expr.span.error("unsupported tile operator, expected +, -, * or /")),
        };
        let lhs = self.expr(a)?;
        let rhs = self.expr(b)?;
        self.value(|id| Op::Binary { id, method, lhs, rhs })
      }
      E::Call(callee, args) if args.is_empty() && let E::Field(base, name) = &callee.value => {
        let method = ["exp", "log", "sqrt", "rsqrt", "abs", "tanh"].into_iter()
          .find(|&s| s == name.value)
          .ok_or_else(|| name.span.error(format!("unknown tile scalar operation `{}`", name.value)))?;
        let input = self.expr(base)?;
        self.value(|id| Op::Unary { id, method, input })
      }
      _ if let Some((name, call)) = intrinsic(expr) => {
        self.reduction(name, call, expr.span)?
      }
      _ => return Err(expr.span.error("unsupported expression in a tile kernel")
        .help("Use scalar arithmetic, indexed loads or a tile intrinsic. Keep Python calls on the host.")),
    };
    self.memory.facts.typed(expr.span, "f32");
    Ok(id)
  }

  fn reduction(&mut self, name: &str, call: CallSite<'_>, span: Span) -> Result<usize> {
    let Some(contract) = Contract::fold(name) else {
      return Err(span.error(format!("unknown scalar operation `tile::{name}`")));
    };
    if self.in_loop {
      return Err(span.error("reduce the completed buffer outside `tile::parallel`"));
    }
    let error = || span.error("a tile reduction takes one initialized scratch buffer");
    let [arg] = call.positional else {
      return Err(error());
    };
    if !plain(&call) {
      return Err(error());
    }
    let Local::Buffer(slot) = self.lookup(arg)? else {
      return Err(error());
    };
    let buf = &self.memory.buffers[slot];
    if !matches!(buf.space, Space::Shared | Space::Fragment) {
      return Err(error());
    }
    let args = [arg.span.at(Region::whole(&buf.name))];
    let call = self.memory.call(contract, args, span)?;
    Ok(self.value(|id| Op::Call { id: Some(id), call }))
  }
}
