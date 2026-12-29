//! Pruned SSA construction. Place parameters at iterated dominance
//! frontiers only where the old local is live on entry. Rename both
//! instructions and outgoing arguments along the dominator tree.

use super::{dominance::Dominance, *};

#[derive(Default)]
struct Sites {
  defs: Vec<BlockId>,
  reads: Vec<BlockId>,
}

fn parameters(
  blocks: &mut [Block],
  locals: usize,
  dom: &Dominance,
) -> Result<Vec<Vec<Reg>>, String> {
  let mut sites: Vec<_> = (0..locals).map(|_| Sites::default()).collect();
  for (id, block) in blocks.iter().enumerate() {
    let read = |sites: &mut [Sites], reg: Reg| {
      let s = &mut sites[reg as usize];
      if s.defs.last() != Some(&id) && s.reads.last() != Some(&id) {
        s.reads.push(id);
      }
    };
    for &r in block.params.iter().chain(&block.input) {
      sites[r as usize].defs.push(id);
    }
    for inst in &block.instructions {
      inst.operation.inputs(|r| read(&mut sites, r));
      if let Some(r) = inst.result {
        let defs = &mut sites[r as usize].defs;
        if defs.last() != Some(&id) {
          defs.push(id);
        }
      }
    }
    block.terminator.inputs(|r| read(&mut sites, r));
  }
  let frontier = dom.frontiers();
  let mut params = vec![vec![]; blocks.len()];
  let mut inactive = vec![];
  // Stamp work sets by local number instead of clearing them for every
  // definition. Most checked temporaries already have one dominating def.
  let mut defines = vec![usize::MAX; blocks.len()];
  let mut live = defines.clone();
  let mut placed = defines.clone();
  for (
    reg,
    Sites {
      mut defs,
      mut reads,
    },
  ) in sites.into_iter().enumerate()
  {
    if reads.is_empty()
      || (defs.len() == 1
        && reads
          .iter()
          .all(|&r| r != defs[0] && dom.dominates(defs[0], r)))
    {
      continue;
    }
    if defs.is_empty() {
      return Err(format!("virtual local {reg} has no definition"));
    }
    for &id in &defs {
      defines[id] = reg;
    }
    while let Some(id) = reads.pop() {
      if live[id] != reg {
        live[id] = reg;
        reads.extend(
          dom.predecessors[id]
            .iter()
            .copied()
            .filter(|&p| defines[p] != reg),
        );
      }
    }
    let mut merged = false;
    while let Some(id) = defs.pop() {
      for &join in &frontier[id] {
        if live[join] == reg && placed[join] != reg {
          merged = true;
          placed[join] = reg;
          params[join].push(reg as Reg);
          if defines[join] != reg {
            defs.push(join);
          }
        }
      }
    }
    if live[0] == reg {
      // Guarded projections and saved transfers have no payload on
      // inactive paths. Keep this explicit, never emit a load for it.
      if !merged {
        return Err(format!("read before definition of virtual local {reg}"));
      }
      inactive.push(Instruction {
        result: Some(reg as Reg),
        operation: Operation::Inactive,
      });
    }
  }
  if !inactive.is_empty() {
    inactive.append(&mut blocks[0].instructions);
    blocks[0].instructions = inactive;
  }
  Ok(params)
}

struct Names {
  types: Vec<Type>,
  values: Vec<Value>,
  current: Vec<ValueId>,
  saved: Vec<(Reg, ValueId)>,
}

impl Names {
  fn define(&mut self, home: Reg) -> ValueId {
    let id = self.values.len() as ValueId;
    let index = home as usize;
    self.values.push(Value {
      home,
      ty: self.types[index].clone(),
    });
    self.saved.push((home, self.current[index]));
    self.current[index] = id;
    id
  }

  fn restore(&mut self, start: usize) {
    for (r, old) in self.saved.drain(start..).rev() {
      self.current[r as usize] = old;
    }
  }
}

pub(super) fn construct(
  source: &ir::Function,
  signature: &types::Signature,
  mut blocks: Vec<Block>,
  types: Vec<Type>,
) -> Result<Function, String> {
  let dom = Dominance::new(&blocks)?;
  blocks[0].params = (0..=signature.params.len() as Reg).collect();
  let params = parameters(&mut blocks, types.len(), &dom)?;
  let mut names = Names {
    current: vec![ValueId::MAX; types.len()],
    types,
    values: vec![],
    saved: vec![],
  };
  let mut stack = vec![(0, None)];
  while let Some((id, saved)) = stack.pop() {
    if let Some(start) = saved {
      names.restore(start);
      continue;
    }
    stack.push((id, Some(names.saved.len())));
    stack.extend(dom.children[id].iter().rev().map(|&child| (child, None)));
    let block = &mut blocks[id];
    block.input = block.input.map(|r| names.define(r));
    block.params.extend_from_slice(&params[id]);
    for param in &mut block.params {
      *param = names.define(*param);
    }
    for inst in &mut block.instructions {
      inst.operation.rename(|r| *r = names.current[*r as usize]);
      inst.result = inst.result.map(|r| names.define(r));
    }
    block.terminator.rename(|r| *r = names.current[*r as usize]);
    for edge in block.terminator.edges_mut() {
      edge.args = params[edge.target]
        .iter()
        .map(|&r| names.current[r as usize])
        .collect();
    }
  }
  let graph = Function {
    name: source.name.clone(),
    target: source.target,
    result: signature.result.clone(),
    values: names.values,
    blocks,
  };
  graph.verify_with(&dom)?;
  Ok(graph)
}
