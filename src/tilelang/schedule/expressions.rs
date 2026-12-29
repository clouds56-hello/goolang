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

  fn read(&self, buffer: Buffer, span: Span) -> Result<()> {
    match buffer {
      Buffer::Output => Err(span.error("the output tensor is write-only")),
      Buffer::Scratch(_) if !self.initialized.contains(&buffer) => {
        Err(span.error("fill the scratch buffer before reading it"))
      }
      _ => Ok(()),
    }
  }

  pub(super) fn write(&mut self, buffer: Buffer, span: Span) -> Result<()> {
    if matches!(buffer, Buffer::Input(_)) {
      return Err(span.error("tile inputs are read-only"));
    }
    if !self.initialized.insert(buffer) && buffer == Buffer::Output {
      return Err(span.error("the output tensor must be written exactly once"));
    }
    Ok(())
  }

  // With the grid bound to rows and each loop bound to columns, these
  // three forms establish bounds and unique ownership of every store.
  pub(super) fn access(&mut self, expr: &Expr) -> Result<Buffer> {
    let buffer =
      match &expr.value {
        ExprKind::Index(base, lane) => match self.lookup(base)? {
          Local::Buffer(Buffer::Output) if self.output == Some(Shape::Rows) && !self.in_loop => {
            self.index(lane, Index::Row, "current row index")?;
            Buffer::Output
          }
          Local::Buffer(buffer) if self.in_loop && buffer != Buffer::Output => {
            self.index(lane, Index::Column, "current parallel index")?;
            if let Buffer::Input(slot) = buffer {
              self.input(slot, Shape::Vector, expr.span)?;
            }
            buffer
          }
          _ => return Err(expr.span.error(
            "expected a vector or scratch access inside `tile::parallel`, or `out[row]` outside it",
          )),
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

  fn matrix_buffer(&mut self, base: &Expr) -> Result<Buffer> {
    match self.lookup(base)? {
      Local::Buffer(Buffer::Output) if self.output == Some(Shape::Matrix) => Ok(Buffer::Output),
      Local::Buffer(Buffer::Input(slot)) => {
        self.input(slot, Shape::Matrix, base.span)?;
        Ok(Buffer::Input(slot))
      }
      _ => Err(base.span.error("expected a matrix buffer")),
    }
  }

  fn region(&mut self, expr: &Expr) -> Result<Buffer> {
    let error = || {
      expr
        .span
        .error("expected a complete row `tensor[row, ..]`, vector or scratch buffer")
    };
    if let ExprKind::Axes(base, axes) = &expr.value {
      let [Axis::Key(row), Axis::Slice(slice)] = &axes[..] else {
        return Err(error());
      };
      if slice.start.is_some() || slice.end_expr().is_some() {
        return Err(error());
      }
      self.index(row, Index::Row, "current row index")?;
      return self.matrix_buffer(base);
    }
    match self.lookup(expr)? {
      Local::Buffer(Buffer::Input(slot)) => {
        self.input(slot, Shape::Vector, expr.span)?;
        Ok(Buffer::Input(slot))
      }
      Local::Buffer(buf @ Buffer::Scratch(_)) => Ok(buf),
      _ => Err(error()),
    }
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
    self.read(from, source.span)?;
    let to = self.region(dest)?;
    if from == to {
      return Err(dest.span.error("copy requires distinct buffers"));
    }
    self.write(to, dest.span)?;
    self.body.push(Op::Copy { from, to });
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
        let from = self.access(expr)?;
        self.read(from, expr.span)?;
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
    Ok(id)
  }

  fn reduction(&mut self, name: &str, call: CallSite<'_>, span: Span) -> Result<usize> {
    let method = match name {
      "reduce_sum" => "sum",
      "reduce_mean" => "mean",
      "reduce_min" => "min",
      "reduce_max" => "max",
      _ => return Err(span.error(format!("unknown scalar operation `tile::{name}`"))),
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
    let Local::Buffer(from @ Buffer::Scratch(_)) = self.lookup(arg)? else {
      return Err(error());
    };
    self.read(from, arg.span)?;
    Ok(self.value(|id| Op::Reduce { id, method, from }))
  }
}
