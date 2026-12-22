//! Check the graph independently of its construction and layout.

use super::{dominance::Dominance, *};

impl Program {
  pub fn verify(&self) -> Result<(), String> {
    if self.entry.is_some_and(|id| id >= self.functions.len()) {
      return Err("invalid entry function".into());
    }
    let arities = self
      .functions
      .iter()
      .map(|f| {
        f.blocks
          .first()
          .map_or(0, |b| b.params.len().saturating_sub(1))
      })
      .collect::<Vec<_>>();
    for f in &self.functions {
      f.verify()?;
      f.check_targets(&arities)?;
    }
    Ok(())
  }
}

impl Function {
  /// Validate single definition, dominance, edge arguments, guarded
  /// Result operations and exceptional inputs. Includes instruction
  /// order within each block.
  pub fn verify(&self) -> Result<(), String> {
    let dom = Dominance::new(&self.blocks)?;
    self.verify_with(&dom)
  }

  pub(super) fn check_targets(&self, arities: &[usize]) -> Result<(), String> {
    let check = |op: &Operation| {
      let id = match op {
        Operation::Eval(Op::Call(id, _) | Op::Closure(id, _)) => *id,
        Operation::Eval(Op::Python(op)) => match &**op {
          ir::PythonOp::Callback { adapter, .. } => *adapter,
          _ => return Ok(()),
        },
        _ => return Ok(()),
      };
      let Some(&arity) = arities.get(id) else {
        return Err(format!("unknown function {id}"));
      };
      if let Operation::Eval(Op::Call(_, args)) = op
        && args.len() != arity
      {
        return Err(format!(
          "call to function {id} supplies {} arguments, expected {arity}",
          args.len()
        ));
      }
      Ok(())
    };
    for block in &self.blocks {
      for inst in &block.instructions {
        check(&inst.operation)?;
      }
      if let Terminator::Invoke { operation, .. } = &block.terminator {
        check(operation)?;
      }
    }
    Ok(())
  }

  pub(super) fn verify_with(&self, dom: &Dominance) -> Result<(), String> {
    let mut defs = vec![None; self.values.len()];
    let mut tags = vec![None; self.values.len()];
    let mut inactive = vec![false; self.values.len()];
    for (id, block) in self.blocks.iter().enumerate() {
      let mut define = |v: ValueId, position: usize| {
        let Some(slot) = defs.get_mut(v as usize) else {
          return Err(format!("bb{id} defines unknown value %{v}"));
        };
        if slot.replace((id, position)).is_some() {
          return Err(format!("multiple definitions of %{v}"));
        }
        Ok(())
      };
      for &v in block.params.iter().chain(&block.input) {
        define(v, 0)?;
      }
      for (index, inst) in block.instructions.iter().enumerate() {
        if inst.operation.produces_value() != inst.result.is_some() {
          return Err(format!("invalid operation result in bb{id}"));
        }
        if let Some(v) = inst.result {
          define(v, index + 1)?;
          match inst.operation {
            Operation::Eval(Op::ResultTag(result)) => tags[v as usize] = Some(result),
            Operation::Inactive => inactive[v as usize] = true,
            _ => {}
          }
        }
      }
    }
    if let Some(v) = defs.iter().position(Option::is_none) {
      return Err(format!("missing definition of %{v}"));
    }
    let entry = &self.blocks[0];
    let value = |v: ValueId| &self.values[v as usize];
    if entry.input.is_some()
      || entry
        .params
        .first()
        .is_none_or(|&v| value(v).ty != Type::Environment)
    {
      return Err("missing entry environment".into());
    }
    let arms = results::arms(&self.blocks);
    for (id, block) in self.blocks.iter().enumerate() {
      let check = |v: ValueId, use_at: usize, edge: bool| {
        let Some(&Some((at, position))) = defs.get(v as usize) else {
          return Err(format!("bb{id} uses unknown value %{v}"));
        };
        if !dom.dominates(at, id) || (at == id && position >= use_at) {
          return Err(format!("%{v} does not dominate its use in bb{id}"));
        }
        if !edge && inactive[v as usize] {
          return Err(format!("bb{id} reads inactive value %{v}"));
        }
        Ok(())
      };
      let mut result = Ok(());
      for (i, inst) in block.instructions.iter().enumerate() {
        inst.operation.inputs(|v| {
          if result.is_ok() {
            result = check(v, i + 1, false);
          }
        });
      }
      block.terminator.inputs(|v| {
        if result.is_ok() {
          result = check(v, usize::MAX, false);
        }
      });
      result?;
      for (index, edge) in block.terminator.edges().enumerate() {
        let to = edge.target;
        let target = &self.blocks[to];
        let input = target.input.is_some();
        let wants_input = index == 0
          && match &block.terminator {
            Terminator::Invoke { operation, .. } => operation.produces_value(),
            Terminator::EnterPython { .. } => input,
            Terminator::CatchPython { .. } => true,
            _ => false,
          };
        if input != wants_input || (input && dom.predecessors[to].len() != 1) {
          return Err(format!("invalid implicit input on bb{id} -> bb{to}"));
        }
        if edge.args.len() != target.params.len() {
          return Err(format!(
            "bb{id} -> bb{to} supplies {} arguments, expected {}",
            edge.args.len(),
            target.params.len()
          ));
        }
        for (&arg, &param) in edge.args.iter().zip(&target.params) {
          check(arg, usize::MAX, true)?;
          if value(arg).ty != value(param).ty {
            return Err(format!(
              "type mismatch for %{arg} -> %{param} on bb{id} -> bb{to}"
            ));
          }
        }
      }
      for inst in &block.instructions {
        self.check_operation(id, inst.result, &inst.operation, arms[id])?;
      }
      match &block.terminator {
        Terminator::Branch { condition, .. } => {
          if !matches!(
            value(*condition).ty,
            Type::Goo(Ty::Bool | Ty::I32) | Type::Word
          ) {
            return Err(format!("invalid branch condition in bb{id}"));
          }
        }
        Terminator::BranchResult { result, test, .. } => {
          if value(*result).result_parts().is_none()
            || test.is_some_and(|v| tags[v as usize] != Some(*result))
          {
            return Err(format!("invalid Result guard in bb{id}"));
          }
        }
        Terminator::Propagate { result, .. } => {
          if arms[id] != Some((*result, true))
            || self
              .result
              .result_parts()
              .is_none_or(|(_, error)| value(*result).payload(true) != Some(error))
          {
            return Err(format!("invalid error propagation in bb{id}"));
          }
        }
        Terminator::Return { value: v, .. } => {
          check_scalar(&value(*v).ty, &self.result, id)?;
        }
        Terminator::Invoke {
          normal, operation, ..
        } => {
          self.check_operation(id, self.blocks[normal.target].input, operation, arms[id])?;
        }
        Terminator::Resume(routes) | Terminator::ExitPython(routes) => {
          let mut reasons = std::collections::BTreeSet::new();
          for route in routes {
            if !reasons.insert(route.reason)
              || (route.edge.is_none() && !matches!(route.reason, Exit::Return | Exit::Unwind))
            {
              return Err(format!("invalid cleanup continuation in bb{id}"));
            }
          }
          if !reasons.contains(&Exit::Unwind) {
            return Err(format!("missing cleanup unwind in bb{id}"));
          }
        }
        _ => {}
      }
    }
    Ok(())
  }

  fn check_operation(
    &self,
    id: BlockId,
    dest: Option<ValueId>,
    op: &Operation,
    arm: Option<(ValueId, bool)>,
  ) -> Result<(), String> {
    let Some(v) = dest else { return Ok(()) };
    let output = &self.values[v as usize];
    let value = |v: ValueId| &self.values[v as usize];
    match *op {
      Operation::ResultPayload { result, failed } | Operation::ForwardResult { result, failed } => {
        let Some(ty) = value(result).payload(failed) else {
          return Err(format!("expected a Result in bb{id}"));
        };
        if arm != Some((result, failed)) {
          return Err(format!("unguarded Result arm in bb{id}"));
        }
        if matches!(op, Operation::ResultPayload { .. }) {
          check_scalar(&output.ty, ty, id)?;
        } else if output.payload(failed) != Some(ty) {
          return Err(format!("incompatible Result arm in bb{id}"));
        }
      }
      Operation::Eval(Op::MakeResult { failed, payload }) => {
        let Some(ty) = output.payload(failed) else {
          return Err(format!("invalid Result constructor in bb{id}"));
        };
        check_scalar(&value(payload).ty, ty, id)?;
      }
      Operation::Eval(Op::ResultTag(source)) if value(source).result_parts().is_none() => {
        return Err(format!("expected a Result tag in bb{id}"));
      }
      Operation::Inactive if id != 0 => {
        return Err(format!("inactive value outside entry in bb{id}"));
      }
      _ => {}
    }
    Ok(())
  }
}

// The checker handles nominal, generic and transparent conversions.
// Scalar contracts have no erased type parameters or hidden layouts.
fn check_scalar(found: &Type, expected: &Ty, id: BlockId) -> Result<(), String> {
  if let Type::Goo(ty) = found
    && ty.scalar().is_some()
    && expected.scalar().is_some()
    && ty != expected
  {
    return Err(format!("expected {expected}, found {ty} in bb{id}"));
  }
  Ok(())
}
