//! Identify the last use of straight-line Python temporaries on both hosts.
//! A candidate has a fresh handle, is used only to call into Python,
//! and is either overwritten or goes out of scope at a return. A copy,
//! container, Goo call or control-flow boundary cancels that proof.
use crate::ir::{Inst, Op, PythonOp, Reg};
use std::collections::BTreeMap;

// These operations always create a new Goo handle, even if a Python
// call returns an existing object. Next can yield an end marker instead.
fn fresh(op: &PythonOp) -> bool {
  matches!(
    op,
    PythonOp::BoxValue(_)
      | PythonOp::Imported(_)
      | PythonOp::Attribute(..)
      | PythonOp::Index(..)
      | PythonOp::Slice(..)
      | PythonOp::Iter(_)
      | PythonOp::Unary(..)
      | PythonOp::Binary(..)
      | PythonOp::Call { .. }
      | PythonOp::CallKeywords { .. }
      | PythonOp::Positional
      | PythonOp::Keywords
      | PythonOp::CallExpanded { .. }
      | PythonOp::Callback { .. }
  )
}

/// Only use outside local exception handlers and cleanup regions. A
/// failed instruction can otherwise leave the previous value observable.
pub(crate) fn releases(code: &[Inst]) -> BTreeMap<usize, Vec<Reg>> {
  let mut live = BTreeMap::<Reg, usize>::new();
  let mut release = BTreeMap::<usize, Vec<Reg>>::new();
  for (i, inst) in code.iter().enumerate() {
    match inst {
      Inst::Set(dst, op) => {
        if !live.is_empty() {
          // Python operations borrow the referent or acquire their own
          // references. Other operands could let the Goo handle escape.
          // A read of the destination itself precludes clearing it after
          // the write, which would clear the new value instead.
          super::locals::inputs(op, |reg| {
            if reg != *dst && matches!(op, Op::Python(_)) {
              if let Some(last) = live.get_mut(&reg) {
                *last = i;
              }
            } else {
              live.remove(&reg);
            }
          });
          if let Some(last) = live.remove(dst) {
            release.entry(last).or_default().push(*dst);
          }
        }
        if let Op::Python(op) = op
          && fresh(op)
        {
          live.insert(*dst, i);
        }
      }
      Inst::Return(result) => {
        live.remove(result);
        for (reg, last) in std::mem::take(&mut live) {
          release.entry(last).or_default().push(reg);
        }
      }
      _ => live.clear(),
    }
  }
  release
}

// Release a temporary mapping immediately after expansion. The callable
// itself must survive until dispatch, even when it is also the mapping.
pub(crate) fn take_mapping(last: &mut Vec<Reg>, function: Reg, mapping: Reg) -> bool {
  if mapping != function
    && let Some(index) = last.iter().position(|&slot| slot == mapping)
  {
    last.remove(index);
    return true;
  }
  false
}

// Calls can do foreign work in another frame. Nested loops poll on
// their own back edges. A loop of scalar operations needs no poll.
pub(crate) fn may_call(code: &[Inst]) -> bool {
  code.iter().any(|inst| match inst {
    Inst::Set(_, Op::Python(_) | Op::Call(..) | Op::Invoke(..))
    | Inst::With(..)
    | Inst::Finally(..)
    | Inst::TryPython { .. } => true,
    Inst::If(_, a, b) => may_call(a) || may_call(b),
    _ => false,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn python(dst: Reg, op: PythonOp) -> Inst {
    Inst::Set(dst, Op::Python(Box::new(op)))
  }

  fn item() -> Inst {
    python(2, PythonOp::Attribute(1, "item".into()))
  }

  #[test]
  fn last_python_use_precedes_reassignment_or_return() {
    let code = [
      item(),
      python(3, PythonOp::Repr(2)),
      python(4, PythonOp::Attribute(2, "value".into())),
      Inst::Set(2, Op::Int(7)),
      python(5, PythonOp::Repr(4)),
      Inst::Return(5),
    ];
    assert_eq!(
      releases(&code),
      BTreeMap::from([(2, vec![2]), (4, vec![4])])
    );
    // The input to an in-place operation has already been overwritten.
    let update = python(2, PythonOp::Attribute(2, "next".into()));
    assert!(releases(&[item(), update, Inst::Return(2)]).is_empty());
    assert!(releases(&[python(2, PythonOp::Next(1, 3)), Inst::Return(1)]).is_empty());
  }

  #[test]
  fn aliases_and_control_flow_stay_with_the_collector() {
    for op in [
      Op::Copy(2),
      Op::Pack(vec![1, 2]),
      Op::Closure(0, vec![2]),
      Op::Call(0, vec![1, 2]),
      Op::Invoke(1, vec![2]),
    ] {
      let code = [
        item(),
        Inst::Set(3, op),
        Inst::Set(2, Op::Unit),
        Inst::Return(3),
      ];
      assert!(releases(&code).is_empty());
    }
    let branch = Inst::If(1, vec![Inst::Return(2)], vec![]);
    assert!(releases(&[item(), branch, Inst::Return(1)]).is_empty());
    assert!(releases(&[item(), Inst::Push(1, 2), Inst::Return(1)]).is_empty());
    assert!(releases(&[item(), Inst::Return(2)]).is_empty());
    assert!(releases(&[item()]).is_empty());
  }

  #[test]
  fn numeric_loops_do_not_poll_for_python_references() {
    let nested = Inst::Loop(vec![item()]);
    assert!(!may_call(&[Inst::Set(1, Op::Int(1)), nested]));
    assert!(may_call(&[Inst::If(1, vec![item()], vec![])]));
    assert!(may_call(&[Inst::Set(1, Op::Call(0, vec![]))]));
  }
}
