//! Import advice runs after a failed lookup. No candidate collected
//! here participates in resolving a program.

use super::*;

impl Scopes {
  // An invalid import may precede the alias that explains it. Look at
  // the syntax of enclosing scopes, including imports we have yet to bind.
  pub(super) fn alias_import_hint(
    &self,
    owners: &[Owners],
    module: &Module,
    import: &Import,
  ) -> Option<String> {
    let member = &import.name.as_ref()?.value;
    let alias = &import.dependency.value;
    let span = import.dependency.span;
    let unit = self.files[span.file].unit;
    if self.module(unit, alias).is_some() || self.dependency(unit, alias, None).is_some() {
      return None;
    }
    let binding = module
      .block_imports
      .iter()
      .rev()
      .filter(|b| b.span.file == span.file && (b.span.start..b.span.end).contains(&span.start))
      .flat_map(|b| &b.imports)
      .chain(&module.imports)
      .find(|i| i.local.span.file == span.file && i.local.value == *alias)?;
    if binding.name.is_some() {
      return None;
    }
    self.import_source(owners, binding).ok()?;
    let mut corrected = import.clone();
    corrected.dependency = binding.dependency.clone();
    self.import_source(owners, &corrected).ok()?;
    let path = &corrected.dependency.value;
    let rename = if member == &import.local.value {
      String::new()
    } else {
      format!(" as {}", import.local.value)
    };
    let visibility = if import.public { "pub " } else { "" };
    Some(format!(
      "Import paths start at the package or a direct dependency. Use `{visibility}use {path}::{member}{rename};`."
    ))
  }

  pub(crate) fn suggest_import(
    &self,
    error: Diagnostic,
    name: &str,
    accepts: impl Fn(&str) -> bool,
  ) -> Diagnostic {
    let span = error.span;
    let Some(file) = self.files.get(span.file) else {
      return error;
    };
    if let Some((path, member)) = name.rsplit_once("::") {
      if path == "std"
        && self.standard_namespace(span)
        && let Some(module) = crate::check::prelude_module(member)
      {
        return error.help(format!(
          "Use `std::{module}::{member}` or the prelude name `{member}`."
        ));
      }
      if let Some(item) = self.qualified_member(path, member, span) {
        if !item.public && !self.same_package(item.span, span) {
          return private_member(name, span, item.span);
        }
      } else if let Some(Imported {
        target: Target::Module(_) | Target::BuiltinModule(_),
        span: binding,
        ..
      }) = file.imported(path, span.start)
      {
        return span
          .error(format!("module `{path}` has no declaration `{member}`"))
          .previous(*binding)
          .help("A module alias selects one file. Import other files separately with `use mod`.");
      }
      return self.dependency_error(name, span, &accepts).unwrap_or(error);
    }
    if let Some(Imported {
      target: Target::Module(_) | Target::BuiltinModule(_),
      ..
    }) = file.imported(name, span.start)
    {
      return error.help(format!(
        "Use `{name}::item` to select a declaration in this file."
      ));
    }
    if self.key(name, span).is_some() {
      return error;
    }
    if let Some(blocks) = file.blocks.get(name)
      && blocks
        .0
        .values()
        .flatten()
        .any(|i| matches!(i.target, Target::Module(_) | Target::BuiltinModule(_)))
    {
      return span
        .error(format!("module alias `{name}` is out of scope"))
        .help("Move its `use mod` declaration into an enclosing block or to file scope.");
    }
    if let Some(path) = self.import_path(file.unit, name, &accepts) {
      return error.help(format!(
        "Add `use {path}::{name};` at file scope or in an enclosing block."
      ));
    }
    if let Some(bindings) = file.blocks.get(name)
      && bindings
        .0
        .values()
        .flatten()
        .any(|binding| matches!(&binding.target, Target::Declaration(item) if accepts(&item.key)))
    {
      return error.help(format!(
        "The import of `{name}` is out of scope. Move it into an enclosing block or to file scope."
      ));
    }
    error
  }

  fn import_path(&self, unit: usize, name: &str, accepts: &dyn Fn(&str) -> bool) -> Option<String> {
    let local = self.modules[unit].values().filter_map(|&index| {
      let file = &self.files[index];
      let key = &file.declarations.get(name)?.key;
      accepts(key).then(|| (key, file.path.clone()))
    });
    let external = self
      .dependencies
      .get(unit)
      .into_iter()
      .flatten()
      .flat_map(|(head, &target)| {
        self.exports(target, name).filter_map(move |(path, index)| {
          self.dependency(unit, head, Some(path))?;
          let key = &self.files[index].declarations[name].key;
          accepts(key).then(|| (key, format!("{head}::{path}")))
        })
      });
    // Several public paths or dependency keys can forward a single declaration.
    let mut candidates = local.chain(external);
    let (key, path) = candidates.next()?;
    candidates.all(|(other, _)| other == key).then_some(path)
  }

  fn exports<'a>(&'a self, unit: usize, name: &'a str) -> impl Iterator<Item = (&'a str, usize)> {
    self.modules[unit].iter().filter_map(move |(path, &index)| {
      self.files[index]
        .declarations
        .get(name)?
        .public
        .then_some((path.as_str(), index))
    })
  }

  // When a dependency path reaches the expression parser, its final
  // component can look like a variant or associated function.
  pub(crate) fn dependency_member_error(
    &self,
    owner: &Ident,
    member: &Ident,
    accepts: impl Fn(&str) -> bool,
  ) -> Option<Diagnostic> {
    let span = owner.span.through(member.span);
    let name = format!("{}::{}", owner.value, member.value);
    self.dependency_error(&name, span, &accepts)
  }

  pub(crate) fn dependency_error(
    &self,
    name: &str,
    span: Span,
    accepts: &dyn Fn(&str) -> bool,
  ) -> Option<Diagnostic> {
    let file = self.files.get(span.file)?;
    let (qualifier, member) = name.rsplit_once("::")?;
    let (head, submodule) = qualifier
      .split_once("::")
      .map_or((qualifier, None), |(h, path)| (h, Some(path)));
    let target = self.dependency(file.unit, head, submodule)?;
    if self.qualified_file(qualifier, span).is_some()
      || file.imported(head, span.start).is_some()
      || self.key(qualifier, span).is_some()
    {
      return None;
    }
    let (path, index) = if let Some(path) = submodule {
      (path, *self.modules[target].get(path)?)
    } else {
      let mut exports = self.exports(target, member);
      let first = exports.next()?;
      let key = &self.files[first.1].declarations[member].key;
      if exports.any(|(_, i)| self.files[i].declarations[member].key != *key) {
        return None;
      }
      first
    };
    let item = self.files[index].declarations.get(member)?;
    if !item.public {
      return Some(private_member(name, span, item.span));
    }
    if !accepts(&item.key) {
      return None;
    }
    let error = span.error(format!("dependency declaration `{name}` needs an import"));
    // Keep the call qualified. A bare function call could select an
    // inherent method on the first argument instead.
    for alias in file.blocks.keys().chain(file.imports.keys()) {
      if let Some(Imported {
        target: Target::Module(i),
        ..
      }) = file.imported(alias, span.start)
        && *i == index
      {
        return Some(error.help(format!("Use `{alias}::{member}` here.")));
      }
    }
    self.dependency(file.unit, head, Some(path))?;
    let stem = path.rsplit("::").next()?;
    let alias = self.free_alias(span, head, stem);
    let rename = if alias == stem {
      String::new()
    } else {
      format!(" as {alias}")
    };
    Some(error.help(format!(
      "Add `use mod {head}::{path}{rename};` and use `{alias}::{member}` here."
    )))
  }

  // Avoid capturing an existing file or the root of a nested path.
  fn free_alias(&self, span: Span, head: &str, stem: &str) -> String {
    let file = &self.files[span.file];
    let modules = &self.modules[file.unit];
    for suffix in 0.. {
      let alias = match suffix {
        0 => stem.to_owned(),
        1 => format!("{head}_{stem}"),
        n => format!("{head}_{stem}_{n}"),
      };
      if matches!(alias.as_str(), "_" | "Self" | "package")
        || self.key(&alias, span).is_some()
        || file.imported(&alias, span.start).is_some()
        || modules.contains_key(&alias)
      {
        continue;
      }
      let prefix = format!("{alias}::");
      if !modules
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(p, _)| p.starts_with(&prefix))
      {
        return alias;
      }
    }
    unreachable!()
  }
}
