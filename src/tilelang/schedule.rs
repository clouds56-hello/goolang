//! Check the authored launch, address expressions and statement order.
//! Only a whole row or one lane of the current row can be addressed.
//! This makes initialization, bounds and independence of lanes decidable.
use super::*;

mod expressions;
mod listing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
  Matrix,
  Vector,
  Rows,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Layout {
  inputs: Vec<Shape>,
  output: Shape,
}

impl Layout {
  pub(super) fn anchor(&self) -> usize {
    self
      .inputs
      .iter()
      .position(|s| *s == Shape::Matrix)
      .expect("checked row input")
  }
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Schedule {
  grid: String,
  row: String,
  width: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  threads: Option<u16>,
  buffers: Vec<Buffer>,
  body: Vec<Op>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Index {
  Rows,
  Width,
  Row,
  Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Local {
  LaunchConstant,
  Index(Index),
  Buffer(usize),
  Scalar(usize),
  Value(usize),
}

// Value IDs are unique across the launch, including inside parallel
// blocks. Statements stay ordered. In particular, loads cannot move
// past a subsequent write to the same scratch buffer.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
  Alloc {
    slot: usize,
  },
  Parallel {
    index: String,
    body: Vec<Op>,
  },
  Call {
    #[serde(flatten)]
    call: Call,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<usize>,
  },
  Load {
    id: usize,
    from: String,
  },
  Store {
    to: String,
    value: usize,
  },
  Bind {
    id: usize,
    name: String,
    value: usize,
  },
  Scalar {
    id: usize,
    slot: usize,
  },
  Index {
    id: usize,
    index: Index,
  },
  Literal {
    id: usize,
    value: f32,
  },
  Unary {
    id: usize,
    method: &'static str,
    input: usize,
  },
  Binary {
    id: usize,
    method: &'static str,
    lhs: usize,
    rhs: usize,
  },
}

#[derive(Default)]
struct Builder {
  names: BTreeMap<String, Local>,
  inputs: Vec<Option<Shape>>,
  output: Option<Shape>,
  memory: Memory,
  output_init: Option<Span>,
  row_axis: Option<AxisCount>,
  width: String,
  values: usize,
  in_loop: bool,
  body: Vec<Op>,
}

impl Schedule {
  pub(super) fn check(signature: &Signature, launch: &Launch<'_>) -> Result<(Layout, Self, Facts)> {
    let Launch {
      constants,
      setup,
      grid,
      row,
      body: block,
      tail,
      threads,
    } = *launch;
    let [count] = grid else {
      return Err(row.span.error("expected one row axis"));
    };
    let mut b = Builder::new(signature, row.span)?;
    for name in constants.keys() {
      b.names.insert(name.clone(), Local::LaunchConstant);
    }
    let (grid, width) = b.setup(setup, row.span)?;
    let output = b.output.ok_or_else(|| {
      row
        .span
        .error("allocate the output before entering `tile::kernel`")
    })?;
    let Local::Buffer(out) = b.lookup(tail)? else {
      return Err(tail.span.error("return the newly allocated output tensor"));
    };
    if b.memory.buffers[out].space != Space::Output {
      return Err(tail.span.error("return the newly allocated output tensor"));
    }
    b.index(count, Index::Rows, "row count for the grid")?;
    b.define(row, Local::Index(Index::Row))?;
    b.row_axis = Some(AxisCount {
      index: row.value.clone(),
      axis: grid.clone(),
      step: 1,
    });
    b.width = width.clone();
    b.block(block)?;
    if !b.memory.writes.contains_key(&b.memory.buffers[out].name) {
      return Err(tail.span.error("the tile kernel never writes its output"));
    }
    let layout = Layout {
      inputs: b
        .inputs
        .into_iter()
        .map(|s| s.unwrap_or(Shape::Matrix))
        .collect(),
      output,
    };
    // Matrix/vector input shapes are inferred from all indexed uses.
    for (slot, kind) in layout.inputs.iter().chain([&layout.output]).enumerate() {
      let buffer = &mut b.memory.buffers[slot];
      buffer.shape = match kind {
        Shape::Matrix => vec![Extent::Dim(grid.clone()), Extent::Dim(width.clone())],
        Shape::Rows => vec![Extent::Dim(grid.clone())],
        Shape::Vector => vec![Extent::Dim(width.clone())],
      };
      b.memory
        .facts
        .buffer(buffer, if slot == out { b.output_init } else { None });
    }
    let program = Self {
      grid,
      width,
      row: row.value.clone(),
      threads,
      buffers: b.memory.buffers,
      body: b.body,
    };
    Ok((layout, program, b.memory.facts))
  }
}

fn shape_error(span: Span) -> Diagnostic {
  span.error("bind the dimensions once with `let (m, n) = x.shape;`")
}

fn f32_buffer(call: &CallSite<'_>) -> bool {
  matches!(call.types, [ty] if matches!(&ty.value, TypeKind::Named(n, args) if n == "f32" && args.is_empty()))
    && call.named.is_empty()
    && call.positional.len() == 1
}

impl Builder {
  fn new(signature: &Signature, span: Span) -> Result<Self> {
    let mut b = Self::default();
    let mut scalars = 0;
    for (name, input) in &signature.parameters {
      let local = match input {
        Input::Tensor => {
          b.inputs.push(None);
          Local::Buffer(b.memory.declare(
            Buffer {
              name: name.clone(),
              shape: vec![],
              element: Element::Dtype,
              space: Space::Input,
            },
            span,
          )?)
        }
        Input::Bool => return Err(span.error("boolean parameters require a block grid")),
        Input::Float => {
          scalars += 1;
          Local::Scalar(scalars - 1)
        }
      };
      b.names.insert(name.clone(), local);
    }
    Ok(b)
  }

  fn setup(&mut self, setup: &[Stmt], launch: Span) -> Result<(String, String)> {
    let mut dims = None;
    for stmt in setup {
      let StmtKind::Let {
        pattern,
        ty: None,
        init,
      } = &stmt.value
      else {
        return Err(
          stmt
            .span
            .error("expected a shape and one output allocation before the single tile launch"),
        );
      };
      if let PatternKind::Tuple(parts) = &pattern.value {
        let [m, n] = &parts[..] else {
          return Err(shape_error(pattern.span));
        };
        let ExprKind::Field(tensor, field) = &init.value else {
          return Err(shape_error(init.span));
        };
        if field.value != "shape" || dims.is_some() {
          return Err(shape_error(init.span));
        }
        self.matrix(tensor)?;
        let (rows, width) = (binding(m)?, binding(n)?);
        self.define(rows, Local::Index(Index::Rows))?;
        self.define(width, Local::Index(Index::Width))?;
        self.memory.facts.shape(init.span, 2);
        dims = Some((rows.value.clone(), width.value.clone()));
      } else {
        let name = binding(pattern)?;
        if self.output.is_some() {
          return Err(stmt.span.error("allocate exactly one output tensor"));
        }
        let shape = match intrinsic(init) {
          Some(("empty_like", call)) if plain(&call) && call.positional.len() == 1 => {
            self.matrix(&call.positional[0])?;
            Shape::Matrix
          }
          Some(("empty", call)) if f32_buffer(&call) => {
            self.extent(&call.positional[0], Index::Rows, "row count")?;
            Shape::Rows
          }
          _ => {
            return Err(init.span.error(
              "allocate the output with `tile::empty_like(x)` or `tile::empty::<f32>([m])`",
            ));
          }
        };
        let slot = self.memory.declare(
          Buffer {
            name: name.value.clone(),
            shape: vec![],
            element: if shape == Shape::Rows {
              Element::F32
            } else {
              Element::Dtype
            },
            space: Space::Output,
          },
          name.span,
        )?;
        self.define(name, Local::Buffer(slot))?;
        self.output_init = Some(init.span);
        self.output = Some(shape);
      }
    }
    dims.ok_or_else(|| shape_error(launch))
  }

  fn define(&mut self, name: &Ident, local: Local) -> Result<()> {
    let key = name.local_key().into_owned();
    if name.value == "_" || self.names.insert(key, local).is_some() {
      return Err(name.span.error(format!(
        "expected a fresh tile binding, found `{}`",
        name.value
      )));
    }
    Ok(())
  }

  fn lookup(&self, expr: &Expr) -> Result<Local> {
    let ExprKind::Var(name) = &expr.value else {
      return Err(expr.span.error("expected a tile binding"));
    };
    self
      .names
      .get(name.local_key().as_ref())
      .copied()
      .ok_or_else(|| {
        name
          .span
          .error(format!("unknown tile binding `{}`", name.value))
      })
  }

  fn index(&mut self, expr: &Expr, expected: Index, description: &str) -> Result<()> {
    if self.lookup(expr).ok() != Some(Local::Index(expected)) {
      return Err(expr.span.error(format!("expected the {description}")));
    }
    self.memory.facts.typed(expr.span, "i32");
    Ok(())
  }

  fn extent(&mut self, shape: &Expr, expected: Index, description: &str) -> Result<()> {
    if let ExprKind::List(values) = &shape.value
      && let [dim] = &values[..]
    {
      return self.index(dim, expected, description);
    }
    Err(
      shape
        .span
        .error(format!("expected a single {description} in brackets")),
    )
  }

  fn matrix(&mut self, expr: &Expr) -> Result<()> {
    let Local::Buffer(slot) = self.lookup(expr)? else {
      return Err(expr.span.error("expected an input tensor"));
    };
    self.input(slot, Shape::Matrix, expr.span)
  }

  fn input(&mut self, slot: usize, shape: Shape, span: Span) -> Result<()> {
    if slot >= self.inputs.len() {
      return Err(span.error("expected an input tensor"));
    }
    if self.inputs[slot].is_some_and(|previous| previous != shape) {
      return Err(span.error("a tensor cannot have both matrix and vector accesses"));
    }
    self.inputs[slot] = Some(shape);
    Ok(())
  }

  fn bind(&mut self, name: &Ident, ty: Option<&Type>, init: &Expr) -> Result<()> {
    let local = if let Some((op @ ("alloc_fragment" | "alloc_shared"), call)) = intrinsic(init) {
      if self.in_loop || ty.is_some() || !f32_buffer(&call) {
        return Err(
          init
            .span
            .error("allocate scratch storage with `::<f32>([n])` outside the parallel loop"),
        );
      }
      self.extent(&call.positional[0], Index::Width, "row width")?;
      let buf = Buffer {
        name: name.value.clone(),
        element: Element::F32,
        shape: vec![Extent::Dim(self.width.clone())],
        space: if op == "alloc_shared" {
          Space::Shared
        } else {
          Space::Fragment
        },
      };
      self.memory.facts.buffer(&buf, Some(init.span));
      let slot = self.memory.declare(buf, name.span)?;
      self.body.push(Op::Alloc { slot });
      Local::Buffer(slot)
    } else {
      if let Some(ty) = ty
        && !matches!(&ty.value, TypeKind::Named(n, args) if matches!(n.as_str(), "f32" | "float") && args.is_empty())
      {
        return Err(ty.span.error("a tile scalar binding has type `f32`"));
      }
      let value = self.expr(init)?;
      let id = self.value(|id| Op::Bind {
        id,
        name: name.value.clone(),
        value,
      });
      Local::Value(id)
    };
    self.define(name, local)
  }

  fn parallel(&mut self, iter: &Iteration, inner: &Block) -> Result<()> {
    let Some(("parallel", call)) = intrinsic(&iter.iter) else {
      return Err(iter.iter.span.error("expected `tile::parallel(n)`"));
    };
    let [extent] = call.positional else {
      return Err(iter.iter.span.error("expected one parallel extent"));
    };
    if !plain(&call) {
      return Err(iter.iter.span.error("expected `tile::parallel(n)`"));
    }
    self.index(extent, Index::Width, "row width for the parallel loop")?;
    let saved = self.names.clone();
    let outer = std::mem::take(&mut self.body);
    let index = binding(&iter.pattern)?;
    self.define(index, Local::Index(Index::Column))?;
    self.in_loop = true;
    self.block(inner)?;
    self.in_loop = false;
    self.names = saved;
    let body = std::mem::replace(&mut self.body, outer);
    if !body.iter().any(|s| matches!(s, Op::Store { .. })) {
      return Err(inner.span.error("a parallel loop must write a buffer"));
    }
    self.body.push(Op::Parallel {
      index: index.value.clone(),
      body,
    });
    Ok(())
  }

  fn block(&mut self, body: &Block) -> Result<()> {
    for stmt in &body.stmts {
      match &stmt.value {
        StmtKind::Let { pattern, ty, init } => {
          let name = binding(pattern)?;
          self.bind(name, ty.as_ref(), init)?;
        }
        StmtKind::For(None, iter, inner) if !self.in_loop && iter.end.is_none() => {
          self.parallel(iter, inner)?;
        }
        StmtKind::For(..) => {
          return Err(
            stmt
              .span
              .error("use `for j in tile::parallel(n)` directly inside the launch"),
          );
        }
        StmtKind::AssignAccess(target, None, value) => {
          let slot = self.access(target)?;
          let value = self.expr(value)?;
          let to = self.memory.buffers[slot].name.clone();
          self.memory.access(&to, Access::Write, target.span)?;
          self.body.push(Op::Store { to, value });
        }
        StmtKind::Eval(expr) if !self.in_loop => self.copy(expr)?,
        _ => {
          return Err(
            stmt
              .span
              .error("expected a tile binding, parallel loop or indexed store"),
          );
        }
      }
    }
    if let Some(expr) = &body.tail {
      return Err(
        expr
          .span
          .error("a launch or parallel loop cannot return a value"),
      );
    }
    Ok(())
  }
}
