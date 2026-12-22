//! Use the checked nominal type and the defining SSA values to recover
//! Result operations. A two-field pack alone is never sufficient evidence.

use super::*;

impl Value {
  pub(super) fn result_parts(&self) -> Option<(&Ty, &Ty)> {
    match &self.ty {
      Type::Goo(ty) => ty.result_parts(),
      _ => None,
    }
  }

  pub(super) fn payload(&self, failed: bool) -> Option<&Ty> {
    let (ok, err) = self.result_parts()?;
    Some(if failed { err } else { ok })
  }
}

// The arm is known up to the next join. In particular a fallthrough
// after a returning Err arm has only the Ok predecessor.
pub(super) fn arms(blocks: &[Block]) -> Vec<Option<(ValueId, bool)>> {
  let mut incoming = vec![0; blocks.len()];
  let mut arms = vec![None; blocks.len()];
  for block in blocks {
    for edge in block.terminator.edges() {
      incoming[edge.target] += 1;
    }
    if let Terminator::BranchResult {
      result, err, ok, ..
    } = &block.terminator
    {
      arms[err.target] = Some((*result, true));
      arms[ok.target] = Some((*result, false));
    }
  }
  for (arm, count) in arms.iter_mut().zip(incoming) {
    if count != 1 {
      *arm = None;
    }
  }
  arms
}

pub(super) fn recover(f: &mut Function) {
  let mut variants = vec![None; f.values.len()];
  let mut tags = vec![None; f.values.len()];
  let mut inputs = Vec::with_capacity(f.blocks.len());
  let mut passed = vec![false; f.values.len()];
  for block in &f.blocks {
    inputs.push(block.input);
    for edge in block.terminator.edges() {
      for &arg in &edge.args {
        passed[arg as usize] = true;
      }
    }
    for inst in &block.instructions {
      if let Some(dest) = inst.result {
        match inst.operation {
          Operation::Eval(Op::Int(n @ (0 | 1))) => variants[dest as usize] = Some(n == 1),
          Operation::Eval(Op::ResultTag(r)) if f.values[r as usize].result_parts().is_some() => {
            tags[dest as usize] = Some(r);
          }
          _ => {}
        }
      }
    }
  }
  for block in &mut f.blocks {
    if let Terminator::Branch { condition, yes, no } = &block.terminator
      && let Some(result) = tags[*condition as usize]
    {
      block.terminator = Terminator::BranchResult {
        result,
        test: Some(*condition),
        err: yes.clone(),
        ok: no.clone(),
      };
    }
  }
  let arms = arms(&f.blocks);
  for (block, arm) in f.blocks.iter_mut().zip(arms) {
    let mut rewrite = |dest: Option<ValueId>, operation: &mut Operation| {
      let (Some(dest), Operation::Eval(op)) = (dest, &*operation) else {
        return;
      };
      let output = &f.values[dest as usize];
      if let Op::Pack(fields) = op
        && let [tag, payload] = fields.as_slice()
        && let Some(failed) = variants[*tag as usize]
        && output.result_parts().is_some()
      {
        *operation = Operation::Eval(Op::MakeResult {
          failed,
          payload: *payload,
        });
        return;
      }
      let Some((result, failed)) = arm else { return };
      let payload = f.values[result as usize].payload(failed).unwrap();
      match op {
        Op::Field(source, 1) if *source == result => {
          *operation = Operation::ResultPayload { result, failed };
          if output.ty == Type::Word && !passed[dest as usize] {
            f.values[dest as usize].ty = Type::Goo(payload.clone());
          }
        }
        Op::Copy(source) if *source == result && output.payload(failed) == Some(payload) => {
          *operation = Operation::ForwardResult { result, failed };
        }
        _ => {}
      }
    };
    for inst in &mut block.instructions {
      rewrite(inst.result, &mut inst.operation);
    }
    if let Terminator::Invoke {
      operation, normal, ..
    } = &mut block.terminator
    {
      rewrite(inputs[normal.target], operation);
    }
    if let Some((result, true)) = arm
      && let Terminator::Return { value, cleanup } = &block.terminator
      && *value == result
      && let Some((_, error)) = f.result.result_parts()
      && f.values[result as usize].payload(true) == Some(error)
    {
      block.terminator = Terminator::Propagate {
        result,
        cleanup: cleanup.clone(),
      };
    }
  }
}
