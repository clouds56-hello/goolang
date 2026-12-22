//! Compute immediate dominators in reverse postorder. The tree intervals
//! give constant-time dominance tests, including on loop backedges.

use super::*;

pub(super) struct Dominance {
  pub predecessors: Vec<Vec<BlockId>>,
  parent: Vec<BlockId>,
  pub children: Vec<Vec<BlockId>>,
  first: Vec<usize>,
  end: Vec<usize>,
}

impl Dominance {
  pub fn new(blocks: &[Block]) -> Result<Self, String> {
    let count = blocks.len();
    if count == 0 {
      return Err("missing entry block".into());
    }
    let mut predecessors = vec![vec![]; count];
    for (from, block) in blocks.iter().enumerate() {
      for edge in block.terminator.edges() {
        let to = edge.target;
        if to == 0 || to >= count {
          return Err(format!("invalid edge bb{from} -> bb{to}"));
        }
        predecessors[to].push(from);
      }
    }

    let mut order = Vec::with_capacity(count);
    let mut stack = vec![(0, false)];
    let mut seen = vec![false; count];
    while let Some((id, leaving)) = stack.pop() {
      if leaving {
        order.push(id);
      } else if !std::mem::replace(&mut seen[id], true) {
        stack.push((id, true));
        stack.extend(blocks[id].terminator.edges().map(|e| (e.target, false)));
      }
    }
    if order.len() != count {
      let dead = seen.iter().position(|&live| !live).unwrap();
      return Err(format!("unreachable block bb{dead}"));
    }
    order.reverse();
    let mut rank = vec![0; count];
    for (i, &id) in order.iter().enumerate() {
      rank[id] = i;
    }
    let mut parent = vec![usize::MAX; count];
    parent[0] = 0;
    let mut changed = true;
    while changed {
      changed = false;
      for &id in &order[1..] {
        let mut incoming = predecessors[id]
          .iter()
          .copied()
          .filter(|&p| parent[p] != usize::MAX);
        let mut a = incoming.next().unwrap();
        for mut b in incoming {
          while a != b {
            if rank[a] > rank[b] {
              a = parent[a];
            } else {
              b = parent[b];
            }
          }
        }
        if parent[id] != a {
          parent[id] = a;
          changed = true;
        }
      }
    }
    let mut children = vec![vec![]; count];
    for id in 1..count {
      children[parent[id]].push(id);
    }
    let mut first = vec![0; count];
    let mut end = vec![0; count];
    let mut index = 0;
    stack.push((0, false));
    while let Some((id, leaving)) = stack.pop() {
      if leaving {
        end[id] = index;
      } else {
        first[id] = index;
        index += 1;
        stack.push((id, true));
        stack.extend(children[id].iter().map(|&child| (child, false)));
      }
    }
    Ok(Self {
      predecessors,
      parent,
      children,
      first,
      end,
    })
  }

  pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
    self.first[a] <= self.first[b] && self.first[b] < self.end[a]
  }

  pub fn frontiers(&self) -> Vec<Vec<BlockId>> {
    let mut result: Vec<Vec<BlockId>> = vec![vec![]; self.parent.len()];
    for (join, incoming) in self.predecessors.iter().enumerate() {
      if incoming.len() < 2 {
        continue;
      }
      for &from in incoming {
        let mut id = from;
        while id != self.parent[join] && result[id].last() != Some(&join) {
          result[id].push(join);
          id = self.parent[id];
        }
      }
    }
    result
  }
}
