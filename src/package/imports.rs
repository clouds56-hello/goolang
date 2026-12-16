//! Bind package declarations and explicit imports after parsing every
//! member. Only declarations receive a qualified internal name. References
//! keep their source spelling for local shadowing and diagnostics.

use super::*;
use crate::{Span, syntax::Ident};

#[derive(Clone, Debug, Default)]
pub(crate) struct Scopes {
  files: Vec<usize>,
  names: Vec<BTreeMap<String, String>>,
}

impl Scopes {
  pub fn key<'a>(&'a self, name: &'a str, span: Span) -> Option<&'a str> {
    if self.names.is_empty() {
      return Some(name);
    }
    self.names[self.files[span.file]]
      .get(name)
      .map(String::as_str)
  }

  pub fn ident<'a>(&'a self, name: &'a Ident) -> Option<&'a str> {
    self.key(&name.value, name.span)
  }

  pub fn same_package(&self, a: Span, b: Span) -> bool {
    self.files.is_empty() || self.files[a.file] == self.files[b.file]
  }

  pub fn is_root(&self, span: Span) -> bool {
    self.files.is_empty() || self.files[span.file] == 0
  }

  pub fn check_imports(&self, module: &Module) -> Result<(), Diagnostic> {
    if self.names.is_empty()
      && let Some(import) = module.imports.first()
    {
      return Err(unknown_dependency(&import.dependency));
    }
    Ok(())
  }
}

fn unknown_dependency(name: &Ident) -> Diagnostic {
  name
    .span
    .error(format!("unknown dependency `{}`", name.value))
    .help("Declare the dependency under `[dependencies]` in this package's Goo.toml.")
}

impl Graph {
  pub fn bind(&self, module: &mut Module, files: Vec<usize>) -> Result<(), Diagnostic> {
    if self.units.is_empty() {
      return module.scopes.check_imports(module);
    }
    let builtins = crate::resolve::builtin_types();
    let prelude = builtins
      .keys()
      .map(|s| (s.clone(), s.clone()))
      .collect::<BTreeMap<_, _>>();
    let mut names = vec![prelude; self.units.len()];
    let mut definitions = vec![BTreeMap::new(); self.units.len()];

    // Collect the complete declaration table before binding any import,
    // regardless of the order in which the graph or files were visited.
    for item in &mut module.items {
      let span = item.name.span;
      let unit = files[span.file];
      let name = item.name.value.clone();
      if item.implementation().is_some() {
        // A member is reached through its type, never by importing the
        // function as a package name.
        item.name.value = format!("{}{name}", self.units[unit].prefix);
        continue;
      }
      if name == "_" {
        return Err(span.error("a declaration needs a name"));
      }
      if builtins.contains_key(&name) {
        return Err(
          span
            .error(format!("duplicate package name `{name}`"))
            .help("Choose a different name. This type is built into the language."),
        );
      }
      let qualified = format!("{}{name}", self.units[unit].prefix);
      definitions[unit]
        .entry(name.clone())
        .or_insert((span, item.public));
      names[unit].insert(name, qualified.clone());
      item.name.value = qualified;
    }

    let mut imported = vec![BTreeMap::new(); self.units.len()];
    for import in &module.imports {
      let local = &import.local;
      let unit = files[local.span.file];
      let Some(&target) = self.units[unit].edges.get(&import.dependency.value) else {
        return Err(unknown_dependency(&import.dependency));
      };
      let name = &import.name.value;
      let Some(&(span, public)) = definitions[target].get(name) else {
        return Err(import.name.span.error(format!(
          "dependency `{}` has no declaration `{name}`",
          import.dependency.value
        )));
      };
      if !public {
        return Err(
          import
            .name
            .span
            .error(format!("`{}::{name}` is private", import.dependency.value))
            .previous(span)
            .help("Import a public declaration or expose this name with `pub` in its own package."),
        );
      }
      if local.value == "_" {
        return Err(local.span.error("an import needs a local name"));
      }
      if builtins.contains_key(&local.value) {
        return Err(
          local
            .span
            .error(format!("import `{}` shadows a built-in type", local.value))
            .help("Choose a different local name with `as`."),
        );
      }
      if let Some(previous) = definitions[unit]
        .get(&local.value)
        .map(|d| d.0)
        .or_else(|| imported[unit].insert(local.value.clone(), local.span))
      {
        return Err(
          local
            .span
            .error(format!("duplicate package name `{}`", local.value))
            .previous(previous)
            .help("Choose a different local name with `as`."),
        );
      }
      let qualified = names[target][name].clone();
      names[unit].insert(local.value.clone(), qualified);
    }
    module.scopes = Scopes { files, names };
    Ok(())
  }
}
