//! Structural checks for copies, reductions and matrix operations.
use super::*;

impl Checker {
  fn scratch(&self, expr: &Expr) -> Result<&Scratch> {
    let name = ident(expr)?;
    match self.names.get(&name.value) {
      Some(Binding::Scratch(id)) => Ok(&self.scratch[*id]),
      _ => Err(expr.span.error("expected an allocated scratch buffer")),
    }
  }

  pub(super) fn initialized(&self, name: &str, span: Span) -> Result<()> {
    if self.initialized.contains(name) {
      Ok(())
    } else {
      Err(span.error(format!("fill `{name}` before reading it")))
    }
  }

  pub(super) fn operation(&mut self, stmt: &Stmt, in_loop: bool) -> Result<Op> {
    if let StmtKind::For(None, iter, body) = &stmt.value
      && iter.end.is_none()
    {
      let Some((kind, call)) = intrinsic(&iter.iter) else {
        return Err(
          iter
            .iter
            .span
            .error("expected `tile::parallel`, `tile::serial` or `tile::pipelined`"),
        );
      };
      if body.tail.is_some() || body.stmts.is_empty() {
        return Err(
          body
            .span
            .error("expected a nonempty loop of tile statements"),
        );
      }
      let outer = self.names.clone();
      let op = match kind {
        "pipelined" if !in_loop => self.pipeline(iter, call, body),
        "serial" if !in_loop && plain(&call) => self.serial(iter, call, body),
        "parallel" if plain(&call) => self.parallel(iter, call, body),
        _ => {
          return Err(iter.iter.span.error(
            "use serial and pipelined loops at launch scope and parallel loops within them",
          ));
        }
      }?;
      self.names = outer;
      return Ok(op);
    }
    if let StmtKind::Let {
      pattern,
      ty: None,
      init,
    } = &stmt.value
    {
      return self.bind_value(pattern, init);
    }
    let StmtKind::Eval(expr) = &stmt.value else {
      return Err(stmt.span.error("expected a tile operation or loop"));
    };
    let Some((kind, call)) = intrinsic(expr) else {
      return Err(expr.span.error("expected a tile operation"));
    };
    if !call.types.is_empty() {
      return Err(
        expr
          .span
          .error("unexpected type arguments for this operation"),
      );
    }
    match (kind, call.positional) {
      ("copy", [src, dst]) if plain(&call) => self.copy(src, dst, in_loop),
      ("clear", [buf]) | ("fill", [buf, _]) if plain(&call) => {
        let to = self.scratch(buf)?.name.clone();
        let op = if kind == "clear" {
          Op::Clear { to: to.clone() }
        } else {
          let value = self.number(&call.positional[1])?;
          Op::Fill {
            to: to.clone(),
            value,
          }
        };
        self.initialized.insert(to);
        Ok(op)
      }
      ("gemm", [a, b, acc]) => self.gemm(a, b, acc, call.named, expr.span),
      ("reduce_sum" | "reduce_max", [src, dst]) => {
        self.reduce(kind, src, dst, call.named, expr.span)
      }
      _ => Err(expr.span.error(format!(
        "invalid block operation `tile::{kind}` or arguments"
      ))),
    }
  }

  fn serial(&mut self, iter: &Iteration, call: CallSite<'_>, body: &Block) -> Result<Op> {
    let [count] = call.positional else {
      return Err(iter.iter.span.error("expected `tile::serial(count)`"));
    };
    let count = self.fixed(count)?;
    let id = binding(&iter.pattern)?;
    self.define(id, Binding::Scalar(ScalarKind::Index))?;
    Ok(Op::Serial {
      index: id.value.clone(),
      count,
      body: self.loop_body(body)?,
    })
  }

  fn loop_body(&mut self, block: &Block) -> Result<Vec<Op>> {
    block
      .stmts
      .iter()
      .map(|s| self.operation(s, true))
      .collect()
  }

  fn pipeline(&mut self, iter: &Iteration, call: CallSite<'_>, body: &Block) -> Result<Op> {
    let error = || {
      iter
        .iter
        .span
        .error("expected `tile::pipelined(count)` with optional `start`, `end` and 1 to 4 stages")
    };
    let [count] = call.positional else {
      return Err(error());
    };
    if !call.types.is_empty() {
      return Err(error());
    }
    // Resolve bounds in launch scope, before the pipeline index exists.
    let (mut start, mut end, mut stages) = (None, None, None);
    for (key, value) in call.named {
      match key.value.as_str() {
        "start" if start.is_none() => start = Some(Box::new(self.index(value)?)),
        "end" if end.is_none() => end = Some(Box::new(self.index(value)?)),
        "stages" if stages.is_none() => {
          stages = Some(match self.fixed(value)? {
            n @ 1..=4 => n as u8,
            _ => return Err(error()),
          });
        }
        "start" | "end" | "stages" => {
          return Err(
            key
              .span
              .error(format!("duplicate pipeline argument `{}`", key.value)),
          );
        }
        _ => return Err(key.span.error("expected `start`, `end` or `stages`")),
      }
    }
    let axis = self.block_index(binding(&iter.pattern)?, count)?;
    // Full physical axes are nonempty, but a clipped interval can be
    // empty on any block. New writes then only count inside the loop.
    let before = (start.is_some() || end.is_some()).then(|| self.initialized.clone());
    let body = self.loop_body(body)?;
    if let Some(initialized) = before {
      self.initialized = initialized;
    }
    Ok(Op::Pipelined {
      axis,
      start,
      end,
      stages: stages.unwrap_or(1),
      body,
    })
  }

  fn parallel(&mut self, iter: &Iteration, call: CallSite<'_>, block: &Block) -> Result<Op> {
    let names = bindings(&iter.pattern)?;
    if names.len() != call.positional.len() || !(1..=2).contains(&names.len()) {
      return Err(
        iter
          .pattern
          .span
          .error("bind one index for each of one or two parallel extents"),
      );
    }
    let mut indices = Vec::new();
    let mut shape = Vec::new();
    for (name, expr) in names.into_iter().zip(call.positional) {
      let size = self.extent(expr)?;
      self.define(name, Binding::Lane(indices.len(), size.clone()))?;
      indices.push(name.value.clone());
      shape.push(size);
    }
    let mut body = Vec::new();
    let mut has_store = false;
    for stmt in &block.stmts {
      match &stmt.value {
        StmtKind::Let {
          pattern,
          ty: None,
          init,
        } => {
          body.push(self.bind_value(pattern, init)?);
        }
        StmtKind::AssignAccess(target, None, expr) => {
          let (to, lanes) = self.access(target)?;
          if lanes != indices {
            return Err(
              target
                .span
                .error("write one scratch element using every parallel index in order"),
            );
          }
          let value = self.number(expr)?;
          self.initialized.insert(to.clone());
          has_store = true;
          body.push(Op::Store {
            to,
            indices: lanes,
            value,
          });
        }
        _ => {
          return Err(
            stmt
              .span
              .error("expected a scalar binding or a scratch store inside `tile::parallel`"),
          );
        }
      }
    }
    if !has_store {
      return Err(
        block
          .span
          .error("a parallel loop must write a scratch buffer"),
      );
    }
    Ok(Op::Parallel {
      indices,
      shape,
      body,
    })
  }

  // A whole scratch buffer determines the size of each copy. For an
  // edge tile, the backend zero-extends inputs and masks output stores.
  fn copy(&mut self, src: &Expr, dst: &Expr, in_loop: bool) -> Result<Op> {
    let shape = if let Ok(buf) = self.scratch(src) {
      buf
    } else {
      self.scratch(dst)?
    }
    .shape
    .clone();
    let from = self.region(src, &shape, false)?;
    let to = self.region(dst, &shape, true)?;
    if from.name == to.name {
      return Err(dst.span.error("copy requires distinct buffers"));
    }
    if !to.offsets.is_empty() {
      if in_loop {
        return Err(
          dst
            .span
            .error("write the output once after the pipeline or serial loop"),
        );
      }
      if self.initialized.contains(&to.name) {
        return Err(dst.span.error("write each output exactly once"));
      }
    }
    self.initialized.insert(to.name.clone());
    Ok(Op::Copy { from, to })
  }

  fn region(&self, expr: &Expr, shape: &[Extent], write: bool) -> Result<Region> {
    let (base, axes) = match &expr.value {
      ExprKind::Index(base, key) => (base, vec![key.as_ref()]),
      ExprKind::Axes(base, axes) => {
        let keys = axes
          .iter()
          .map(|axis| match axis {
            Axis::Key(key) => Ok(key),
            _ => Err(expr.span.error("use tile origins instead of slices")),
          })
          .collect::<Result<_>>()?;
        (base, keys)
      }
      _ => {
        let buf = self.scratch(expr)?;
        if buf.shape != shape {
          return Err(expr.span.error("copy requires equal tile shapes"));
        }
        if !write {
          self.initialized(&buf.name, expr.span)?;
        }
        return Ok(Region {
          name: buf.name.clone(),
          offsets: vec![],
        });
      }
    };
    let name = ident(base)?;
    let tensor = match self.names.get(&name.value) {
      Some(Binding::Input(Some(t))) if !write => t,
      Some(Binding::Output(t)) if write => t,
      _ => {
        return Err(
          base
            .span
            .error("tile inputs are read-only and outputs are write-only"),
        );
      }
    };
    if axes.len() != tensor.axes.len() || axes.len() < shape.len() {
      return Err(
        expr
          .span
          .error("provide one tile origin per physical tensor axis"),
      );
    }
    let mut offsets = Vec::new();
    let mut seen = BTreeSet::new();
    let leading = axes.len() - shape.len();
    for (i, (key, expected)) in axes.into_iter().zip(&tensor.axes).enumerate() {
      let extent = if i < leading {
        &Extent::Fixed(1)
      } else {
        &shape[i - leading]
      };
      if let ExprKind::Int(0) = key.value
        && matches!(extent, Extent::Dim(dim) if dim == expected)
      {
        offsets.push(None);
        continue;
      }
      let (index, stride) = match &key.value {
        ExprKind::Binary(Binary::Mul, index, size) => (ident(index)?, self.fixed(size)?),
        _ => (ident(key)?, 1),
      };
      let Some(Binding::Block(origin)) = self.names.get(&index.value) else {
        return Err(
          key
            .span
            .error("expected a grid or pipeline index at this tile origin"),
        );
      };
      if origin.axis != *expected || origin.step != stride || extent != &Extent::Fixed(stride) {
        return Err(key.span.error(format!(
          "tile origin and buffer extent must match the partition of `{expected}`"
        )));
      }
      if write && !seen.insert(origin.index.clone()) {
        return Err(key.span.error("an output cannot reuse a grid index"));
      }
      offsets.push(Some(origin.clone()));
    }
    if write && self.grid.iter().any(|axis| !seen.contains(&axis.index)) {
      return Err(
        expr
          .span
          .error("every output tile must use each grid index exactly once"),
      );
    }
    Ok(Region {
      name: name.value.clone(),
      offsets,
    })
  }

  fn align(&mut self, extent: Extent, multiple: u32, power_of_two: bool) {
    if let Extent::Dim(axis) = extent {
      let entry = self.alignment.entry(axis).or_default();
      entry.multiple = entry.multiple.max(multiple);
      entry.power_of_two |= power_of_two;
    }
  }

  fn gemm(
    &mut self,
    a: &Expr,
    b: &Expr,
    acc: &Expr,
    args: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Op> {
    let transpose_b = match args {
      [] => false,
      [(key, v)]
        if key.value == "transpose_b"
          && let ExprKind::Bool(flag) = v.value =>
      {
        flag
      }
      _ => return Err(span.error("`tile::gemm` accepts the optional literal `transpose_b: true`")),
    };
    let (lhs, rhs, dst) = (self.scratch(a)?, self.scratch(b)?, self.scratch(acc)?);
    for (expr, buf) in [(a, lhs), (b, rhs), (acc, dst)] {
      self.initialized(&buf.name, expr.span)?;
    }
    if lhs.f32 || rhs.f32 || !rhs.shared || !dst.f32 || dst.shared {
      return Err(span.error("gemm requires storage-typed operands, a shared right operand and an f32 fragment accumulator"));
    }
    let ([m, k], [p, q], [rows, cols]) = (&lhs.shape[..], &rhs.shape[..], &dst.shape[..]) else {
      return Err(span.error("gemm requires three two-dimensional tiles"));
    };
    let (inner, n) = if transpose_b { (q, p) } else { (p, q) };
    if k != inner || m != rows || n != cols {
      return Err(span.error("incompatible matrix product or accumulator shape"));
    }
    // FullRow assigns 16 rows to each warp. Dynamic axes are padded
    // below, whereas a fixed tile determines the actual allocation.
    let row_multiple = u32::from(self.threads) / 2;
    if self.check_cuda {
      for (axis, size, multiple) in [("row", m, row_multiple), ("column", n, 8), ("inner", k, 16)] {
        if let Extent::Fixed(size) = size
          && size % multiple != 0
        {
          return Err(span.error(format!(
            "CUDA gemm requires {axis} tiles divisible by {multiple}, found {size}"
          )));
        }
      }
    }
    let op = Op::Gemm {
      a: lhs.name.clone(),
      b: rhs.name.clone(),
      acc: dst.name.clone(),
      transpose_b,
    };
    let (m, n, k) = (m.clone(), n.clone(), k.clone());
    self.align(m, row_multiple, false);
    self.align(n, 8, false);
    self.align(k, 16, false);
    Ok(op)
  }

  fn reduce(
    &mut self,
    kind: &str,
    src: &Expr,
    dst: &Expr,
    args: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Op> {
    let dim = match args {
      [(key, arg)]
        if key.value == "dim"
          && let ExprKind::Int(n @ 0..=1) = arg.value =>
      {
        n as usize
      }
      _ => return Err(span.error("specify the reduction axis with `dim: 0` or `dim: 1`")),
    };
    let (src, dst) = (self.scratch(src)?, self.scratch(dst)?);
    if src.shared
      || dst.shared
      || !src.f32
      || !dst.f32
      || src.shape.len() != 2
      || dst.shape != [src.shape[1 - dim].clone()]
    {
      return Err(
        span.error("reduce an f32 matrix fragment into an f32 vector along the indicated axis"),
      );
    }
    self.initialized(&src.name, span)?;
    let (from, to) = (src.name.clone(), dst.name.clone());
    for extent in src.shape.clone() {
      self.align(extent, 1, true);
    }
    self.initialized.insert(to.clone());
    let method = if kind == "reduce_sum" { "sum" } else { "max" };
    Ok(Op::Reduce {
      method,
      from,
      to,
      dim,
    })
  }
}
