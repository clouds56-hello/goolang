//! Local rewrites on SSA values, before any physical registers exist.
//! Only discard operations known to have no observable effects. An
//! unused call still runs, including one that returns a Result.

use super::*;

pub(super) fn run(f: &mut Function, signatures: &[types::Signature]) {
  results::recover(f);
  let definitions = propagate_copies(f);
  let mut targets = vec![None; f.values.len()];
  let mut copies = vec![None; f.values.len()];
  for block in &f.blocks {
    for i in &block.instructions {
      match (&i.operation, i.result) {
        (Operation::Eval(Op::Closure(id, captures)), Some(v))
          if captures.is_empty() && signatures[*id].result.result_parts().is_some() =>
        {
          targets[v as usize] = Some(*id);
        }
        (Operation::Eval(Op::Copy(src)), Some(v)) => copies[v as usize] = Some(*src),
        _ => {}
      }
    }
  }
  // Copy sources dominate their definitions. The constructor numbered
  // them in dominator preorder. At a real merge, retain the indirect call.
  for (id, source) in copies.iter().enumerate() {
    if let Some(src) = source {
      targets[id] = targets[*src as usize];
      // Preserve the distinct types of a representation-preserving copy
      // in SSA. If neither side can be reassigned, both can use the same
      // slot. Process the source first to coalesce chains of projections.
      let input = &f.values[*src as usize];
      let output = &f.values[id];
      if input.ty != output.ty
        && definitions[input.home as usize] == 1
        && definitions[output.home as usize] == 1
      {
        f.values[id].home = input.home;
      }
    }
  }
  let direct = |operation: &mut Operation| {
    if let Operation::Eval(op @ Op::Invoke(..)) = operation
      && let Op::Invoke(f, args) = op
      && let Some(id) = targets[*f as usize]
    {
      *op = Op::Call(id, std::mem::take(args));
    }
  };
  let mut uses = vec![0usize; f.values.len()];
  for block in &mut f.blocks {
    let mut count = |v: ValueId| uses[v as usize] += 1;
    for i in &mut block.instructions {
      direct(&mut i.operation);
      i.operation.inputs(&mut count);
    }
    if let Terminator::Invoke { operation, .. } = &mut block.terminator {
      direct(operation);
    }
    block.terminator.inputs(&mut count);
    for edge in block.terminator.edges() {
      edge.args.iter().copied().for_each(&mut count);
    }
  }

  // Drop unused aliases from the last definition back to the first.
  for id in (0..copies.len()).rev() {
    if uses[id] == 0
      && let Some(src) = copies[id]
    {
      uses[src as usize] -= 1;
    }
  }
  for block in &mut f.blocks {
    block.instructions.retain(|i| {
      let Some(v) = i.result else { return true };
      uses[v as usize] != 0
        || !(targets[v as usize].is_some()
          || matches!(
            i.operation,
            Operation::Eval(Op::Copy(_) | Op::Int(_) | Op::Bool(_) | Op::Unit)
          ))
    });
    if let Terminator::BranchResult { test, .. } = &mut block.terminator
      && let Some(v) = *test
      && uses[v as usize] == 1
      && block
        .instructions
        .last()
        .is_some_and(|i| i.result == Some(v))
    {
      *test = None;
      block.instructions.pop();
    }
  }
  renumber(f);
}

// Propagate a read of a mutable binding only until its home is written
// again. This preserves snapshots such as the first operand of
// f(x, { x = 2; x }). Cross-block references keep their defining copy.
fn propagate_copies(f: &mut Function) -> Vec<usize> {
  let homes = f.values.iter().map(|v| v.home).max().unwrap_or(0) as usize + 1;
  let mut definitions = vec![0usize; homes];
  let mut writes = vec![0usize; homes];
  let mut aliases = vec![None; f.values.len()];
  for v in &f.values {
    definitions[v.home as usize] += 1;
  }
  for (id, block) in f.blocks.iter_mut().enumerate() {
    let read = |v: &mut ValueId,
                aliases: &[Option<(usize, ValueId, usize)>],
                writes: &[usize],
                edge: bool| {
      if let Some((at, src, version)) = aliases[*v as usize] {
        let home = f.values[src as usize].home as usize;
        // Only forward into a goto from a single-definition home. All
        // destinations have multiple definitions, so moves cannot cycle.
        if id == at && writes[home] == version && (!edge || definitions[home] == 1) {
          *v = src;
        }
      }
    };
    for inst in &mut block.instructions {
      inst.operation.rename(|v| read(v, &aliases, &writes, false));
      if let Some(dest) = inst.result {
        let value = &f.values[dest as usize];
        if let Operation::Eval(Op::Copy(src)) = inst.operation {
          let source = &f.values[src as usize];
          // A result guard and its payload in a successor must keep
          // referring to the same SSA definition.
          if value.ty == source.ty && value.result_parts().is_none() {
            aliases[dest as usize] = Some((id, src, writes[source.home as usize]));
          }
        }
        writes[value.home as usize] += 1;
      }
    }
    block
      .terminator
      .rename(|v| read(v, &aliases, &writes, false));
    if let Terminator::Goto(edge) = &mut block.terminator {
      for arg in &mut edge.args {
        read(arg, &aliases, &writes, true);
      }
    }
  }
  definitions
}

fn renumber(f: &mut Function) {
  let mut ids = vec![ValueId::MAX; f.values.len()];
  let mut values = vec![];
  let mut define = |v: &mut ValueId| {
    let new = values.len() as ValueId;
    ids[*v as usize] = new;
    values.push(std::mem::replace(
      &mut f.values[*v as usize],
      Value {
        ty: Type::Word,
        home: 0,
      },
    ));
    *v = new;
  };
  for block in &mut f.blocks {
    for v in block.input.iter_mut().chain(&mut block.params) {
      define(v);
    }
    for inst in &mut block.instructions {
      if let Some(v) = &mut inst.result {
        define(v);
      }
    }
  }
  let rename = |v: &mut ValueId| *v = ids[*v as usize];
  for block in &mut f.blocks {
    for inst in &mut block.instructions {
      inst.operation.rename(rename);
    }
    block.terminator.rename(rename);
    for edge in block.terminator.edges_mut() {
      edge.args.iter_mut().for_each(rename);
    }
  }
  f.values = values;
}
