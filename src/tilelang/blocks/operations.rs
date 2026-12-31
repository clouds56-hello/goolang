//! Structural checks for copies, reductions and matrix operations.
use super::*;

impl Checker {
  fn scratch(&self, expr: &Expr) -> Result<&Buffer> {
    let name = ident(expr)?;
    match self.names.get(&name.value) {
      Some(Binding::Scratch(id)) => Ok(&self.memory.buffers[*id]),
      _ => Err(expr.span.error("expected an allocated scratch buffer")),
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
    let invalid = || {
      expr.span.error(format!(
        "invalid block operation `tile::{kind}` or arguments"
      ))
    };
    let contract = Contract::block(kind).ok_or_else(invalid)?;
    let span = expr.span;
    let operand = |e: &Expr| -> Result<_> { Ok(e.span.at(Region::whole(&ident(e)?.value))) };
    let (call, options) = match (contract.rule, call.positional) {
      (Rule::Copy, [src, dst]) if plain(&call) => {
        let args = self.copy(src, dst, in_loop)?;
        (
          self.memory.call(contract, args, span)?,
          CallOptions::None {},
        )
      }
      (Rule::Clear, [buf]) | (Rule::Fill, [buf, _]) if plain(&call) => {
        let to = buf.span.at(Region::whole(&self.scratch(buf)?.name));
        let options = if contract.rule == Rule::Fill {
          CallOptions::Fill {
            value: self.number(&call.positional[1])?,
          }
        } else {
          CallOptions::None {}
        };
        (self.memory.call(contract, [to], span)?, options)
      }
      (Rule::Gemm, [a, b, acc]) => {
        let transpose_b = self.gemm(a, b, acc, call.named, span)?;
        let args = [operand(a)?, operand(b)?, operand(acc)?];
        (
          self.memory.call(contract, args, span)?,
          CallOptions::Product { transpose_b },
        )
      }
      (Rule::Reduce, [src, dst]) => {
        let dim = self.reduce(src, dst, call.named, span)?;
        let args = [operand(src)?, operand(dst)?];
        (
          self.memory.call(contract, args, span)?,
          CallOptions::Axis { dim },
        )
      }
      _ => return Err(invalid()),
    };
    Ok(Op::Call { call, options })
  }

  fn serial(&mut self, iter: &Iteration, call: CallSite<'_>, body: &Block) -> Result<Op> {
    let [count] = call.positional else {
      return Err(iter.iter.span.error("expected `tile::serial(count)`"));
    };
    self.memory.facts.typed(count.span, "i32");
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
          self.memory.facts.typed(value.span, "i32");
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
    let before = (start.is_some() || end.is_some()).then(|| self.memory.writes.clone());
    let body = self.loop_body(body)?;
    if let Some(initialized) = before {
      self.memory.writes = initialized;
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
      self.memory.facts.typed(expr.span, "i32");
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
          self.memory.access(&to, Access::Write, target.span)?;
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
  fn copy(&mut self, src: &Expr, dst: &Expr, in_loop: bool) -> Result<[Spanned<Region>; 2]> {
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
    if !to.offsets.is_empty() && in_loop {
      return Err(
        dst
          .span
          .error("write the output once after the pipeline or serial loop"),
      );
    }
    Ok([src.span.at(from), dst.span.at(to)])
  }

  fn region(&mut self, expr: &Expr, shape: &[Extent], write: bool) -> Result<Region> {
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
          return Err(
            expr
              .span
              .error("copy requires equal tile shapes")
              .help(format!(
                "Expected [{}], found [{}] for `{}`.",
                extents(shape),
                extents(&buf.shape),
                buf.name
              )),
          );
        }
        return Ok(Region::whole(&buf.name));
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
      self.memory.facts.typed(key.span, "i32");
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
      if let Some(("group", call)) = intrinsic(key) {
        if write || i >= leading {
          return Err(
            key
              .span
              .error("use `tile::group` only on a leading input axis"),
          );
        }
        let error = || {
          key
            .span
            .error("expected `tile::group(grid_index, dimension)`")
        };
        let [pos, dim] = call.positional else {
          return Err(error());
        };
        if !plain(&call) {
          return Err(error());
        }
        self.memory.facts.typed(pos.span, "i32");
        self.memory.facts.typed(dim.span, "i32");
        let index = ident(pos)?;
        let axis = self
          .grid
          .iter()
          .map(|g| &g.partition)
          .find(|a| a.index == index.value && a.step == 1)
          .ok_or_else(|| {
            pos
              .span
              .error("expected a unit-step grid index for `tile::group`")
          })?;
        let groups = self.dimension(dim)?;
        if groups != *expected {
          return Err(dim.span.error(format!(
            "expected the input dimension `{expected}` for this group"
          )));
        }
        self.groups.insert((axis.axis.clone(), groups.clone()));
        offsets.push(Some(Origin::Group {
          index: index.value.clone(),
          axis: axis.axis.clone(),
          groups,
        }));
        continue;
      }
      let (index, stride) = match &key.value {
        ExprKind::Binary(Binary::Mul, index, size) => {
          self.memory.facts.typed(index.span, "i32");
          self.memory.facts.typed(size.span, "i32");
          (ident(index)?, self.fixed(size)?)
        }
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
      offsets.push(Some(Origin::Block(origin.clone())));
    }
    if write
      && self
        .grid
        .iter()
        .any(|axis| !seen.contains(&axis.partition.index))
    {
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
  ) -> Result<bool> {
    let transpose_b = match args {
      [] => false,
      [(key, v)]
        if key.value == "transpose_b"
          && let ExprKind::Bool(flag) = v.value =>
      {
        self.memory.facts.typed(v.span, "bool");
        flag
      }
      _ => return Err(span.error("`tile::gemm` accepts the optional literal `transpose_b: true`")),
    };
    let (lhs, rhs, dst) = (self.scratch(a)?, self.scratch(b)?, self.scratch(acc)?);
    for (expr, buf, element, space) in [
      (a, lhs, Element::Dtype, None),
      (b, rhs, Element::Dtype, Some(Space::Shared)),
      (acc, dst, Element::F32, Some(Space::Fragment)),
    ] {
      if buf.element != element || space.is_some_and(|required| buf.space != required) {
        return Err(expr.span.error("gemm requires storage-typed operands, a shared right operand and an f32 fragment accumulator")
          .help(format!("Found `{}` with type `{}`.", buf.name, buf.ty())));
      }
    }
    let matrix = |buf: &Buffer, span: Span| -> Result<[Extent; 2]> {
      buf.shape.clone().try_into().map_err(|_| {
        span
          .error("gemm requires three two-dimensional tiles")
          .help(format!("Found `{}` with type `{}`.", buf.name, buf.ty()))
      })
    };
    let [m, k] = matrix(lhs, a.span)?;
    let [p, q] = matrix(rhs, b.span)?;
    let [rows, cols] = matrix(dst, acc.span)?;
    let (inner, n) = if transpose_b { (q, p) } else { (p, q) };
    if k != inner || m != rows || n != cols {
      let (bad, detail) = if k != inner {
        (
          b,
          format!("Inner extents must match, found `{k}` and `{inner}`."),
        )
      } else {
        (
          acc,
          format!("Expected accumulator shape [{m}, {n}], found [{rows}, {cols}]."),
        )
      };
      return Err(
        bad
          .span
          .error("incompatible matrix product or accumulator shape")
          .help(detail),
      );
    }
    // FullRow assigns 16 rows to each warp. Dynamic axes are padded
    // below, whereas a fixed tile determines the actual allocation.
    let row_multiple = u32::from(self.threads) / 2;
    for (axis, size, multiple) in [
      ("row", &m, row_multiple),
      ("column", &n, 8),
      ("inner", &k, 16),
    ] {
      if let Extent::Fixed(size) = size
        && size % multiple != 0
      {
        let message =
          format!("CUDA gemm requires {axis} tiles divisible by {multiple}, found {size}");
        if self.check_cuda {
          return Err(span.error(message));
        }
        self.cuda_issue.get_or_insert(message);
      }
    }
    self.align(m, row_multiple, false);
    self.align(n, 8, false);
    self.align(k, 16, false);
    Ok(transpose_b)
  }

  fn reduce(
    &mut self,
    src: &Expr,
    dst: &Expr,
    args: &[(Ident, Expr)],
    span: Span,
  ) -> Result<usize> {
    let dim = match args {
      [(key, arg)]
        if key.value == "dim"
          && let ExprKind::Int(n @ 0..=1) = arg.value =>
      {
        self.memory.facts.typed(arg.span, "i32");
        n as usize
      }
      _ => return Err(span.error("specify the reduction axis with `dim: 0` or `dim: 1`")),
    };
    let (input, output) = (self.scratch(src)?, self.scratch(dst)?);
    let error = |span: Span| {
      span.error("reduce an f32 matrix fragment into an f32 vector along the indicated axis")
    };
    if input.space != Space::Fragment || input.element != Element::F32 || input.shape.len() != 2 {
      return Err(error(src.span).help(format!(
        "Found `{}` with type `{}`.",
        input.name,
        input.ty()
      )));
    }
    let remaining = &input.shape[1 - dim];
    if output.space != Space::Fragment
      || output.element != Element::F32
      || output.shape != std::slice::from_ref(remaining)
    {
      return Err(error(dst.span).help(format!(
        "Reducing [{}] along dim {dim} needs `Buffer<f32, [{remaining}], Fragment>`, found `{}`.",
        extents(&input.shape),
        output.ty()
      )));
    }
    for extent in input.shape.clone() {
      self.align(extent, 1, true);
    }
    Ok(dim)
  }
}
