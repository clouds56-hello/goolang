//! Destroy SSA into virtual locals. All versions of one source local
//! share a home. An assignment folded into a goto is materialized on
//! that edge. The emitters implement cleanup dispatch structurally.

use super::{
  build::{Layout, Part, Region},
  *,
};
use ir::{Code, Inst};

struct Lower<'a> {
  values: Vec<Value>,
  blocks: Vec<Block>,
  ids: Vec<Option<BlockId>>,
  locals: &'a mut Reg,
}

// This is a constraint of the structured emitters, separate from SSA
// validity. A conditional or exceptional edge cannot execute a move
// here. On a goto, sequential copies must implement simultaneous entry
// to the successor without overwriting an argument still to be read.
pub(super) fn check_moves(f: &Function, locals: Reg) -> Result<(), String> {
  if f.blocks.len() == 1 {
    return Ok(());
  }
  let home = |v: ValueId| f.values[v as usize].home as usize;
  let mut written = vec![usize::MAX; locals as usize];
  for (id, block) in f.blocks.iter().enumerate() {
    for edge in block.terminator.edges() {
      for (&arg, &param) in edge.args.iter().zip(&f.blocks[edge.target].params) {
        let (src, dest) = (home(arg), home(param));
        if written[src] == id || written[dest] == id {
          return Err(format!("overlapping edge copies in bb{id}"));
        }
        if src != dest {
          if !matches!(block.terminator, Terminator::Goto(_)) {
            return Err(format!("unplaced copy on bb{id} -> bb{}", edge.target));
          }
          written[dest] = id;
        }
      }
    }
  }
  Ok(())
}

pub(super) fn structured(f: Function, layout: Layout, locals: &mut Reg) -> Code {
  Lower {
    values: f.values,
    blocks: f.blocks,
    ids: layout.ids,
    locals,
  }
  .region(layout.parts)
}

impl Lower<'_> {
  fn home(&self, value: ValueId) -> Reg {
    self.values[value as usize].home
  }

  fn input(&self, block: BlockId) -> Option<Reg> {
    self.blocks[block].input.map(|v| self.home(v))
  }

  fn emit(&self, code: &mut Code, result: Option<ValueId>, mut op: Operation) {
    op.rename(|v| *v = self.home(*v));
    code.push(match op {
      Operation::Inactive => return,
      Operation::Eval(Op::Copy(src)) if self.home(result.unwrap()) == src => return,
      Operation::Eval(op) => Inst::Set(self.home(result.unwrap()), op),
      Operation::ResultPayload { result: src, .. } => {
        Inst::Set(self.home(result.unwrap()), Op::Field(src, 1))
      }
      Operation::ForwardResult { result: src, .. } => {
        Inst::Set(self.home(result.unwrap()), Op::Copy(src))
      }
      Operation::Write(v) => Inst::Write(v),
      Operation::RequirePosition(v) => Inst::RequirePosition(v),
      Operation::Push(a, b) => Inst::Push(a, b),
      Operation::PushByte(a, b) => Inst::PushByte(a, b),
      Operation::PushBuffer(a, b, source) => Inst::PushBuffer(a, b, source),
      Operation::CheckIndex(a, b) => Inst::CheckIndex(a, b),
    });
  }

  fn region(&mut self, parts: Vec<Part>) -> Code {
    let mut code = vec![];
    for Part(source, region) in parts {
      let id = self.ids[source].unwrap();
      let block = &mut self.blocks[id];
      let term = std::mem::replace(&mut block.terminator, Terminator::Unreachable);
      for inst in std::mem::take(&mut block.instructions) {
        self.emit(&mut code, inst.result, inst.operation);
      }
      if let Terminator::Goto(edge) = &term {
        for (&arg, &param) in edge.args.iter().zip(&self.blocks[edge.target].params) {
          let (src, dest) = (self.home(arg), self.home(param));
          if src != dest {
            code.push(Inst::Set(dest, Op::Copy(src)));
          }
        }
      }
      match (term, region) {
        (Terminator::Branch { condition, .. }, Region::If(a, b)) => {
          code.push(Inst::If(
            self.home(condition),
            self.region(a),
            self.region(b),
          ));
        }
        (Terminator::BranchResult { result, test, .. }, Region::If(err, ok)) => {
          let test = if let Some(value) = test {
            self.home(value)
          } else {
            let reg = *self.locals;
            *self.locals += 1;
            code.push(Inst::Set(reg, Op::ResultTag(self.home(result))));
            reg
          };
          code.push(Inst::If(test, self.region(err), self.region(ok)));
        }
        (Terminator::EnterPython { manager, body, .. }, Region::With(inner)) => {
          code.push(Inst::With(
            self.home(manager),
            self.input(body.target),
            self.region(inner),
          ));
        }
        (Terminator::Goto(_), Region::Finally(body, cleanup)) => {
          code.push(Inst::Finally(self.region(body), self.region(cleanup)));
        }
        (Terminator::Goto(_), Region::Try(body, handler, filter)) => {
          let body = self.region(body);
          if let Some(Part(first, _)) = handler.first() {
            let error = self.input(self.ids[*first].unwrap()).unwrap();
            code.push(Inst::Catch {
              filter,
              body,
              error,
              handler: self.region(handler),
            });
          } else {
            code.extend(body);
          }
        }
        (Terminator::Goto(_), Region::Loop(body)) => code.push(Inst::Loop(self.region(body))),
        (Terminator::Goto(_), Region::Straight) => {}
        (
          Terminator::Invoke {
            operation, normal, ..
          },
          Region::Straight,
        ) => {
          self.emit(&mut code, self.blocks[normal.target].input, *operation);
        }
        (
          Terminator::Return { value, .. } | Terminator::Propagate { result: value, .. },
          Region::Straight,
        ) => code.push(Inst::Return(self.home(value))),
        (Terminator::Trap { message, .. }, Region::Straight) => code.push(Inst::Trap(message)),
        (Terminator::Break { skip, .. }, Region::Straight) => {
          code.push(if skip == 0 {
            Inst::Break
          } else {
            Inst::BreakTo(skip)
          });
        }
        (Terminator::Continue { skip, .. }, Region::Straight) => {
          code.push(if skip == 0 {
            Inst::Continue
          } else {
            Inst::ContinueTo(skip)
          });
        }
        (Terminator::Unreachable, Region::Straight) => {}
        _ => unreachable!("inconsistent structured layout"),
      }
    }
    code
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn legal_ssa_can_still_need_parallel_or_conditional_moves() {
    let (_, _, mut program) = crate::Package::single(
      "pub fn swap(flag: bool, x: i32, y: i32) -> i32 {
        let mut a = x;
        let mut b = y;
        if flag { a = y; b = x; }
        a - b
      }",
    )
    .check_with_mir()
    .unwrap();
    let f = &mut program.functions[0];
    let slots = f.values.iter().map(|v| v.home).max().unwrap() + 1;
    check_moves(f, slots).unwrap();
    // The false arm currently passes a and b in their original slots.
    let Terminator::Branch { condition, yes, no } = &f.blocks[0].terminator else {
      panic!()
    };
    let (flag, moved, same) = (*condition, yes.target, no.target);
    let mut cycle = f.clone();
    cycle.blocks[same]
      .terminator
      .edges_mut()
      .next()
      .unwrap()
      .args
      .swap(0, 1);
    cycle.verify().unwrap();
    assert!(
      check_moves(&cycle, slots)
        .unwrap_err()
        .contains("overlapping")
    );
    let edge = f.blocks[moved].terminator.edges().next().unwrap().clone();
    f.blocks[moved].terminator = Terminator::Branch {
      condition: flag,
      yes: edge.clone(),
      no: edge,
    };
    f.verify().unwrap();
    assert!(check_moves(f, slots).unwrap_err().contains("unplaced"));
  }
}
