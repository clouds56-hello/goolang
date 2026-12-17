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
  let names = &env.scopes.short_names;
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
    let key = (names.get(owner).map_or(owner, String::as_str), member);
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
    if let Some(short) = names.get(owner)
      && owners[&(short.as_str(), member)].is_some()
    {
      function.name = match member {
        Some(method) => format!("{short}::{method}"),
        None => short.to_owned(),
      };
    }
  }
  source.sort_by_key(|&id| (id >= free, program.functions[id].name.as_str()));
  source
}
