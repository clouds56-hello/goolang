//! File qualification distinguishes declarations during checking.
//! A dead declaration should never force qualification of a private
//! label in the target's name table or affect its function index.

use super::*;
use std::collections::BTreeMap;

pub(super) fn declarations(
  program: &mut Program,
  env: &Environment<'_>,
  live: &[bool],
) -> Vec<usize> {
  let mut source: Vec<_> = (0..env.functions.len()).filter(|&i| live[i]).collect();
  let names = &env.scopes.namesakes;
  if names.is_empty() {
    return source;
  }
  // Resolution groups free functions before impl members. A module
  // path can have the same spelling as a type, so keep the namespaces
  // separate. Overloads of one declaration all share a label.
  let free: usize = env.by_name.values().map(Vec::len).sum();
  let split = |id: usize| {
    let name = env.functions[id].name.value.as_str();
    if id < free {
      (name, None)
    } else {
      let (owner, member) = name.rsplit_once("::").unwrap();
      (owner, Some(member))
    }
  };
  let mut owners = BTreeMap::new();
  for &id in &source {
    let (owner, member) = split(id);
    let Some(spellings) = names.get(owner) else {
      continue;
    };
    let key = (&spellings.short, member);
    let unique = owners.entry(key).or_insert(Some(owner));
    if *unique != Some(owner) {
      *unique = None;
    }
  }
  for &id in &source {
    let function = &mut program.functions[id];
    if function.public {
      continue;
    }
    let (owner, member) = split(id);
    let Some(spellings) = names.get(owner) else {
      continue;
    };
    let label = if owners[&(&spellings.short, member)].is_some() {
      &spellings.short
    } else {
      &spellings.qualified
    };
    if owner != label {
      function.name = match member {
        Some(method) => format!("{label}::{method}"),
        None => label.clone(),
      };
    }
  }
  source.sort_by_key(|&id| (id >= free, program.functions[id].name.as_str()));
  source
}
