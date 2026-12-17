//! A package is checked together, but each source file has its own
//! declarations and imports. Keep paths separate from lexical bindings:
//! importing a name in one file never adds a member to its module.

use super::*;
use crate::{
  Span,
  syntax::{Ident, Import},
};
use std::collections::{BTreeSet, btree_map::Entry};

#[derive(Clone, Debug)]
struct Definition {
  key: String,
  span: Span,
  public: bool,
}

#[derive(Clone, Debug)]
struct Imported {
  key: String,
  span: Span,
  unit: usize,
}

// Each block changes the binding at its opening brace and restores it
// just after its closing brace. The parser supplies enclosing scopes
// first. A lookup needs one predecessor search even for many disjoint
// blocks that import the same name.
#[derive(Clone, Debug, Default)]
struct BlockBindings(BTreeMap<usize, Option<Imported>>);

impl BlockBindings {
  fn visible(&self, at: usize) -> Option<&Imported> {
    self.0.range(..=at).next_back()?.1.as_ref()
  }

  fn bind(&mut self, scope: Span, import: Imported) {
    let outer = self.visible(scope.start).cloned();
    self.0.insert(scope.start, Some(import));
    self.0.insert(scope.end, outer);
  }
}

#[derive(Clone, Debug)]
struct File {
  unit: usize,
  path: String,
  has_type_owner: bool,
  declarations: BTreeMap<String, Definition>,
  imports: BTreeMap<String, Imported>,
  blocks: BTreeMap<String, BlockBindings>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Scopes {
  files: Vec<File>,
  modules: Vec<BTreeMap<String, usize>>,
  builtins: BTreeSet<String>,
}

impl Scopes {
  pub(super) fn discover(package: &Package) -> Result<Self, Diagnostic> {
    let mut scopes = Self {
      modules: vec![BTreeMap::new(); package.graph.units.len().max(1)],
      builtins: crate::resolve::builtin_types().into_keys().collect(),
      ..Self::default()
    };
    for (file, (unit, source)) in package.inputs().enumerate() {
      let root = package
        .graph
        .units
        .get(unit)
        .map_or(&package.root, |u| &u.root);
      let relative = source
        .path
        .strip_prefix(root.join("src"))
        .or_else(|_| source.path.strip_prefix("src"))
        .unwrap_or_else(|_| {
          if source.path.is_absolute() {
            Path::new(source.path.file_name().unwrap_or_default())
          } else {
            &source.path
          }
        });
      let stem = relative.with_extension("");
      let path = stem
        .iter()
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join("::");
      let span = Span {
        file,
        ..Span::default()
      };
      if (unit != 0 || package.sources.len() > 1)
        && stem
          .iter()
          .any(|s| !s.to_str().is_some_and(parser::valid_identifier))
      {
        return Err(
          span
            .error(format!("invalid module path `{path}`"))
            .help("Use identifiers for directory names and the file stem."),
        );
      }
      if let Some(previous) = scopes.modules[unit].insert(path.clone(), file) {
        return Err(
          span
            .error(format!("duplicate module `{path}`"))
            .previous(Span {
              file: previous,
              ..Span::default()
            }),
        );
      }
      let head = path.split("::").next().unwrap();
      let collision = head == "package"
        || package
          .graph
          .units
          .get(unit)
          .is_some_and(|p| p.edges.contains_key(head));
      scopes.files.push(File {
        unit,
        has_type_owner: false,
        path: if collision {
          format!("package::{path}")
        } else {
          path
        },
        declarations: BTreeMap::new(),
        imports: BTreeMap::new(),
        blocks: BTreeMap::new(),
      });
    }
    Ok(scopes)
  }

  // With both model.goo and model/Row.goo, model::Row may already
  // name a type. Read only the possible parent files in advance and
  // reuse their tokens when parsing the corresponding bodies.
  pub(super) fn type_owners<'s>(
    &mut self,
    package: &'s Package,
  ) -> Result<BTreeMap<usize, parser::SourceTokens<'s>>, Diagnostic> {
    let mut scanned = BTreeMap::new();
    for modules in &self.modules {
      for (path, &file) in modules {
        let Some((parent, name)) = path.rsplit_once("::") else {
          continue;
        };
        let Some(&index) = modules.get(parent) else {
          continue;
        };
        let input = match scanned.entry(index) {
          Entry::Occupied(entry) => entry.into_mut(),
          Entry::Vacant(entry) => entry.insert(parser::SourceTokens::new(
            &package.source(index).text,
            index,
          )?),
        };
        self.files[file].has_type_owner = input.types.contains(name);
      }
    }
    Ok(scanned)
  }

  fn module(&self, unit: usize, path: &str) -> Option<usize> {
    let path = path.strip_prefix("package::").unwrap_or(path);
    self.modules[unit].get(path).copied()
  }

  pub(crate) fn has_module(&self, path: &str, span: Span) -> bool {
    if path == "Self" || self.builtins.contains(path) {
      return false;
    }
    self
      .files
      .get(span.file)
      .and_then(|file| self.module(file.unit, path))
      .is_some_and(|i| !self.files[i].has_type_owner || path.starts_with("package::"))
  }

  pub fn key<'a>(&'a self, name: &'a str, span: Span) -> Option<&'a str> {
    if self.files.is_empty() {
      return Some(name);
    }
    let file = &self.files[span.file];
    if let Some((path, member)) = name.rsplit_once("::") {
      let index = self.module(file.unit, path)?;
      return Some(&self.files[index].declarations.get(member)?.key);
    }
    if let Some(import) = file.blocks.get(name).and_then(|b| b.visible(span.start)) {
      return Some(&import.key);
    }
    if let Some(definition) = file.declarations.get(name) {
      return Some(&definition.key);
    }
    if let Some(import) = file.imports.get(name) {
      return Some(&import.key);
    }
    self.builtins.contains(name).then_some(name)
  }

  pub fn ident<'a>(&'a self, name: &'a Ident) -> Option<&'a str> {
    self.key(&name.value, name.span)
  }

  // Other modules are consulted only after lexical lookup fails. Avoid
  // suggesting a name when it would conflict or the choice is ambiguous.
  pub(crate) fn suggest_import(
    &self,
    error: Diagnostic,
    name: &str,
    accepts: impl Fn(&str) -> bool,
  ) -> Diagnostic {
    let Some(file) = self.files.get(error.span.file) else {
      return error;
    };
    if name.contains("::") || self.key(name, error.span).is_some() {
      return error;
    }
    let mut paths = self.modules[file.unit].values().filter_map(|&i| {
      let source = &self.files[i];
      accepts(&source.declarations.get(name)?.key).then_some(&source.path)
    });
    match (paths.next(), paths.next()) {
      (Some(path), None) => error.help(format!(
        "Add `use {path}::{name};` at file scope or in an enclosing block."
      )),
      _ => error,
    }
  }

  pub fn same_package(&self, a: Span, b: Span) -> bool {
    self.files.is_empty() || self.files[a.file].unit == self.files[b.file].unit
  }

  pub fn is_root(&self, span: Span) -> bool {
    self.files.is_empty() || self.files[span.file].unit == 0
  }

  pub fn check_imports(&self, module: &Module) -> Result<(), Diagnostic> {
    if self.files.is_empty()
      && let Some(import) = module
        .imports
        .first()
        .or_else(|| module.block_imports.first()?.imports.first())
    {
      return Err(unknown_dependency(&import.dependency));
    }
    Ok(())
  }
}

fn unknown_dependency(name: &Ident) -> Diagnostic {
  name
    .span
    .error(format!(
      "unknown dependency `{}` or local module",
      name.value
    ))
    .help("Use a path relative to src/ or declare a dependency in Goo.toml.")
}

// An index of declarations for explicit dependency imports and stable
// internal symbol spelling. Never consult it for an unqualified reference.
type Owners = BTreeMap<String, Vec<usize>>;

impl Scopes {
  pub(super) fn bind(&mut self, graph: &Graph, module: &mut Module) -> Result<(), Diagnostic> {
    let owners = self.collect(module)?;
    self.assign_keys(graph, &owners);
    for import in &module.imports {
      let (key, unit) = self.import_source(graph, &owners, import)?;
      self.bind_import(&import.local, key, unit, None)?;
    }
    for block in &module.block_imports {
      crate::resolve::unique(block.imports.iter().map(|i| &i.local), "block import")?;
      for import in &block.imports {
        let (key, unit) = self.import_source(graph, &owners, import)?;
        self.bind_import(&import.local, key, unit, Some(block.span))?;
      }
    }
    self.qualify(module)
  }

  fn collect(&mut self, module: &Module) -> Result<Vec<Owners>, Diagnostic> {
    let mut owners = vec![Owners::new(); self.modules.len()];
    let mut mains = vec![None; self.modules.len()];
    for item in &module.items {
      if item.implementation().is_some() {
        continue;
      }
      let span = item.name.span;
      let name = &item.name.value;
      let file = &mut self.files[span.file];
      if name == "main"
        && matches!(item.kind, crate::syntax::ItemKind::Function { .. })
        && let Some(first) = mains[file.unit].replace(span)
        && first.file != span.file
      {
        return Err(span.error("duplicate package name `main`").previous(first));
      }
      if name == "_" {
        return Err(span.error("a declaration needs a name"));
      }
      if self.builtins.contains(name) {
        return Err(
          span
            .error(format!("duplicate package name `{name}`"))
            .help("Choose a different name. This type is built into the language."),
        );
      }
      if !file.declarations.contains_key(name) {
        owners[file.unit]
          .entry(name.clone())
          .or_default()
          .push(span.file);
        file.declarations.insert(
          name.clone(),
          Definition {
            key: String::new(),
            span,
            public: item.public,
          },
        );
      }
    }
    Ok(owners)
  }

  fn assign_keys(&mut self, graph: &Graph, owners: &[Owners]) {
    for (unit, names) in owners.iter().enumerate() {
      let package = graph.units.get(unit);
      let prefix = package.map_or("", |p| p.prefix.as_str());
      for (name, locations) in names {
        // Keep a unique public API stable even when another file adds
        // a private helper of the same name.
        let mut public = locations
          .iter()
          .filter(|&&i| self.files[i].declarations[name].public);
        let unique = if locations.len() == 1 {
          locations.first()
        } else {
          public.next().filter(|_| public.next().is_none())
        };
        for &index in locations {
          let file = &mut self.files[index];
          let key = if unique == Some(&index) {
            format!("{prefix}{name}")
          } else {
            format!("{prefix}{}::{name}", file.path)
          };
          file.declarations.get_mut(name).unwrap().key = key;
        }
      }
    }
  }

  fn import_source(
    &self,
    graph: &Graph,
    owners: &[Owners],
    import: &Import,
  ) -> Result<(String, usize), Diagnostic> {
    let local = &import.local;
    let path = &import.dependency;
    let name = &import.name.value;
    let unit = self.files[local.span.file].unit;
    let (head, submodule) = path
      .value
      .split_once("::")
      .map_or((path.value.as_str(), None), |(h, t)| (h, Some(t)));
    let local_path =
      head == "package" && submodule.is_some() && self.module(unit, &path.value).is_some();
    let edge = graph
      .units
      .get(unit)
      .and_then(|p| p.edges.get(head))
      .filter(|_| !local_path);
    let target = if let Some(&target) = edge {
      if let Some(path) = submodule {
        // After a dependency key, every segment belongs to the path in
        // that package, including an actual directory named package.
        self.modules[target].get(path).copied()
      } else if let Some(locations) = owners[target].get(name) {
        let mut public = locations
          .iter()
          .filter(|&&i| self.files[i].declarations[name].public);
        let first = public.next();
        if public.next().is_some() {
          return Err(
            import
              .name
              .span
              .error(format!("ambiguous import `{head}::{name}`"))
              .help("Include the declaring module in the import path."),
          );
        }
        first.or_else(|| locations.first()).copied()
      } else {
        None
      }
    } else {
      Some(
        self
          .module(unit, &path.value)
          .ok_or_else(|| unknown_dependency(path))?,
      )
    };
    let Some(item) = target.and_then(|i| self.files[i].declarations.get(name)) else {
      let role = if edge.is_some() {
        "dependency"
      } else {
        "module"
      };
      return Err(import.name.span.error(format!(
        "{role} `{}` has no declaration `{name}`",
        path.value
      )));
    };
    if !item.public && edge.is_some() {
      return Err(
        import
          .name
          .span
          .error(format!("`{}::{name}` is private", path.value))
          .previous(item.span)
          .help("Import a public declaration or expose this name with `pub` in its own package."),
      );
    }
    Ok((item.key.clone(), edge.copied().unwrap_or(unit)))
  }

  fn bind_import(
    &mut self,
    local: &Ident,
    key: String,
    unit: usize,
    block: Option<Span>,
  ) -> Result<(), Diagnostic> {
    if local.value == "_" {
      return Err(local.span.error("an import needs a local name"));
    }
    if self.builtins.contains(&local.value) {
      return Err(
        local
          .span
          .error(format!("import `{}` shadows a built-in type", local.value))
          .help("Choose a different local name with `as`."),
      );
    }
    let file = &mut self.files[local.span.file];
    let import = Imported {
      key,
      span: local.span,
      unit,
    };
    if let Some(scope) = block {
      file
        .blocks
        .entry(local.value.clone())
        .or_default()
        .bind(scope, import);
      return Ok(());
    }
    if let Some(previous) = file
      .declarations
      .get(&local.value)
      .map(|d| d.span)
      .or_else(|| file.imports.get(&local.value).map(|v| v.span))
    {
      return Err(
        local
          .span
          .error(format!("duplicate package name `{}`", local.value))
          .previous(previous)
          .help("Choose a different local name with `as`."),
      );
    }
    file.imports.insert(local.value.clone(), import);
    Ok(())
  }

  fn qualify(&self, module: &mut Module) -> Result<(), Diagnostic> {
    for item in &mut module.items {
      let file = &self.files[item.name.span.file];
      if let Some(implementation) = item.implementation() {
        let target = &implementation.target;
        let (_, member) = item.name.value.rsplit_once("::").unwrap();
        let local = file
          .imports
          .get(&target.value)
          .is_none_or(|i| i.unit == file.unit);
        let Some(owner) = self.ident(target).filter(|_| local) else {
          return Err(target.span.error(format!(
            "impl target `{}` must be a struct or enum declared in this package",
            target.value
          )));
        };
        item.name.value = format!("{owner}::{member}");
      } else {
        item.name.value = file.declarations[&item.name.value].key.clone();
      }
    }
    Ok(())
  }
}
