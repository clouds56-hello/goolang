//! Shape-check expressions and schedule a loop for each live reduction,
//! followed by one store. Intermediate values stay inside the kernel.
use super::*;
use goo_runtime::Scalar;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize)]
pub(super) struct Graph {
  nodes: Vec<Node>,
  stages: Vec<Stage>,
}

#[derive(Debug, Clone, Serialize)]
struct Stage {
  /// The reduction result slot or the final output expression.
  root: usize,
  /// Values to materialize for one column, in topological order.
  values: Vec<usize>,
}

#[derive(Debug, Clone, Serialize)]
struct Node {
  lanes: bool,
  #[serde(flatten)]
  op: Op,
}

impl Node {
  fn shape(&self) -> &'static str {
    if self.lanes { "Tile" } else { "float" }
  }

  fn matches(&self, ty: Input) -> bool {
    matches!(
      (self.lanes, ty),
      (true, Input::Tile) | (false, Input::Float)
    )
  }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
  Tile {
    slot: usize,
  },
  Row {
    slot: usize,
  },
  Float {
    slot: usize,
  },
  Literal {
    value: f32,
  },
  Unary {
    method: &'static str,
    input: usize,
  },
  Binary {
    method: &'static str,
    lhs: usize,
    rhs: usize,
  },
  Reduce {
    method: &'static str,
    input: usize,
  },
}

#[derive(Default)]
struct Builder {
  bindings: BTreeMap<String, usize>,
  nodes: Vec<Node>,
}

impl Graph {
  pub(super) fn check(signature: &Signature, body: &Block) -> Result<Self> {
    let mut builder = Builder::default();
    let mut scalars = 0;
    for (index, (name, input)) in signature.parameters.iter().enumerate() {
      let slot = index - scalars;
      let op = match input {
        Input::Tile => Op::Tile { slot },
        Input::Row => Op::Row { slot },
        Input::Float => {
          scalars += 1;
          Op::Float { slot: scalars - 1 }
        }
      };
      builder.bindings.insert(name.clone(), index);
      builder.push(*input != Input::Float, op);
    }
    let (statements, tail) = match (&body.tail, body.stmts.split_last()) {
      (Some(tail), _) => (&body.stmts[..], tail.as_ref()),
      (None, Some((last, rest))) if let StmtKind::Return(Some(value)) = &last.value => {
        (rest, value)
      }
      _ => return Err(body.span.error("expected a tile result expression")),
    };
    for stmt in statements {
      let StmtKind::Let { pattern, ty, init } = &stmt.value else {
        return Err(
          stmt
            .span
            .error("expected an immutable `let` or the final expression of a tile kernel"),
        );
      };
      let name = binding(pattern)?;
      let value = builder.expr(init)?;
      if let Some(ty) = ty
        && !builder.nodes[value].matches(Input::parse(ty)?)
      {
        let shape = builder.nodes[value].shape();
        return Err(
          ty.span
            .error(format!("expected `{shape}` for this tile expression")),
        );
      }
      builder
        .bindings
        .insert(name.local_key().into_owned(), value);
    }
    let value = builder.expr(tail)?;
    let nodes = builder.nodes;
    if !nodes[value].matches(signature.result) {
      let found = nodes[value].shape();
      return Err(tail.span.error(format!(
        "tile result has shape `{found}`, which disagrees with the signature"
      )));
    }
    // Reductions are barriers. Mark just the ones feeding the output.
    let mut stages = vec![stage(&nodes, value)];
    let mut needed = BTreeSet::from_iter(stages[0].values.iter().copied());
    for (id, node) in nodes.iter().enumerate().rev() {
      if let Op::Reduce { input, .. } = node.op
        && needed.contains(&id)
      {
        let mut reduction = stage(&nodes, input);
        reduction.root = id;
        needed.extend(&reduction.values);
        stages.push(reduction);
      }
    }
    stages.reverse();
    Ok(Self { nodes, stages })
  }
}

fn stage(nodes: &[Node], root: usize) -> Stage {
  let mut pending = vec![root];
  let mut values = BTreeSet::new();
  while let Some(index) = pending.pop() {
    if !values.insert(index) {
      continue;
    }
    match nodes[index].op {
      Op::Binary { lhs, rhs, .. } => pending.extend([lhs, rhs]),
      Op::Unary { input, .. } => pending.push(input),
      _ => (),
    }
  }
  Stage {
    root,
    values: values.into_iter().collect(),
  }
}

impl Builder {
  fn push(&mut self, lanes: bool, op: Op) -> usize {
    let id = self.nodes.len();
    self.nodes.push(Node { lanes, op });
    id
  }

  fn expr(&mut self, expr: &Expr) -> Result<usize> {
    use ExprKind::*;
    let id = match &expr.value {
      Var(name) => {
        let key = name.local_key();
        *self.bindings.get(key.as_ref()).ok_or_else(|| {
          name
            .span
            .error(format!("unknown tile value `{}`", name.value))
        })?
      }
      Literal(Scalar::Float(bits)) => {
        let value = f64::from_bits(*bits) as f32;
        if !value.is_finite() {
          return Err(
            expr
              .span
              .error("tile literal is outside the finite float32 range"),
          );
        }
        self.push(false, Op::Literal { value })
      }
      Int(n) => self.push(false, Op::Literal { value: *n as f32 }),
      Unary(crate::syntax::Unary::Neg, arg) => {
        let input = self.expr(arg)?;
        self.push(
          self.nodes[input].lanes,
          Op::Unary {
            method: "neg",
            input,
          },
        )
      }
      Binary(op, a, b) => {
        use crate::syntax::Binary::*;
        let method = match op {
          Add => "add",
          Sub => "sub",
          Mul => "mul",
          Div => "div",
          _ => {
            return Err(
              expr
                .span
                .error("unsupported tile operator, expected +, -, * or /"),
            );
          }
        };
        let lhs = self.expr(a)?;
        let rhs = self.expr(b)?;
        self.push(
          self.nodes[lhs].lanes || self.nodes[rhs].lanes,
          Op::Binary { method, lhs, rhs },
        )
      }
      Call(callee, args) if args.is_empty() => {
        let Field(base, name) = &callee.value else {
          return Err(unsupported(expr.span));
        };
        let input = self.expr(base)?;
        let lanes = self.nodes[input].lanes;
        let method = [
          "sum", "mean", "max", "min", "exp", "log", "sqrt", "rsqrt", "abs", "tanh",
        ]
        .into_iter()
        .find(|&s| s == name.value)
        .ok_or_else(|| {
          name
            .span
            .error(format!("unknown tile operation `{}`", name.value))
        })?;
        if matches!(method, "sum" | "mean" | "max" | "min") {
          if !lanes {
            return Err(
              name
                .span
                .error("a tile reduction needs a vector, found a scalar"),
            );
          }
          self.push(false, Op::Reduce { method, input })
        } else {
          self.push(lanes, Op::Unary { method, input })
        }
      }
      _ => return Err(unsupported(expr.span)),
    };
    Ok(id)
  }
}

fn unsupported(span: Span) -> Diagnostic {
  span
    .error("unsupported expression in a tile kernel")
    .help("Use tile arithmetic or a method such as `x.sum()`. Keep Python calls on the host.")
}
