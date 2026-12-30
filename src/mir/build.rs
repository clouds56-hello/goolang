//! Split structured regions into a graph. Keep only the nesting of block
//! IDs for targets that need structured code. No operation is duplicated.

use super::*;
use ir::{Code, Inst};
use std::collections::BTreeMap;

pub(super) struct Layout {
  pub parts: Vec<Part>,
  // Map construction IDs to dense IDs after removing unreachable joins.
  pub ids: Vec<Option<BlockId>>,
}

pub(super) struct Part(pub BlockId, pub Region);

pub(super) enum Region {
  Straight,
  If(Vec<Part>, Vec<Part>),
  Loop(Vec<Part>),
  Finally(Vec<Part>, Vec<Part>),
  With(Vec<Part>),
  Try(Vec<Part>, Vec<Part>, Ty),
}

struct Loop {
  head: BlockId,
  after: BlockId,
  depth: usize,
}

struct Cleanup {
  block: BlockId,
  routes: BTreeMap<Exit, Option<BlockId>>,
}

#[derive(Default)]
struct Builder {
  blocks: Vec<Block>,
  live: Vec<bool>,
  loops: Vec<Loop>,
  cleanups: Vec<Cleanup>,
  unwind: Option<BlockId>,
}

pub(super) fn graph(code: Code) -> (Vec<Block>, Layout) {
  let mut b = Builder::default();
  let entry = b.block(None);
  b.live[entry] = true;
  let parts = b.sequence(entry, code, None);
  let mut next = 0;
  let ids: Vec<_> = b
    .live
    .iter()
    .map(|&live| {
      live.then(|| {
        next += 1;
        next - 1
      })
    })
    .collect();
  let mut blocks = Vec::with_capacity(next);
  for (mut block, live) in b.blocks.into_iter().zip(b.live) {
    if live {
      for edge in block.terminator.edges_mut() {
        edge.target = ids[edge.target].unwrap();
      }
      blocks.push(block);
    }
  }
  (blocks, Layout { parts, ids })
}

impl Builder {
  fn block(&mut self, input: Option<Reg>) -> BlockId {
    let id = self.blocks.len();
    self.blocks.push(Block {
      input,
      params: vec![],
      instructions: vec![],
      terminator: Terminator::Unreachable,
    });
    self.live.push(false);
    id
  }

  fn end(&mut self, at: BlockId, term: Terminator) {
    for edge in term.edges() {
      self.live[edge.target] = true;
    }
    self.blocks[at].terminator = term;
  }

  // Every crossed cleanup sees the same pending transfer. A return
  // saves its value before running the first cleanup.
  fn route(&mut self, reason: Exit, depth: usize, mut to: Option<BlockId>) -> Option<Edge> {
    for scope in &mut self.cleanups[depth..] {
      scope.routes.insert(reason, to);
      to = Some(scope.block);
    }
    to.map(Edge::new)
  }

  fn loop_exit(&mut self, skip: usize, again: bool) -> Terminator {
    let index = self.loops.len() - 1 - skip;
    let frame = &self.loops[index];
    let (reason, to) = if again {
      (Exit::Continue(index), frame.head)
    } else {
      (Exit::Break(index), frame.after)
    };
    let target = self.route(reason, frame.depth, Some(to)).unwrap();
    if again {
      Terminator::Continue { skip, target }
    } else {
      Terminator::Break { skip, target }
    }
  }

  fn sequence(&mut self, mut at: BlockId, code: Code, next: Option<BlockId>) -> Vec<Part> {
    let mut parts = vec![];
    for inst in code {
      if !self.live[at] {
        return parts;
      }
      let mut region = Region::Straight;
      let mut following = None;
      let term = match inst {
        Inst::If(condition, yes, no) => {
          let a = (!yes.is_empty()).then(|| self.block(None));
          let b = (!no.is_empty()).then(|| self.block(None));
          let join = self.block(None);
          self.end(
            at,
            Terminator::Branch {
              condition,
              yes: Edge::new(a.unwrap_or(join)),
              no: Edge::new(b.unwrap_or(join)),
            },
          );
          let yes = a.map_or_else(Vec::new, |id| self.sequence(id, yes, Some(join)));
          let no = b.map_or_else(Vec::new, |id| self.sequence(id, no, Some(join)));
          region = Region::If(yes, no);
          following = Some(join);
          None
        }
        Inst::Loop(code) => {
          let head = self.block(None);
          let after = self.block(None);
          self.end(at, Terminator::Goto(Edge::new(head)));
          self.loops.push(Loop {
            head,
            after,
            depth: self.cleanups.len(),
          });
          region = Region::Loop(self.sequence(head, code, Some(head)));
          self.loops.pop();
          following = Some(after);
          None
        }
        Inst::Catch {
          filter,
          body,
          error,
          handler,
        } => {
          let start = self.block(None);
          let catch = self.block(None);
          let recover = self.block(Some(error));
          let after = self.block(None);
          self.end(at, Terminator::Goto(Edge::new(start)));
          let outer = self.unwind.replace(catch);
          let body = self.sequence(start, body, Some(after));
          self.unwind = outer;
          if self.live[catch] {
            self.end(
              catch,
              Terminator::Catch {
                filter: filter.clone(),
                handler: Edge::new(recover),
                unwind: outer.map(Edge::new),
              },
            );
          }
          region = Region::Try(body, self.sequence(recover, handler, Some(after)), filter);
          following = Some(after);
          None
        }
        Inst::Finally(body, cleanup) => {
          let (inner, after) = self.protect(at, body, None, cleanup);
          region = inner;
          following = Some(after);
          None
        }
        Inst::With(manager, binding, body) => {
          let (inner, after) = self.protect(at, body, Some((manager, binding)), vec![]);
          region = inner;
          following = Some(after);
          None
        }
        Inst::Break => Some(self.loop_exit(0, false)),
        Inst::BreakTo(skip) => Some(self.loop_exit(skip, false)),
        Inst::Continue => Some(self.loop_exit(0, true)),
        Inst::ContinueTo(skip) => Some(self.loop_exit(skip, true)),
        Inst::Return(value) => Some(Terminator::Return {
          value,
          cleanup: self.route(Exit::Return, 0, None),
        }),
        Inst::Trap(message) => Some(Terminator::Trap {
          message,
          unwind: self.unwind.map(Edge::new),
        }),
        other => {
          let (result, operation) = match other {
            Inst::Set(r, op) => (Some(r), Operation::Eval(op)),
            Inst::Push(x, y) => (None, Operation::Push(x, y)),
            Inst::PushByte(x, y) => (None, Operation::PushByte(x, y)),
            Inst::PushBuffer(x, y, source) => (None, Operation::PushBuffer(x, y, source)),
            Inst::CheckIndex(i, n) => (None, Operation::CheckIndex(i, n)),
            Inst::RequirePosition(x) => (None, Operation::RequirePosition(x)),
            Inst::Write(x) => (None, Operation::Write(x)),
            _ => unreachable!(),
          };
          if let Some(unwind) = self.unwind
            && !matches!(
              operation,
              Operation::Eval(
                Op::Unit
                  | Op::Bool(_)
                  | Op::Int(_)
                  | Op::Str(_)
                  | Op::TilePlan(_)
                  | Op::Copy(_)
                  | Op::ResultTag(_)
              )
            )
          {
            let normal = self.block(result);
            following = Some(normal);
            Some(Terminator::Invoke {
              operation: Box::new(operation),
              normal: Edge::new(normal),
              unwind: Edge::new(unwind),
            })
          } else {
            self.blocks[at]
              .instructions
              .push(Instruction { result, operation });
            continue;
          }
        }
      };
      if let Some(term) = term {
        self.end(at, term);
      }
      parts.push(Part(at, region));
      let Some(id) = following else { return parts };
      at = id;
    }
    if self.live[at] {
      if let Some(to) = next {
        self.end(at, Terminator::Goto(Edge::new(to)));
      }
      parts.push(Part(at, Region::Straight));
    }
    parts
  }

  fn protect(
    &mut self,
    at: BlockId,
    body: Code,
    python: Option<(Reg, Option<Reg>)>,
    cleanup: Code,
  ) -> (Region, BlockId) {
    let start = self.block(python.and_then(|(_, binding)| binding));
    let pad = self.block(None);
    let resume = self.block(None);
    let after = self.block(None);
    let outer = self.unwind.replace(pad);
    let enter = match python {
      Some((manager, _)) => Terminator::EnterPython {
        manager,
        body: Edge::new(start),
        unwind: outer.map(Edge::new),
      },
      None => Terminator::Goto(Edge::new(start)),
    };
    self.end(at, enter);
    self.cleanups.push(Cleanup {
      block: pad,
      routes: BTreeMap::new(),
    });
    let normal = self.block(None);
    let inner = self.sequence(start, body, Some(normal));
    self.unwind = outer;
    let mut routes = self.cleanups.pop().unwrap().routes;
    if self.live[normal] {
      self.end(normal, Terminator::Goto(Edge::new(pad)));
      routes.insert(Exit::Normal, Some(after));
    }
    // Python __exit__ can suppress an exception, or raise its own.
    if python.is_some() {
      routes.insert(Exit::Normal, Some(after));
    }
    routes.insert(Exit::Unwind, outer);
    let routes = routes
      .into_iter()
      .map(|(reason, target)| Continuation {
        reason,
        edge: target.map(Edge::new),
      })
      .collect();
    let region = if python.is_some() {
      if self.live[pad] {
        self.end(pad, Terminator::ExitPython(routes));
      }
      Region::With(inner)
    } else {
      let cleanup = self.sequence(pad, cleanup, Some(resume));
      if self.live[resume] {
        self.end(resume, Terminator::Resume(routes));
      }
      Region::Finally(inner, cleanup)
    };
    (region, after)
  }
}
