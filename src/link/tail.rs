//! Turn direct tail recursion into loops before selecting a backend.
//!
//! For a mutually recursive group with matching signatures, each member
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
    for (i, function) in program.functions.iter_mut().enumerate() {
        tail_edges(&mut function.body, &mut edges[i]);
    }
    for (caller, targets) in edges.iter_mut().enumerate() {
        let f = &program.functions[caller];
        targets.retain(|id| {
            let g = &program.functions[*id];
            f.params == g.params && f.result == g.result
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
            dispatch(program, &group);
        }
    }
}

// Pull a trailing return through copies and into both arms of the last
// conditional. A call followed by a conversion or arithmetic stays a call.
fn tail_edges(code: &mut Code, targets: &mut Vec<usize>) {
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
            if let Some(Inst::Set(dst, Op::Call(id, _))) = code.last()
                && result == *dst
            {
                targets.push(*id);
            }
            code.push(Inst::Return(result));
        }
    }
    // A continue inside a user loop targets that loop. Only transform
    // calls that can branch directly back to the new dispatch loop.
    for inst in code {
        if let Inst::If(_, yes, no) = inst {
            tail_edges(yes, targets);
            tail_edges(no, targets);
        }
    }
}

fn redirect(code: &mut Code, group: &BTreeMap<usize, i32>, scratch: Reg, state: Option<Reg>) {
    if let [.., Inst::Set(dst, Op::Call(id, args)), Inst::Return(reg)] = code.as_slice()
        && dst == reg
        && let Some(&target) = group.get(id)
    {
        let args = args.clone();
        code.truncate(code.len() - 2);
        // Parallel assignment is essential for calls such as swap(b, a).
        for (i, &source) in args.iter().enumerate() {
            code.push(Inst::Set(scratch + i as Reg, Op::Copy(source)));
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

fn dispatch(program: &mut Program, members: &[usize]) {
    let worker_id = program.functions.len();
    let first = &program.functions[members[0]];
    let mut params = first.params.clone();
    let count = params.len() as Reg;
    params.push(Ty::I32);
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
        .max(count + 2);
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
        f.locals = arg + 2;
        f.body = vec![
            Inst::Set(arg, Op::Int(tag)),
            Inst::Set(arg + 1, Op::Call(worker_id, (1..=arg).collect())),
            Inst::Return(arg + 1),
        ];
    }
    cases.push(Inst::Trap("invalid tail call state"));
    program.functions.push(Function {
        name: format!("tail_group_{worker_id}"),
        span,
        public: false,
        params,
        result,
        locals: scratch + count,
        body: vec![Inst::Set(state, Op::Copy(count + 1)), Inst::Loop(cases)],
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
