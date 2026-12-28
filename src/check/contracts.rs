//! Render effective type requirements before linking removes unused
//! declarations. Keep parameter names out of runtime type identity.

use super::*;
use crate::{
  ir::TypeRequirements,
  resolve::{InterfaceBound, Signature, requirements::Requirements},
};

fn generics(names: &[Ident], bounds: &[InterfaceBound]) -> String {
  if names.is_empty() {
    return String::new();
  }
  let mut params: Vec<_> = names.iter().map(|n| n.value.clone()).collect();
  for bound in bounds {
    params[bound.slot].push_str(&format!(": {}", bound.contract.named(names)));
  }
  format!("<{}>", params.join(", "))
}

fn visibility(public: bool) -> &'static str {
  if public { "pub " } else { "" }
}

pub(super) fn function(sig: &Signature<'_>) -> String {
  let mut signature = format!(
    "{}fn {}{}(",
    visibility(sig.source.public),
    sig.name.value,
    generics(sig.generics, &sig.bounds)
  );
  for (i, ty) in sig.params.iter().enumerate() {
    if i > 0 {
      signature.push_str(", ");
    }
    let label = sig.label(i).map_or("_", |n| n.value.as_str());
    if label == "self" {
      signature.push_str(label);
    } else {
      signature.push_str(&format!("{label}: {}", ty.named(sig.generics)));
    }
  }
  signature.push(')');
  if sig.result != Ty::NoneType {
    signature.push_str(&format!(" -> {}", sig.result.named(sig.generics)));
  }
  signature
}

pub(super) fn collect(env: &Environment<'_>, module: &Module) -> Result<Vec<TypeRequirements>> {
  let mut contracts = Vec::new();
  for item in &module.items {
    let name = &item.name.value;
    let Some(needs) = env.data_requirements.get(name) else {
      continue;
    };
    let (kind, params) = match &item.kind {
      ItemKind::Struct(params, ..) => ("struct", params),
      ItemKind::Enum { params, .. } => ("enum", params),
      ItemKind::Interface(params, _) => ("interface", params),
      ItemKind::Alias(params, _) => ("type", params),
      _ => continue,
    };
    let inferred: Vec<_> = needs
      .keys
      .values()
      .map(|ty| ty.named(&params.names).to_string())
      .collect();
    let signature = format!(
      "{}{kind} {name}{} where {}",
      visibility(item.public),
      generics(&params.names, &[]),
      inferred.join(", ")
    );
    contracts.push(TypeRequirements {
      name: name.clone(),
      function: None,
      signature,
      declared: vec![],
      inferred,
    });
  }
  for (id, sig) in env.functions.iter().enumerate() {
    if sig.inferred.keys.is_empty() && sig.requirements.is_empty() {
      continue;
    }
    let mut written = Requirements::default();
    let mut declared = Vec::new();
    for (ty, span) in &sig.requirements {
      written.observe(&env.data_requirements, ty, *span, sig.generics)?;
      declared.push(ty.named(sig.generics).to_string());
    }
    let inferred: Vec<_> = sig
      .inferred
      .keys
      .iter()
      .filter(|(slot, _)| !written.keys.contains_key(slot))
      .map(|(_, ty)| ty.named(sig.generics).to_string())
      .collect();
    let clause = declared
      .iter()
      .chain(&inferred)
      .map(String::as_str)
      .collect::<Vec<_>>()
      .join(", ");
    contracts.push(TypeRequirements {
      name: sig.name.value.clone(),
      function: Some(id),
      signature: format!("{} where {clause}", function(sig)),
      declared,
      inferred,
    });
  }
  contracts.sort_by(|a, b| a.signature.cmp(&b.signature));
  Ok(contracts)
}
