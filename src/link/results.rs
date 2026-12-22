//! Follow the two fields of a Result before unrelated temporaries start
//! sharing registers. A copy can be an alias, a mutable reassignment, or
//! one arm of a join, including the unchanged arm of map and map_err.

use super::{locals, retain, walk};
use crate::ir::{Function, Inst, Op, Program, Reg};
use std::collections::BTreeMap;

// Calling an immutable, capture-free function by a local name does not
// require the first-class closure convention. Prove the local is used
// only as a callee before tail recursion and register reuse.
pub(super) fn direct_calls(program: &mut Program) {
  let fallible = fallible_functions(program);
  if !fallible.contains(&true) {
    return;
  }
  for function in &mut program.functions {
    let mut candidates = BTreeMap::<Reg, usize>::new();
    walk(&mut function.body, &mut |inst| {
      if let Inst::Set(r, Op::Closure(id, captures)) = inst
        && *r as usize > function.params.len()
        && captures.is_empty()
        && fallible[*id]
      {
        candidates.insert(*r, *id);
      }
    });
    if candidates.is_empty() {
      continue;
    }
    walk(&mut function.body, &mut |inst| match inst {
      Inst::Set(r, Op::Closure(id, captures))
        if candidates.get(r) == Some(id) && captures.is_empty() => {}
      Inst::Set(out, Op::Invoke(_, args)) => {
        candidates.remove(out);
        for arg in args {
          candidates.remove(arg);
        }
      }
      _ => locals::registers(inst, |r| {
        candidates.remove(r);
      }),
    });
    if candidates.is_empty() {
      continue;
    }
    retain(
      &mut function.body,
      &|inst| !matches!(inst, Inst::Set(r, Op::Closure(..)) if candidates.contains_key(r)),
    );
    walk(&mut function.body, &mut |inst| {
      if let Inst::Set(out, Op::Invoke(f, args)) = inst
        && let Some(&id) = candidates.get(f)
      {
        *inst = Inst::Set(*out, Op::Call(id, std::mem::take(args)));
      }
    });
  }
}

fn fallible_functions(program: &Program) -> Vec<bool> {
  program
    .functions
    .iter()
    .map(|f| f.result.result_parts().is_some())
    .collect()
}

pub(super) fn identify(program: &mut Program) {
  let returns = fallible_functions(program);
  if !returns.contains(&true) {
    return;
  }
  for (id, function) in program.functions.iter_mut().enumerate() {
    identify_locals(function, &returns, returns[id]);
  }
}

fn identify_locals(function: &mut Function, returns: &[bool], fallible: bool) {
  let mut roots = Vec::new();
  walk(&mut function.body, &mut |inst| match inst {
    Inst::Set(dest, Op::Call(id, _)) if returns[*id] => roots.push(*dest),
    Inst::Return(value) if fallible => roots.push(*value),
    _ => (),
  });
  if roots.is_empty() {
    return;
  }

  // A two-field pack by itself is insufficient evidence. In particular
  // nullable values, ordinary pairs and user enums can share its layout.
  let n = function.locals as usize;
  let mut copies = vec![Vec::new(); n];
  let mut opaque = vec![false; n];
  opaque[..=function.params.len()].fill(true);
  walk(&mut function.body, &mut |inst| match inst {
    Inst::Set(_, Op::Call(id, _)) if returns[*id] => (),
    Inst::Set(_, Op::Pack(fields)) if fields.len() == 2 => (),
    Inst::Set(out, Op::Copy(value)) => {
      copies[*out as usize].push(*value);
      copies[*value as usize].push(*out);
    }
    Inst::Set(dest, _) | Inst::TryPython { error: dest, .. } | Inst::With(_, Some(dest), _) => {
      opaque[*dest as usize] = true;
    }
    _ => (),
  });

  let mut seen = vec![false; n];
  let mut pending = Vec::new();
  for root in roots {
    let first = function.result_slots.len();
    let mut eligible = true;
    pending.push(root);
    while let Some(reg) = pending.pop() {
      let index = reg as usize;
      if std::mem::replace(&mut seen[index], true) {
        continue;
      }
      eligible &= !opaque[index];
      function.result_slots.push(reg);
      pending.extend_from_slice(&copies[index]);
    }
    // A shared tail-recursion dispatcher can write values of unrelated
    // types into one argument. Leave mixed groups in their normal form.
    if !eligible {
      function.result_slots.truncate(first);
    }
  }
  function.result_slots.sort_unstable();
}
