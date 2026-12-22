//! A constrained function has the same source parameters as an unbounded
//! one. Its closure captures a table of unbound methods per type parameter.
//! A T stays a T, even inside another aggregate or a nested callback.

use super::*;
use crate::resolve::{InterfaceBound, Signature};
use references::Resolved;

const MAX_BOUND_DEPTH: usize = 32;

// Only share registers within a single specialization. Two methods can
// need the same nested table. Sharing avoids expanding a diamond of
// constrained methods into an exponentially large instruction sequence.
#[derive(Default)]
pub(in crate::check) struct MethodTables {
  depth: usize,
  entries: BTreeMap<(Ty, Ty), Option<Reg>>,
}

pub(in crate::check) struct Requirement {
  receiver: Ty,
  contract: Ty,
}

pub(super) fn specialize(
  bounds: &[InterfaceBound],
  types: &Substitution,
  span: Span,
) -> Result<Vec<Requirement>> {
  let mut required = Vec::with_capacity(bounds.len());
  for bound in bounds {
    let missing = || {
      span.error(format!(
        "cannot infer all type arguments for bound {}",
        bound.contract
      ))
    };
    let receiver = types.get(&bound.slot).ok_or_else(missing)?.clone();
    let contract = substitute(&bound.contract, types, span)?.ok_or_else(missing)?;
    contract.validate(false, span)?;
    required.push(Requirement { receiver, contract });
  }
  Ok(required)
}

fn key(slot: usize) -> String {
  format!("$bound{slot}")
}

impl Builder<'_, '_> {
  // The internal name cannot be written in Goo. Using the ordinary local
  // machinery lets a lambda capture exactly the tables it actually needs.
  pub(in crate::check) fn bind_bounds(&mut self, sig: &Signature<'_>) -> Vec<Reg> {
    let mut tables = Vec::with_capacity(sig.bounds.len());
    for (index, rule) in sig.bounds.iter().enumerate() {
      let name = Ident::from_local_key(key(rule.slot), sig.name.span);
      let value = self.value(rule.contract.clone(), Op::Field(0, index as u32 + 1));
      tables.push(value.reg);
      self.bind(&name, value, false);
    }
    self.bind_evidence(sig, &mut tables);
    tables
  }

  pub(in crate::check) fn bound_contract(&self, ty: &Ty) -> Option<&Ty> {
    let Ty::Param(index) = ty else { return None };
    self.vars.get(&key(*index)).map(|binding| &binding.value.ty)
  }

  pub(in crate::check) fn type_label(&self, ty: &Ty) -> String {
    if let Ty::Param(index) = ty
      && let Some(bound) = self.bound_contract(ty)
      && let Some(name) = self.generics.get(*index)
    {
      return format!("{} (bound by {bound})", name.value);
    }
    ty.to_string()
  }

  pub(super) fn bound_operation(&mut self, index: usize, slot: usize, span: Span) -> Result<Reg> {
    let table = self.read(&Ident::from_local_key(key(index), span))?;
    Ok(self.op(Op::Field(table.reg, slot as u32)))
  }

  // A bound can infer an item type from a known receiver. Resolve each
  // receiver once, allowing later parameters to supply earlier ones.
  pub(in crate::check) fn infer_bounds(
    &self,
    bounds: &[InterfaceBound],
    types: &mut Substitution,
    span: Span,
  ) -> Result<()> {
    if bounds.is_empty() {
      return Ok(());
    }
    let mut pending: Vec<_> = bounds
      .iter()
      .filter(|rule| rule.contract.has_param())
      .collect();
    while !pending.is_empty() {
      let before = pending.len();
      let mut next = Vec::new();
      for rule in pending {
        if let Some(receiver) = types.get(&rule.slot).cloned() {
          self.infer_interface(&rule.contract, &receiver, types, span)?;
        } else {
          next.push(rule);
        }
      }
      if next.len() == before {
        break;
      }
      pending = next;
    }
    Ok(())
  }

  pub(super) fn method_tables(
    &mut self,
    requirements: &[Requirement],
    span: Span,
  ) -> Result<Vec<Reg>> {
    let tables = requirements
      .iter()
      .map(|requirement| self.table_for(requirement, span))
      .collect();
    if self.tables.depth == 0 {
      self.tables.entries.clear();
    }
    tables
  }

  fn table_for(&mut self, requirement: &Requirement, span: Span) -> Result<Reg> {
    let Requirement { receiver, contract } = requirement;
    if let Ty::Param(slot) = receiver
      && self.bound_contract(receiver) == Some(contract)
    {
      return Ok(self.read(&Ident::from_local_key(key(*slot), span))?.reg);
    }
    // A method satisfying one bound can itself be a generic method.
    // Guard cycles and type-growing chains before following another one.
    let pair = (receiver.clone(), contract.clone());
    if let Some(entry) = self.tables.entries.get(&pair) {
      return entry.ok_or_else(|| {
        span.error(format!(
          "cyclic interface requirement: {receiver} needs {contract}"
        ))
      });
    }
    if self.tables.depth >= MAX_BOUND_DEPTH {
      return Err(span.error("interface requirements are nested too deeply"));
    }
    self.tables.entries.insert(pair.clone(), None);
    self.tables.depth += 1;
    let table = self.method_table(receiver, contract, span);
    self.tables.depth -= 1;
    let reg = table?;
    self.tables.entries.insert(pair, Some(reg));
    Ok(reg)
  }

  fn method_table(&mut self, receiver: &Ty, contract: &Ty, span: Span) -> Result<Reg> {
    let Ty::Interface(key, args) = contract else {
      unreachable!()
    };
    let mut operations = Vec::new();
    for required in &self.env.interfaces[key.as_str()] {
      let name = required.operation(span);
      let signature = required.specialize(args, span)?;
      operations.push(self.requirement_callable(
        receiver,
        contract,
        &name,
        required.role,
        &signature,
      )?);
    }
    Ok(self.op(Op::Pack(operations)))
  }

  pub(super) fn selected_operation(&mut self, choice: &Resolved, span: Span) -> Result<Reg> {
    let mut tables = self.method_tables(&choice.bounds, span)?;
    self.call_evidence(choice.id, &choice.types, span, &mut tables)?;
    Ok(self.op(Op::Closure(choice.id, tables)))
  }

  pub(in crate::check) fn resolved_function(
    &mut self,
    choice: Resolved,
    span: Span,
  ) -> Result<Value> {
    let reg = self.selected_operation(&choice, span)?;
    Ok(Value { reg, ty: choice.ty })
  }

  pub(in crate::check) fn resolved_method(
    &mut self,
    receiver: Value,
    choice: Resolved,
    span: Span,
  ) -> Result<Value> {
    let mut tables = self.method_tables(&choice.bounds, span)?;
    self.call_evidence(choice.id, &choice.types, span, &mut tables)?;
    if !tables.is_empty() {
      let function = self.op(Op::Closure(choice.id, tables));
      return Ok(self.interface_forwarder(choice.ty, None, vec![receiver.reg, function], span));
    }
    let id = self
      .generated
      .method_adapter(choice.id, &self.env.functions[choice.id]);
    Ok(self.value(
      choice.ty,
      Op::Closure(self.env.functions.len() + id, vec![receiver.reg]),
    ))
  }

  pub(in crate::check) fn call_with_tables(
    &mut self,
    id: usize,
    tables: &[Reg],
    args: Vec<Reg>,
  ) -> Op {
    if tables.is_empty() {
      Op::Call(id, args)
    } else {
      let f = self.op(Op::Closure(id, tables.to_vec()));
      Op::Invoke(f, args)
    }
  }
}
