//! Typed, single-assignment control flow between checking and slot allocation.
//!
//! Value and block IDs are local to one function. The checked operations
//! are shared with the backend IR, but every operand here is a value ID.
//! A block parameter defines a value selected by the incoming edge. It
//! also describes a loop-carried value without a special loop instruction.

mod build;
mod display;
mod dominance;
mod lower;
mod optimize;
mod results;
mod ssa;
mod types;
mod verify;

use crate::{
  Diagnostic,
  ir::{self, Op, Reg},
  types::Ty,
};
use serde::Serialize;
pub(crate) use types::Hints;

pub type ValueId = u32;
pub type BlockId = usize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Program {
  pub functions: Vec<Function>,
  pub entry: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Function {
  pub name: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub target: Option<crate::syntax::FunctionTarget>,
  pub result: Ty,
  pub values: Vec<Value>,
  /// Block zero takes the closure environment followed by the arguments.
  pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Value {
  pub ty: Type,
  // Each version of a virtual local and its join parameters have the
  // same home. Slot compaction happens after structured lowering.
  #[serde(skip)]
  home: Reg,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Type {
  Goo(Ty),
  Environment,
  /// Internal storage such as a cursor, erased field or temporary buffer.
  Word,
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
  /// Produced by the preceding invoke, Python entry or exception handler.
  /// Available on that successor alone.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub input: Option<ValueId>,
  pub params: Vec<ValueId>,
  pub instructions: Vec<Instruction>,
  pub terminator: Terminator,
}

#[derive(Clone, Debug, Serialize)]
pub struct Instruction {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub result: Option<ValueId>,
  pub operation: Operation,
}

#[derive(Clone, Debug, Serialize)]
pub enum Operation {
  Eval(Op),
  /// Projection and forwarding are guarded by a known Result arm.
  ResultPayload {
    result: ValueId,
    failed: bool,
  },
  ForwardResult {
    result: ValueId,
    failed: bool,
  },
  Push(ValueId, ValueId),
  PushByte(ValueId, ValueId),
  PushBuffer(ValueId, ValueId, goo_runtime::TextSource),
  CheckIndex(ValueId, ValueId),
  RequirePosition(ValueId),
  Write(ValueId),
  /// No machine read. A guarded projection or pending transfer has
  /// no value along the inactive edge.
  Inactive,
}

#[derive(Clone, Debug, Serialize)]
pub struct Edge {
  pub target: BlockId,
  pub args: Vec<ValueId>,
}

impl Edge {
  fn new(target: BlockId) -> Self {
    Self {
      target,
      args: vec![],
    }
  }
}

/// Which transfer to resume after a shared cleanup. Loop numbers count
/// from the outermost loop so nested cleanup regions can relay them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Exit {
  Normal,
  Return,
  Break(usize),
  Continue(usize),
  Unwind,
}

#[derive(Clone, Debug, Serialize)]
pub struct Continuation {
  pub reason: Exit,
  /// None returns or unwinds out of this function.
  pub edge: Option<Edge>,
}

#[derive(Clone, Debug, Serialize)]
pub enum Terminator {
  Goto(Edge),
  Branch {
    condition: ValueId,
    yes: Edge,
    no: Edge,
  },
  BranchResult {
    result: ValueId,
    /// Keep a discriminator evaluated before intervening work.
    #[serde(skip_serializing_if = "Option::is_none")]
    test: Option<ValueId>,
    err: Edge,
    ok: Edge,
  },
  Break {
    skip: usize,
    target: Edge,
  },
  Continue {
    skip: usize,
    target: Edge,
  },
  Return {
    value: ValueId,
    cleanup: Option<Edge>,
  },
  /// The Err edge supplies the enclosing error, independent of the
  /// successful type of the original call.
  Propagate {
    result: ValueId,
    cleanup: Option<Edge>,
  },
  Trap {
    message: &'static str,
    unwind: Option<Edge>,
  },
  /// A potentially throwing operation inside a protected region. A
  /// Goo Err follows the normal edge as a value until inspected.
  Invoke {
    operation: Box<Operation>,
    normal: Edge,
    unwind: Edge,
  },
  EnterPython {
    manager: ValueId,
    body: Edge,
    unwind: Option<Edge>,
  },
  Catch {
    filter: Ty,
    handler: Edge,
    unwind: Option<Edge>,
  },
  ExitPython(Vec<Continuation>),
  Resume(Vec<Continuation>),
  Unreachable,
}

impl Operation {
  fn produces_value(&self) -> bool {
    matches!(
      self,
      Self::Eval(_) | Self::Inactive | Self::ResultPayload { .. } | Self::ForwardResult { .. }
    )
  }

  fn rename(&mut self, mut f: impl FnMut(&mut ValueId)) {
    match self {
      Self::Eval(op) => crate::link::visit_inputs(op, f),
      Self::ResultPayload { result, .. } | Self::ForwardResult { result, .. } => f(result),
      Self::Write(x) | Self::RequirePosition(x) => f(x),
      Self::Push(a, b)
      | Self::PushByte(a, b)
      | Self::PushBuffer(a, b, _)
      | Self::CheckIndex(a, b) => {
        f(a);
        f(b);
      }
      Self::Inactive => {}
    }
  }

  fn inputs(&self, mut f: impl FnMut(ValueId)) {
    match self {
      Self::Eval(op) => crate::link::inputs(op, f),
      Self::ResultPayload { result, .. } | Self::ForwardResult { result, .. } => f(*result),
      Self::Write(x) | Self::RequirePosition(x) => f(*x),
      Self::Push(a, b)
      | Self::PushByte(a, b)
      | Self::PushBuffer(a, b, _)
      | Self::CheckIndex(a, b) => {
        f(*a);
        f(*b);
      }
      Self::Inactive => {}
    }
  }
}

impl Terminator {
  fn rename(&mut self, mut f: impl FnMut(&mut ValueId)) {
    match self {
      Self::Invoke { operation, .. } => operation.rename(f),
      Self::Branch { condition, .. } => f(condition),
      Self::BranchResult { result, test, .. } => {
        f(result);
        if let Some(value) = test {
          f(value);
        }
      }
      Self::Return { value, .. } | Self::Propagate { result: value, .. } => f(value),
      Self::EnterPython { manager, .. } => f(manager),
      _ => {}
    }
  }

  fn inputs(&self, mut f: impl FnMut(ValueId)) {
    match self {
      Self::Branch { condition, .. } => f(*condition),
      Self::BranchResult { result, test, .. } => {
        f(*result);
        if let Some(value) = test {
          f(*value);
        }
      }
      Self::Return { value, .. } | Self::Propagate { result: value, .. } => f(*value),
      Self::EnterPython { manager, .. } => f(*manager),
      Self::Invoke { operation, .. } => operation.inputs(f),
      _ => {}
    }
  }
}

// Keep the same order for graph analysis and edge argument construction.
macro_rules! successors {
  ($name:ident, $iter:ident, $($mut:tt)?) => {
    impl Terminator {
      pub fn $name(&$($mut)? self) -> impl Iterator<Item = &$($mut)? Edge> {
        let mut routes = None;
        let (first, second) = match self {
          Self::Goto(e) | Self::Break { target: e, .. } | Self::Continue { target: e, .. } => (Some(e), None),
          Self::Branch { yes, no, .. } => (Some(yes), Some(no)),
          Self::BranchResult { err, ok, .. } => (Some(err), Some(ok)),
          Self::Invoke { normal, unwind, .. } => (Some(normal), Some(unwind)),
          Self::EnterPython { body, unwind, .. } => (Some(body), unwind.$iter().next()),
          Self::Catch { handler, unwind, .. } => (Some(handler), unwind.$iter().next()),
          Self::Return { cleanup, .. } | Self::Propagate { cleanup, .. } => (cleanup.$iter().next(), None),
          Self::Trap { unwind, .. } => (unwind.$iter().next(), None),
          Self::ExitPython(items) | Self::Resume(items) => {
            routes = Some(items);
            (None, None)
          }
          Self::Unreachable => (None, None),
        };
        first.into_iter().chain(second)
          .chain(routes.into_iter().flatten().filter_map(|r| r.edge.$iter().next()))
      }
    }
  };
}

successors!(edges, iter,);
successors!(edges_mut, iter_mut, mut);

pub(crate) fn lower(
  program: &mut ir::Program,
  mut inspect: Option<&mut Program>,
) -> Result<(), Diagnostic> {
  if let Some(mir) = inspect.as_deref_mut() {
    mir.entry = program.entry;
  }
  let signatures = types::signatures(program);
  let arities = signatures
    .iter()
    .map(|sig| sig.params.len())
    .collect::<Vec<_>>();
  for (source, signature) in program.functions.iter_mut().zip(&signatures) {
    let (blocks, layout) = build::graph(std::mem::take(&mut source.body));
    let types = types::infer(source, signature, &blocks, &signatures);
    let error = |message: String| {
      source
        .span
        .error(format!("invalid MIR for `{}`: {message}", source.name))
    };
    let mut graph = ssa::construct(source, signature, blocks, types).map_err(error)?;
    graph.check_targets(&arities).map_err(error)?;
    optimize::run(&mut graph, &signatures);
    graph.verify().map_err(error)?;
    graph.check_targets(&arities).map_err(error)?;
    lower::check_moves(&graph, source.locals).map_err(error)?;
    if let Some(mir) = inspect.as_deref_mut() {
      mir.functions.push(graph.clone());
    }
    source.body = lower::structured(graph, layout, &mut source.locals);
  }
  Ok(())
}
