//! Public imports forward a declaration. Resolve the imports in a package
//! before allowing its dependents to use short or file-qualified paths.

use super::*;

type Pending<'a> = BTreeMap<(usize, &'a str), &'a Import>;

impl Scopes {
  pub(super) fn reexports(
    &mut self,
    graph: &Graph,
    module: &Module,
    owners: &mut [Owners],
  ) -> Result<(), Diagnostic> {
    let mut by_unit = vec![Pending::new(); self.modules.len()];
    for import in module.imports.iter().filter(|i| i.public) {
      let local = &import.local;
      let index = local.span.file;
      let file = &self.files[index];
      let previous = by_unit[file.unit]
        .insert((index, &local.value), import)
        .map(|i| i.local.span)
        .or_else(|| file.declarations.get(&local.value).map(|d| d.span));
      if let Some(previous) = previous {
        return Err(duplicate_import(local, previous));
      }
    }

    for unit in self
      .standard
      .into_iter()
      .chain(graph.dependency_order.iter().copied())
      .chain([0])
    {
      let pending = &mut by_unit[unit];
      if pending.is_empty() {
        continue;
      }
      let mut chain = Vec::new();
      while let Some((_, first)) = pending.pop_first() {
        let last = self.follow_reexports(unit, first, pending, &mut chain)?;
        let target = self.resolve_import(owners, module, last)?;
        let Target::Declaration(ref item) = target else {
          unreachable!("the parser rejects public module imports")
        };
        for local in chain.drain(..) {
          self.check_import_name(local, &target)?;
          let index = local.span.file;
          self.files[index].declarations.insert(
            local.value.clone(),
            Definition {
              span: local.span,
              ..item.clone()
            },
          );
          owners[unit]
            .entry(local.value.clone())
            .or_default()
            .push(index);
        }
      }

      // Multiple paths to one public declaration are a single choice
      // for a short import from a dependent package.
      for (name, locations) in &mut owners[unit] {
        if locations.len() > 1 {
          let mut seen = BTreeSet::new();
          locations.retain(|&i| seen.insert(&self.files[i].declarations[name].key));
        }
      }
    }
    Ok(())
  }

  // Each alias selects one name. Remove it from the pending set when
  // visited, then cache the final declaration at every stop. A reference
  // to an earlier stop in the same chain is the only possible cycle.
  fn follow_reexports<'a>(
    &self,
    unit: usize,
    mut current: &'a Import,
    pending: &mut Pending<'a>,
    chain: &mut Vec<&'a Ident>,
  ) -> Result<&'a Import, Diagnostic> {
    loop {
      chain.push(&current.local);
      let path = &current.dependency;
      let (_, _, dependency) = self.split_import(path);
      if dependency.is_some() {
        return Ok(current);
      }
      let Some(file) = self.module(unit, &path.value) else {
        return Ok(current);
      };
      let member = current.name.as_ref().unwrap();
      if let Some(next) = pending.remove(&(file, member.value.as_str())) {
        current = next;
        continue;
      }
      // Only walk the chain on a failed lookup. A resolved prefix
      // already has its entry in the destination file.
      if !self.files[file].declarations.contains_key(&member.value)
        && let Some(previous) = chain
          .iter()
          .find(|i| i.span.file == file && i.value == member.value)
      {
        return Err(
          member
            .span
            .error(format!(
              "re-export cycle at `{}::{}`",
              path.value, member.value
            ))
            .previous(previous.span)
            .help("Make one of the public imports refer to the original declaration."),
        );
      }
      return Ok(current);
    }
  }
}
