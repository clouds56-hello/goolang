//! Turn direct tail recursion into loops before selecting a backend.
//!
//! For a mutually recursive group with matching result types, each member
//! becomes a small wrapper into a shared loop. Its state is the index of
//! the function whose body should run next. This avoids depending on host
//! recursion limits, including for tail calls behind short-circuit tests.

use crate::{
  ir::{Code, Function, Inst, Op, Program, Reg},
  syntax::Binary,
  types::Ty,
};
use std::collections::BTreeMap;

pub(super) fn lower(program: &mut Program) {
  let mut edges = vec![Vec::new(); program.functions.len()];
  let mut captured = vec![false; program.functions.len()];
  for (i, function) in program.functions.iter_mut().enumerate() {
    tail_edges(&mut function.body, &mut edges[i], &mut captured);
  }
  for (caller, targets) in edges.iter_mut().enumerate() {
    let f = &program.functions[caller];
    targets.retain(|id| {
      let g = &program.functions[*id];
      let (a, b) = (f.params.len(), g.params.len());
      // A shared dispatcher must never absorb a call across a target boundary.
      f.target == g.target
        && f.result == g.result
        && (a == b || a.max(b) <= super::MAX_EXPANDED_ARGS)
    });
  }
  for group in components(&edges) {
    if let [id] = group[..] {
      if edges[id].contains(&id) {
        let func = &mut program.functions[id];
        let mut body = std::mem::take(&mut func.body);
        redirect(&mut body, &BTreeMap::from([(id, 0)]), func.locals, None);
        func.locals += func.params.len() as Reg;
        func.body = vec![Inst::Loop(body)];
      }
    } else {
      dispatch(program, &group, group.iter().any(|&id| captured[id]));
    }
  }
}

// A generic call carrying key kinds or method tables builds its
// closure immediately before invoking it. Its target is as certain
// as a direct call. Calls through stored values stay indirect.
struct TailCall<'a> {
  id: usize,
  args: &'a [Reg],
  env: Option<Reg>,
}

fn tail_call(code: &[Inst]) -> Option<TailCall<'_>> {
  match code {
    [.., Inst::Set(dst, Op::Call(id, args)), Inst::Return(out)] if dst == out => Some(TailCall {
      id: *id,
      args,
      env: None,
    }),
    [
      ..,
      Inst::Set(env, Op::Closure(id, _)),
      Inst::Set(dst, Op::Invoke(f, args)),
      Inst::Return(out),
    ] if dst == out && f == env => Some(TailCall {
      id: *id,
      args,
      env: Some(*env),
    }),
    _ => None,
  }
}

// Pull a trailing return through copies and into both arms of the last
// conditional. A call followed by a conversion or arithmetic stays a call.
fn tail_edges(code: &mut Code, targets: &mut Vec<usize>, captured: &mut [bool]) {
  if let Some(Inst::Return(reg)) = code.last() {
    let mut result = *reg;
    code.pop();
    while let Some(Inst::Set(dst, Op::Copy(src))) = code.last()
      && result == *dst
    {
      result = *src;
      code.pop();
    }
    if let Some(Inst::If(_, yes, no)) = code.last_mut() {
      for arm in [yes, no] {
        if !matches!(arm.last(), Some(Inst::Return(_) | Inst::Trap(_))) {
          arm.push(Inst::Return(result));
        }
      }
    } else {
      code.push(Inst::Return(result));
      if let Some(call) = tail_call(code) {
        targets.push(call.id);
        captured[call.id] |= call.env.is_some();
      }
    }
  }
  // A continue inside a user loop targets that loop. Only transform
  // calls that can branch directly back to the new dispatch loop.
  for inst in code {
    if let Inst::If(_, yes, no) = inst {
      tail_edges(yes, targets, captured);
      tail_edges(no, targets, captured);
    }
  }
}

fn redirect(code: &mut Code, group: &BTreeMap<usize, i32>, scratch: Reg, state: Option<Reg>) {
  if let Some(call) = tail_call(code)
    && let Some(&target) = group.get(&call.id)
  {
    let args = call.args.to_vec();
    let env = call.env;
    code.truncate(code.len() - 2);
    // Parallel assignment is essential for calls such as swap(b, a).
    for (i, &source) in args.iter().enumerate() {
      code.push(Inst::Set(scratch + i as Reg, Op::Copy(source)));
    }
    if let Some(env) = env {
      code.push(Inst::Set(0, Op::Copy(env)));
    }
    for i in 0..args.len() as Reg {
      code.push(Inst::Set(1 + i, Op::Copy(scratch + i)));
    }
    if let Some(reg) = state {
      code.push(Inst::Set(reg, Op::Int(target)));
    }
    code.push(Inst::Continue);
  }
  for inst in code {
    if let Inst::If(_, yes, no) = inst {
      redirect(yes, group, scratch, state);
      redirect(no, group, scratch, state);
    }
  }
}

fn dispatch(program: &mut Program, members: &[usize], captured: bool) {
  let worker_id = program.functions.len();
  let first = &program.functions[members[0]];
  let mut params = members
    .iter()
    .map(|&id| &program.functions[id].params)
    .max_by_key(|params| params.len())
    .unwrap()
    .clone();
  // User-facing wrappers retain their exact signatures. Inside the private
  // loop every argument uses one Wasm word or one Python object. The state
  // selects a body that has already been checked against that argument type.
  for (i, param) in params.iter_mut().enumerate() {
    if members
      .iter()
      .any(|&id| program.functions[id].params.get(i) != Some(param))
    {
      *param = Ty::Param(i);
    }
  }
  let count = params.len() as Reg;
  params.push(Ty::I32);
  if captured {
    // A direct call to the worker starts with an empty environment.
    // Carry the wrapper's environment alongside its initial state.
    params.push(Ty::Param(params.len()));
  }
  let result = first.result.clone();
  let span = first.span;
  let group: BTreeMap<_, _> = members
    .iter()
    .enumerate()
    .map(|(i, id)| (*id, i as i32))
    .collect();
  let state = members
    .iter()
    .map(|&id| program.functions[id].locals)
    .max()
    .unwrap()
    .max(params.len() as Reg + 1);
  let test = state + 1;
  let scratch = state + 2;
  let mut cases = Vec::new();
  for (&id, &tag) in &group {
    let f = &mut program.functions[id];
    let mut body = std::mem::take(&mut f.body);
    redirect(&mut body, &group, scratch, Some(state));
    cases.push(Inst::Set(test, Op::Int(tag)));
    cases.push(Inst::Set(test, Op::Binary(Binary::Eq, state, test)));
    cases.push(Inst::If(test, body, vec![]));

    let arg = count + 1;
    let supplied = f.params.len() as Reg;
    let mut args = (1..=supplied).collect::<Vec<_>>();
    if supplied < count {
      // Only the entry wrapper needs padding. A redirected call writes
      // all arguments that the next case will read, before it runs.
      let pad = supplied + 1;
      f.body.push(Inst::Set(pad, Op::Unit));
      args.resize(count as usize, pad);
    }
    args.push(arg);
    if captured {
      args.push(0);
    }
    f.locals = arg + 2;
    f.body.extend([
      Inst::Set(arg, Op::Int(tag)),
      Inst::Set(arg + 1, Op::Call(worker_id, args)),
      Inst::Return(arg + 1),
    ]);
  }
  cases.push(Inst::Trap("invalid tail call state"));
  let mut body = vec![Inst::Set(state, Op::Copy(count + 1))];
  if captured {
    body.push(Inst::Set(0, Op::Copy(count + 2)));
  }
  body.push(Inst::Loop(cases));
  program.functions.push(Function {
    name: format!("$tail_group{worker_id}"),
    span,
    public: false,
    target: None,
    kernel: false,
    kernel_options: Default::default(),
    parameter_labels: vec![],
    python_defaults: Default::default(),
    python_method: false,
    python_error_formats: vec![],
    result_slots: vec![],
    hints: Default::default(),
    params,
    result,
    locals: scratch + count,
    body,
  });
}

/// Kosaraju's algorithm with explicit work stacks for large packages.
fn components(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
  let mut incoming = vec![vec![]; edges.len()];
  for (i, targets) in edges.iter().enumerate() {
    for &j in targets {
      incoming[j].push(i);
    }
  }
  let mut done = vec![false; edges.len()];
  let mut order = vec![];
  for root in 0..edges.len() {
    let mut stack = vec![(root, false)];
    while let Some((i, exiting)) = stack.pop() {
      if exiting {
        order.push(i);
      } else if !done[i] {
        done[i] = true;
        stack.push((i, true));
        stack.extend(edges[i].iter().map(|&j| (j, false)));
      }
    }
  }

  let mut groups = vec![];
  for root in order.into_iter().rev() {
    if !done[root] {
      continue;
    }
    let mut group = vec![];
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
      if done[i] {
        done[i] = false;
        group.push(i);
        stack.extend(&incoming[i]);
      }
    }
    groups.push(group);
  }
  groups
}
