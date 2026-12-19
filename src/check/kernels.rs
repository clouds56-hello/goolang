//! Validate marked functions before linking. An unused declaration must
//! obey the same rules as a kernel selected by a host or another package.
use super::*;
use goo_runtime::{Kind, Operation, Scalar};

pub(super) fn validate(functions: &[Function]) -> Result<()> {
  if !functions.iter().any(|f| f.kernel) {
    return Ok(());
  }
  // Remove leaves first. An iterative traversal handles long chains of
  // calls without using the host's call stack.
  let mut callers = vec![Vec::new(); functions.len()];
  let mut pending = vec![0usize; functions.len()];
  let mut leaves = Vec::new();
  for (id, f) in functions.iter().enumerate().filter(|(_, f)| f.kernel) {
    let mut calls = Vec::new();
    if let Err(reason) = block(&f.body, functions, &mut calls) {
      return Err(f.span.error(reason).help("Keep the kernel to float arithmetic, comparisons, branches and direct calls to other kernels."));
    }
    pending[id] = calls.len();
    if calls.is_empty() {
      leaves.push(id);
    }
    for callee in calls {
      callers[callee].push(id);
    }
  }
  while let Some(id) = leaves.pop() {
    for &caller in &callers[id] {
      pending[caller] -= 1;
      if pending[caller] == 0 {
        leaves.push(caller);
      }
    }
  }
  if let Some(id) = pending.iter().position(|&count| count != 0) {
    return Err(
      functions[id]
        .span
        .error("a kernel cannot depend on a recursive call"),
    );
  }
  Ok(())
}

fn block(
  code: &[Inst],
  functions: &[Function],
  calls: &mut Vec<usize>,
) -> std::result::Result<(), &'static str> {
  use Operation::*;
  for inst in code {
    match inst {
      Inst::Set(
        _,
        Op::Copy(_)
        | Op::Unit
        | Op::Bool(_)
        | Op::Unary(Unary::Not, _)
        | Op::Scalar(Scalar::Float(_)),
      )
      | Inst::Return(_) => (),
      Inst::If(_, yes, no) => {
        block(yes, functions, calls)?;
        block(no, functions, calls)?;
      }
      Inst::Set(_, Op::Apply(p, ..))
        if p.lhs == Kind::Float
          && p.rhs.is_none_or(|kind| kind == Kind::Float)
          && matches!(
            p.op,
            Add | Sub | Mul | Neg | Abs | Eq | Ne | Lt | Le | Gt | Ge
          ) => {}
      Inst::Set(_, Op::Call(id, _)) if functions[*id].kernel => calls.push(*id),
      Inst::Set(_, Op::Call(..) | Op::Invoke(..)) => {
        return Err("a kernel can call only other kernels");
      }
      Inst::With(..) | Inst::Finally(..) => {
        return Err("context managers are not supported in an elementwise kernel");
      }
      Inst::Loop(_) => return Err("loops are not supported in an elementwise kernel"),
      _ => return Err("unsupported operation in an elementwise kernel"),
    }
  }
  Ok(())
}
