//! Multidimensional grids use the physical tensor axes. Each global
//! transfer starts at the origin of a tile. Matching an index to its
//! grid axis proves coverage even when the final tile is only partial.
use super::*;
use std::collections::BTreeSet;

mod expressions;
mod limits;
mod listing;
mod operations;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Layout {
  pub tensors: Vec<Tensor>,
  pub outputs: Vec<Tensor>,
  #[serde(skip_serializing_if = "BTreeSet::is_empty")]
  pub groups: BTreeSet<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Tensor {
  pub axes: Vec<String>,
  pub f32: bool,
  // For each logical axis, its position in the dense allocation.
  // The empty vector is the identity, including for all inputs.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  permute: Vec<usize>,
}

impl Tensor {
  fn buffer(&self, name: &Ident, space: Space) -> Buffer {
    Buffer {
      name: name.value.clone(),
      element: if self.f32 {
        Element::F32
      } else {
        Element::Dtype
      },
      shape: self.axes.iter().cloned().map(Extent::Dim).collect(),
      space,
    }
  }
}

// Only a symbolic extent covering a full physical axis may grow. A
// fixed tile's size also determines the stride of neighboring writes.
#[derive(Clone, Debug, Default, Serialize)]
struct Alignment {
  multiple: u32,
  power_of_two: bool,
}

#[derive(Clone, Debug, Serialize)]
struct GridAxis {
  #[serde(flatten)]
  partition: AxisCount,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  reverse: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Schedule {
  grid: Vec<GridAxis>,
  threads: u16,
  alignment: BTreeMap<String, Alignment>,
  outputs: Vec<String>,
  // A generic launch can be valid on CPU and incompatible with CUDA.
  // Preserve the first unsatisfied fixed-extent rule for target inspection.
  #[serde(skip)]
  cuda_issue: Option<String>,
  buffers: Vec<Buffer>,
  body: Vec<Op>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
  Call {
    #[serde(flatten)]
    call: Call,
    #[serde(flatten)]
    options: CallOptions,
  },
  Parallel {
    indices: Vec<String>,
    shape: Vec<Extent>,
    body: Vec<Op>,
  },
  Serial {
    index: String,
    count: u32,
    body: Vec<Op>,
  },
  Pipelined {
    axis: AxisCount,
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<Box<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<Box<Value>>,
    stages: u8,
    body: Vec<Op>,
  },
  Bind {
    name: String,
    ty: ScalarKind,
    value: Value,
  },
  Store {
    to: String,
    indices: Vec<String>,
    value: Value,
  },
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
enum CallOptions {
  None {},
  Fill { value: Value },
  Product { transpose_b: bool },
  Axis { dim: usize },
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Value {
  Infinity,
  Int {
    value: i32,
  },
  Float {
    value: f32,
  },
  Bool {
    value: bool,
  },
  Var {
    name: String,
  },
  Load {
    name: String,
    indices: Vec<String>,
  },
  Unary {
    method: &'static str,
    arg: Box<Value>,
  },
  Binary {
    method: &'static str,
    lhs: Box<Value>,
    rhs: Box<Value>,
  },
  Select {
    index: bool,
    test: Box<Value>,
    yes: Box<Value>,
    no: Box<Value>,
  },
}

// Keep index arithmetic integral across bindings and conditional
// expressions. A floating-point value cannot bound a device loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
enum ScalarKind {
  #[serde(rename = "i32")]
  Index,
  #[serde(rename = "f32")]
  Float,
  #[serde(rename = "bool")]
  Bool,
}

impl ScalarKind {
  fn name(self) -> &'static str {
    match self {
      Self::Index => "i32",
      Self::Float => "f32",
      Self::Bool => "bool",
    }
  }
}

#[derive(Clone, Debug)]
enum Binding {
  Input(Option<Tensor>),
  Output(Tensor),
  Dimension,
  Constant(u32),
  Scratch(usize),
  Block(AxisCount),
  Lane(usize, Extent),
  Scalar(ScalarKind),
  Grid,
}

#[derive(Default)]
struct Checker {
  threads: u16,
  check_cuda: bool,
  cuda_issue: Option<String>,
  minimum_scratch: limits::ScratchSize,
  alignment: BTreeMap<String, Alignment>,
  groups: BTreeSet<(String, String)>,
  names: BTreeMap<String, Binding>,
  memory: Memory,
  grid: Vec<GridAxis>,
}

fn ident(expr: &Expr) -> Result<&Ident> {
  match &expr.value {
    ExprKind::Var(name) => Ok(name),
    _ => Err(expr.span.error("expected a tile binding")),
  }
}

fn bindings(pattern: &Pattern) -> Result<Vec<&Ident>> {
  match &pattern.value {
    PatternKind::Tuple(parts) => parts.iter().map(binding).collect(),
    _ => Ok(vec![binding(pattern)?]),
  }
}

fn float32(call: &CallSite<'_>, span: Span) -> Result<bool> {
  match call.types {
    [] => Ok(false),
    [ty] if matches!(&ty.value, TypeKind::Named(n, args) if n == "f32" && args.is_empty()) => {
      Ok(true)
    }
    _ => Err(span.error("omit the storage type or specify `::<f32>`")),
  }
}

impl Schedule {
  pub(super) fn check(
    signature: &Signature,
    launch: &Launch<'_>,
    check_cuda: bool,
  ) -> Result<(Layout, Self, Facts)> {
    let mut c = Checker {
      threads: launch.threads.unwrap_or(128),
      check_cuda,
      ..Checker::default()
    };
    for (name, size) in launch.constants {
      c.names.insert(name.clone(), Binding::Constant(*size));
    }
    for (name, input) in &signature.parameters {
      let var = match input {
        Input::Tensor => Binding::Input(None),
        Input::Bool => Binding::Scalar(ScalarKind::Bool),
        Input::Float => Binding::Scalar(ScalarKind::Float),
      };
      c.names.insert(name.clone(), var);
    }
    for stmt in launch.setup {
      c.setup(stmt)?;
    }
    let mut tensors = Vec::new();
    for (name, _) in &signature.parameters {
      match &c.names[name] {
        Binding::Input(Some(tensor)) => tensors.push(tensor.clone()),
        Binding::Input(None) => {
          return Err(launch.row.span.error(format!(
            "bind the physical shape of `{name}` before the launch"
          )));
        }
        _ => (),
      }
    }
    if tensors.iter().all(|t| t.f32) {
      return Err(
        launch
          .row
          .span
          .error("bind at least one input with `tensor.shape` to supply the storage dtype"),
      );
    }
    let mut outputs = Vec::new();
    let mut names = Vec::new();
    let results = match (&launch.tail.value, signature.result) {
      (ExprKind::Tuple(parts), Output::Pair) if parts.len() == 2 => &parts[..],
      (_, Output::Tensor) => std::slice::from_ref(launch.tail),
      _ => {
        return Err(
          launch
            .tail
            .span
            .error("return the two newly allocated output tensors"),
        );
      }
    };
    for expr in results {
      let name = ident(expr)?;
      let Some(Binding::Output(tensor)) = c.names.get(&name.value) else {
        return Err(expr.span.error("return the newly allocated tile outputs"));
      };
      if names.contains(&name.value) {
        return Err(expr.span.error("return distinct tile outputs"));
      }
      names.push(name.value.clone());
      outputs.push(tensor.clone());
    }
    if names.len()
      != c
        .names
        .values()
        .filter(|v| matches!(v, Binding::Output(_)))
        .count()
    {
      return Err(
        launch
          .tail
          .span
          .error("return every allocated output exactly once"),
      );
    }
    let stmts = c.bind_grid(launch)?;
    let mut body = Vec::new();
    for stmt in stmts {
      if let StmtKind::Let {
        pattern,
        init,
        ty: None,
      } = &stmt.value
        && let Some((kind @ ("alloc_shared" | "alloc_fragment"), call)) = intrinsic(init)
      {
        if !body.is_empty() {
          return Err(
            stmt
              .span
              .error("allocate all scratch buffers before the first operation"),
          );
        }
        c.alloc(binding(pattern)?, kind, call, init.span)?;
      } else {
        body.push(c.operation(stmt, false)?);
      }
    }
    if launch.body.tail.is_some() {
      return Err(
        launch
          .body
          .span
          .error("a tile launch cannot return a value"),
      );
    }
    for name in &names {
      if !c.memory.writes.contains_key(name) {
        return Err(
          launch
            .tail
            .span
            .error(format!("the tile kernel never writes `{name}`")),
        );
      }
    }
    Ok((
      Layout {
        tensors,
        outputs,
        groups: c.groups,
      },
      Self {
        grid: c.grid,
        threads: c.threads,
        alignment: c.alignment,
        cuda_issue: c.cuda_issue,
        outputs: names,
        buffers: c.memory.buffers,
        body,
      },
      c.memory.facts,
    ))
  }
}

impl Checker {
  fn define(&mut self, name: &Ident, binding: Binding) -> Result<()> {
    if self.names.insert(name.value.clone(), binding).is_some() {
      return Err(
        name
          .span
          .error(format!("expected a fresh binding, found `{}`", name.value)),
      );
    }
    Ok(())
  }

  fn extent(&self, expr: &Expr) -> Result<Extent> {
    match &expr.value {
      ExprKind::Int(n @ 1..=2147483647) => return Ok(Extent::Fixed(*n as u32)),
      ExprKind::Var(name) => match self.names.get(&name.value) {
        Some(Binding::Dimension) => return Ok(Extent::Dim(name.value.clone())),
        Some(Binding::Constant(n)) => return Ok(Extent::Fixed(*n)),
        _ => (),
      },
      _ => (),
    }
    Err(
      expr
        .span
        .error("expected a positive tile size or a bound tensor dimension"),
    )
  }

  fn fixed(&self, expr: &Expr) -> Result<u32> {
    match self.extent(expr)? {
      Extent::Fixed(n) => Ok(n),
      _ => Err(expr.span.error("expected a constant tile size")),
    }
  }

  fn dimension(&self, expr: &Expr) -> Result<String> {
    match self.extent(expr)? {
      Extent::Dim(name) => Ok(name),
      _ => Err(expr.span.error("expected a tensor dimension")),
    }
  }

  fn output_order(&mut self, axes: &[String], order: &Expr) -> Result<Vec<usize>> {
    let error = || {
      order.span.error(format!(
        "expected `order` to list each output dimension once, using [{}]",
        axes.join(", ")
      ))
    };
    let ExprKind::List(items) = &order.value else {
      return Err(error());
    };
    if items.len() != axes.len() {
      return Err(error());
    }
    let mut positions = Vec::new();
    for item in items {
      self.memory.facts.typed(item.span, "i32");
      positions.push(self.dimension(item)?);
    }
    let permute = axes
      .iter()
      .map(|axis| positions.iter().position(|name| name == axis))
      .collect::<Option<Vec<_>>>()
      .ok_or_else(error)?;
    if permute.iter().collect::<BTreeSet<_>>().len() != axes.len() {
      return Err(error());
    }
    if permute.last() != Some(&(axes.len() - 1)) {
      return Err(
        order
          .span
          .error("keep the last output axis contiguous in `order`"),
      );
    }
    if permute.iter().copied().eq(0..axes.len()) {
      return Ok(Vec::new());
    }
    Ok(permute)
  }

  fn setup(&mut self, stmt: &Stmt) -> Result<()> {
    let StmtKind::Let {
      pattern,
      ty: None,
      init,
    } = &stmt.value
    else {
      return Err(
        stmt
          .span
          .error("bind shapes, tile sizes and outputs before the launch"),
      );
    };
    if let PatternKind::Tuple(_) = &pattern.value {
      let (input, f32) = match &init.value {
        ExprKind::Field(base, field) if field.value == "shape" => (ident(base)?, false),
        _ if let Some(("shape", call)) = intrinsic(init)
          && call.positional.len() == 1
          && call.named.is_empty() =>
        {
          (ident(&call.positional[0])?, float32(&call, init.span)?)
        }
        _ => {
          return Err(
            init
              .span
              .error("bind input axes with `let (m, k) = a.shape;`"),
          );
        }
      };
      let mut axes = Vec::new();
      for name in bindings(pattern)? {
        // Repeated dimensions are equality constraints on physical shapes.
        if !matches!(self.names.get(&name.value), Some(Binding::Dimension)) {
          self.define(name, Binding::Dimension)?;
        }
        axes.push(name.value.clone());
      }
      if !(1..=4).contains(&axes.len()) {
        return Err(
          pattern
            .span
            .error("a block kernel supports one to four tensor axes"),
        );
      }
      let Some(slot @ Binding::Input(None)) = self.names.get_mut(&input.value) else {
        return Err(input.span.error("bind each input tensor shape once"));
      };
      let tensor = Tensor {
        axes,
        f32,
        permute: Vec::new(),
      };
      let buffer = tensor.buffer(input, Space::Input);
      self.memory.facts.buffer(&buffer, None);
      self.memory.facts.shape(init.span, tensor.axes.len());
      self.memory.declare(buffer, input.span)?;
      *slot = Binding::Input(Some(tensor));
      return Ok(());
    }
    let name = binding(pattern)?;
    if let ExprKind::Int(_) = init.value {
      self.memory.facts.typed(init.span, "i32");
      return self.define(name, Binding::Constant(self.fixed(init)?));
    }
    let Some((kind, call)) = intrinsic(init) else {
      return Err(
        init
          .span
          .error("expected a constant tile size or an output allocation"),
      );
    };
    let mut tensor = match (kind, call.positional) {
      ("empty_like", [from]) if call.types.is_empty() => {
        let Some(Binding::Input(Some(tensor))) = self.names.get(&ident(from)?.value) else {
          return Err(
            from
              .span
              .error("bind the input shape before `tile::empty_like`"),
          );
        };
        tensor.clone()
      }
      ("empty", [shape])
        if let ExprKind::List(axes) = &shape.value
          && (1..=4).contains(&axes.len()) =>
      {
        Tensor {
          axes: axes
            .iter()
            .map(|v| self.dimension(v))
            .collect::<Result<_>>()?,
          f32: float32(&call, init.span)?,
          permute: Vec::new(),
        }
      }
      _ => {
        return Err(
          init
            .span
            .error("use `tile::empty_like(x)` or `tile::empty([m, n])`"),
        );
      }
    };
    match call.named {
      [] => {}
      [(key, order)] if key.value == "order" => {
        tensor.permute = self.output_order(&tensor.axes, order)?;
      }
      _ => return Err(init.span.error("tile outputs accept one optional `order`")),
    }
    let buffer = tensor.buffer(name, Space::Output);
    self.memory.facts.buffer(&buffer, Some(init.span));
    self.memory.declare(buffer, name.span)?;
    self.define(name, Binding::Output(tensor))
  }

  fn block_index(&mut self, name: &Ident, expr: &Expr) -> Result<AxisCount> {
    if matches!(intrinsic(expr), Some(("reverse", _))) {
      return Err(
        expr
          .span
          .error("use `tile::reverse(count)` only once on a grid axis"),
      );
    }
    let (axis, step) = if let Some(("ceildiv", call)) = intrinsic(expr) {
      let [axis, size] = call.positional else {
        return Err(expr.span.error("expected `tile::ceildiv(axis, size)`"));
      };
      if !plain(&call) {
        return Err(expr.span.error("expected `tile::ceildiv(axis, size)`"));
      }
      self.memory.facts.typed(axis.span, "i32");
      self.memory.facts.typed(size.span, "i32");
      (self.dimension(axis)?, self.fixed(size)?)
    } else {
      (self.dimension(expr)?, 1)
    };
    self.memory.facts.typed(expr.span, "i32");
    let origin = AxisCount {
      index: name.value.clone(),
      axis,
      step,
    };
    self.define(name, Binding::Block(origin.clone()))?;
    Ok(origin)
  }

  fn bind_grid<'a>(&mut self, launch: &Launch<'a>) -> Result<&'a [Stmt]> {
    let mut stmts = &launch.body.stmts[..];
    let names = if launch.grid.len() == 1 {
      vec![launch.row]
    } else {
      self.define(launch.row, Binding::Grid)?;
      let Some((stmt, rest)) = stmts.split_first() else {
        return Err(
          launch
            .body
            .span
            .error("destructure the grid indices at the start of the launch"),
        );
      };
      let StmtKind::Let {
        pattern,
        ty: None,
        init,
      } = &stmt.value
      else {
        return Err(
          stmt
            .span
            .error("bind the grid indices with `let (bx, by) = grid;`"),
        );
      };
      if ident(init)?.value != launch.row.value {
        return Err(init.span.error("expected the launch grid"));
      }
      self.memory.facts.shape(init.span, launch.grid.len());
      stmts = rest;
      bindings(pattern)?
    };
    if names.len() != launch.grid.len() {
      return Err(launch.row.span.error("bind one index per grid axis"));
    }
    for (name, extent) in names.into_iter().zip(launch.grid) {
      // A reversed launch permutes whole blocks. All users of the bound
      // index still see the original partition, including copy origins.
      let (count, reverse) = if let Some(("reverse", call)) = intrinsic(extent) {
        let error = || {
          extent
            .span
            .error("expected `tile::reverse(count)` on a grid axis")
        };
        let [count] = call.positional else {
          return Err(error());
        };
        if !plain(&call) {
          return Err(error());
        }
        self.memory.facts.typed(extent.span, "i32");
        (count, true)
      } else {
        (extent, false)
      };
      let partition = self.block_index(name, count)?;
      self.grid.push(GridAxis { partition, reverse });
    }
    Ok(stmts)
  }

  fn alloc(&mut self, name: &Ident, kind: &str, call: CallSite<'_>, span: Span) -> Result<()> {
    let [shape] = call.positional else {
      return Err(span.error("expected one scratch shape"));
    };
    let ExprKind::List(axes) = &shape.value else {
      return Err(shape.span.error("expected a scratch shape"));
    };
    if !(1..=2).contains(&axes.len()) || !call.named.is_empty() {
      return Err(
        shape
          .span
          .error("expected a one- or two-dimensional scratch buffer"),
      );
    }
    let shape = axes.iter().map(|v| self.extent(v)).collect::<Result<_>>()?;
    let buf = Buffer {
      name: name.value.clone(),
      shape,
      element: if float32(&call, span)? {
        Element::F32
      } else {
        Element::Dtype
      },
      space: if kind == "alloc_shared" {
        Space::Shared
      } else {
        Space::Fragment
      },
    };
    // Symbolic dimensions are positive. Reject allocations that cannot
    // fit even at their minimum, regardless of the eventual target.
    self
      .minimum_scratch
      .add(&buf, |_| 1)
      .map_err(|message| span.error(message))?;
    // Preserve symbolic tile sizes for HIR. The checked program itself
    // references the values bound by this particular specialization.
    let mut source = buf.clone();
    for (axis, expr) in source.shape.iter_mut().zip(axes) {
      self.memory.facts.typed(expr.span, "i32");
      if let ExprKind::Var(id) = &expr.value {
        *axis = Extent::Dim(id.value.clone());
      }
    }
    self.memory.facts.buffer(&source, Some(span));
    let slot = self.memory.declare(buf, name.span)?;
    self.define(name, Binding::Scratch(slot))?;
    Ok(())
  }
}
