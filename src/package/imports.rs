//! A package is checked together, but each source file has its own
//! declarations and imports. Only an explicit public re-export adds an
//! imported name to the members of a module.

mod hints;
mod python;
mod reexports;
mod standard;
pub(super) use standard::STANDARD;

use super::*;
use crate::{
  Span,
  syntax::{Ident, Import, ItemKind},
};
use std::{
  collections::{BTreeSet, btree_map::Entry},
  sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DefinitionKind {
  Type,
  Overloads,
  Macro { declaration: bool },
  Value,
}

#[derive(Clone, Debug)]
struct Definition {
  // Even a long path or identifier needs one allocation across a chain.
  key: Arc<str>,
  span: Span,
  public: bool,
  // Keep the defining package across re-exports, even though span
  // identifies the local binding for duplicate-name diagnostics.
  origin: usize,
  kind: DefinitionKind,
}

#[derive(Clone, Debug)]
enum Target {
  Declaration(Definition),
  Module(usize),
  BuiltinModule(&'static str),
  Python(String),
}

#[derive(Clone, Debug)]
struct Imported {
  target: Target,
  span: Span,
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

impl File {
  fn new(unit: usize, path: String) -> Self {
    Self {
      unit,
      path,
      has_type_owner: false,
      declarations: BTreeMap::new(),
      imports: BTreeMap::new(),
      blocks: BTreeMap::new(),
    }
  }

  fn imported(&self, name: &str, at: usize) -> Option<&Imported> {
    self
      .blocks
      .get(name)
      .and_then(|b| b.visible(at))
      .or_else(|| self.imports.get(name))
  }
}

// When several files declare the same name, keep both spellings even
// for a unique public item. Its host key can stay short while the
// linker needs its full file path to distinguish two reachable methods.
#[derive(Clone, Debug)]
pub(crate) struct Spellings {
  pub short: String,
  pub qualified: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Scopes {
  files: Vec<File>,
  modules: Vec<BTreeMap<String, usize>>,
  dependencies: Vec<BTreeMap<String, usize>>,
  standard: Option<usize>,
  pub(crate) tile_runtime: Option<Span>,
  pub(crate) python_imports: Option<BTreeSet<String>>,
  pub(crate) python_type_paths: Vec<Vec<PathBuf>>,
  native: Vec<BTreeMap<String, PathBuf>>,
  builtins: BTreeSet<String>,
  pub(crate) namesakes: BTreeMap<String, Spellings>,
}

impl Scopes {
  pub(super) fn discover(package: &Package) -> Result<Self, Diagnostic> {
    let mut scopes = Self {
      modules: vec![BTreeMap::new(); package.graph.units.len().max(1)],
      dependencies: package
        .graph
        .units
        .iter()
        .map(|u| u.edges.clone())
        .collect(),
      python_type_paths: package
        .python_settings()
        .map(|(root, python)| python.roots(root))
        .collect(),
      native: std::iter::once(&package.native)
        .chain(package.graph.units.iter().skip(1).map(|unit| &unit.native))
        .cloned()
        .collect(),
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
      let path = if collision {
        format!("package::{path}")
      } else {
        path
      };
      scopes.files.push(File::new(unit, path));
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
        // A forwarded enum can appear in a pattern. Keep its last
        // component separate until we know what the parent forwards.
        self.files[file].has_type_owner = input.types.contains(name) || input.has_reexports;
      }
    }
    Ok(scanned)
  }

  // Binding an alias can only change how a member path was parsed
  // when a parent has public imports and the child names a file.
  pub(super) fn confirm_type_owners(&mut self) -> bool {
    let mut changed = false;
    for modules in &self.modules {
      for (path, &file) in modules {
        if self.files[file].has_type_owner {
          let (parent, name) = path.rsplit_once("::").unwrap();
          let parent = &self.files[modules[parent]];
          if !parent
            .declarations
            .get(name)
            .is_some_and(|d| d.kind == DefinitionKind::Type)
          {
            self.files[file].has_type_owner = false;
            changed = true;
          }
        }
      }
    }
    changed
  }

  fn module(&self, unit: usize, path: &str) -> Option<usize> {
    let path = path.strip_prefix("package::").unwrap_or(path);
    self.modules[unit].get(path).copied()
  }

  // An existing dependency or local tree keeps its meaning when the
  // compiler gains a new built-in namespace.
  fn has_namespace(&self, unit: usize, name: &str) -> bool {
    let prefix = format!("{name}::");
    self
      .dependencies
      .get(unit)
      .is_some_and(|deps| deps.contains_key(name))
      || self.modules[unit].contains_key(name)
      || self.modules[unit]
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(path, _)| path.starts_with(&prefix))
  }

  // An explicit package:: path to an existing file wins over a
  // dependency literally called package. Keep suggestions in sync.
  fn dependency(&self, unit: usize, head: &str, path: Option<&str>) -> Option<usize> {
    if head == "package" && path.is_some_and(|p| self.modules[unit].contains_key(p)) {
      return None;
    }
    self.dependencies.get(unit)?.get(head).copied()
  }

  pub(crate) fn has_module(&self, path: &str, span: Span) -> bool {
    if path == "Self" || self.builtins.contains(path) {
      return false;
    }
    if self.standard_module(path, span) {
      return true;
    }
    self
      .files
      .get(span.file)
      .and_then(|file| self.module(file.unit, path))
      .is_some_and(|i| !self.files[i].has_type_owner || path.starts_with("package::"))
  }

  // Only the bundled standard package supports direct dependency paths.
  // Never extend a file alias to files below it.
  fn qualified_file(&self, path: &str, span: Span) -> Option<&File> {
    let file = self.files.get(span.file)?;
    let head = path.split("::").next()?;
    if head != "package"
      && let Some(import) = file.imported(head, span.start)
    {
      match import.target {
        Target::Module(index) => return (path == head).then(|| &self.files[index]),
        Target::BuiltinModule(_) => return None,
        _ => {}
      }
    }
    self
      .standard_file(path, span)
      .or_else(|| self.module(file.unit, path).map(|i| &self.files[i]))
  }

  fn qualified_member(&self, path: &str, member: &str, span: Span) -> Option<&Definition> {
    self.qualified_file(path, span)?.declarations.get(member)
  }

  fn declaration(&self, name: &str, span: Span) -> Option<&Definition> {
    let file = &self.files[span.file];
    if let Some((path, member)) = name.rsplit_once("::") {
      let item = self.qualified_member(path, member, span)?;
      return (item.public || item.origin == file.unit).then_some(item);
    }
    if let Some(import) = file.imported(name, span.start) {
      return match &import.target {
        Target::Declaration(item) => Some(item),
        Target::Module(_) | Target::BuiltinModule(_) | Target::Python(_) => None,
      };
    }
    file.declarations.get(name)
  }

  pub fn key<'a>(&'a self, name: &'a str, span: Span) -> Option<&'a str> {
    if let Some(member) = self.standard_member(name, span) {
      if let Some(key) = crate::resolve::prelude_type_key(member) {
        return Some(key);
      }
      return (self.builtins.contains(member)
        || (self.files.is_empty() && crate::resolve::builtin_types().contains_key(member)))
      .then_some(member);
    }
    if self.files.is_empty() {
      return Some(crate::resolve::prelude_type_key(name).unwrap_or(name));
    }
    if self.builtins.contains(name) {
      return Some(name);
    }
    self
      .declaration(name, span)
      .map(|item| item.key.as_ref())
      .or_else(|| crate::resolve::prelude_type_key(name))
  }

  pub fn ident<'a>(&'a self, name: &'a Ident) -> Option<&'a str> {
    self.key(&name.value, name.span)
  }

  pub(crate) fn macro_as_value(&self, name: &Ident) -> Option<Diagnostic> {
    if self.files.is_empty() {
      return None;
    }
    let DefinitionKind::Macro { declaration } = self.declaration(&name.value, name.span)?.kind
    else {
      return None;
    };
    let n = &name.value;
    let help = if declaration {
      format!("Write `#[{n}]` above a function.")
    } else {
      format!("Invoke it with `#{n}(...)`.")
    };
    Some(
      name
        .span
        .error(format!("`{n}` is a compile-time macro"))
        .help(help),
    )
  }

  // Use the declaration's file even when public visibility lets it
  // keep the short key alongside a private namesake. An explicit
  // package:: escape is a lookup detail, outside the module path.
  pub(crate) fn type_name(&self, name: &Ident) -> crate::types::TypeName {
    let key = name.value.as_str();
    let short = self
      .namesakes
      .get(key)
      .map(|s| s.short.as_str())
      .filter(|&s| s != key);
    let module = self.files.get(name.span.file).map_or("", |file| {
      file.path.strip_prefix("package::").unwrap_or(&file.path)
    });
    crate::types::TypeName::declared(key, short, module)
  }

  pub fn same_package(&self, a: Span, b: Span) -> bool {
    self.package_id(a) == self.package_id(b)
  }

  pub(crate) fn package_id(&self, span: Span) -> usize {
    self.files.get(span.file).map_or(0, |file| file.unit)
  }

  pub fn is_root(&self, span: Span) -> bool {
    self.files.is_empty() || self.files[span.file].unit == 0
  }

  pub(crate) fn native_archive(&self, library: &Ident) -> Result<&Path, Diagnostic> {
    self
      .files
      .get(library.span.file)
      .and_then(|file| self.native.get(file.unit))
      .and_then(|libraries| libraries.get(&library.value))
      .map(PathBuf::as_path)
      .ok_or_else(|| {
        library
          .span
          .error(format!("unknown native library `{}`", library.value))
          .help("Declare this archive under [native] in the binding package's Goo.toml.")
      })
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

fn private_member(name: &str, span: Span, declaration: Span) -> Diagnostic {
  span
    .error(format!("`{name}` is private"))
    .previous(declaration)
    .help("Import a public declaration or expose this name with `pub` in its own package.")
}

fn duplicate_import(local: &Ident, previous: Span) -> Diagnostic {
  local
    .span
    .error(format!("duplicate package name `{}`", local.value))
    .previous(previous)
    .help("Choose a different local name with `as`.")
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
  pub(super) fn bind(&mut self, graph: &Graph, module: &Module) -> Result<(), Diagnostic> {
    let mut owners = self.collect(module)?;
    self.assign_keys(graph, &owners);
    self.reexports(graph, module, &mut owners)?;
    for import in module.imports.iter().filter(|i| !i.public) {
      let target = self.resolve_import(&owners, module, import)?;
      self.bind_import(&import.local, target, None)?;
    }
    if let Some(span) = self.tile_runtime {
      self.bind_import(
        &span.at(crate::tilelang::CACHE.to_owned()),
        Target::Python(crate::tilelang::CACHE.into()),
        None,
      )?;
    }
    self.python_aliases(module)?;
    for block in &module.block_imports {
      crate::resolve::unique(block.imports.iter().map(|i| &i.local), "block import")?;
      for import in &block.imports {
        let target = self.resolve_import(&owners, module, import)?;
        self.bind_import(&import.local, target, Some(block.span))?;
      }
    }
    Ok(())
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
        && matches!(item.kind, ItemKind::Function { .. })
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
      if let Some(first) = file.declarations.get(name) {
        // Imports need the group's visibility before resolving bodies.
        // In particular a private first candidate must not hide a mixed
        // group behind a private-import error.
        if first.kind == DefinitionKind::Overloads && item.is_multi() {
          crate::resolve::overload_visibility(item, first.span, first.public)?;
        }
      } else {
        owners[file.unit]
          .entry(name.clone())
          .or_default()
          .push(span.file);
        file.declarations.insert(
          name.clone(),
          Definition {
            key: Arc::default(),
            span,
            public: item.public,
            origin: file.unit,
            kind: match &item.kind {
              ItemKind::Struct(..)
              | ItemKind::Interface(..)
              | ItemKind::Enum { .. }
              | ItemKind::Alias(..)
              | ItemKind::PythonView(_)
              | ItemKind::PythonClass(_) => DefinitionKind::Type,
              ItemKind::Function { multi: true, .. } => DefinitionKind::Overloads,
              ItemKind::Macro(def) => DefinitionKind::Macro {
                declaration: def.declaration,
              },
              _ => DefinitionKind::Value,
            },
          },
        );
      }
    }
    Ok(owners)
  }

  fn assign_keys(&mut self, graph: &Graph, owners: &[Owners]) {
    for (unit, names) in owners.iter().enumerate() {
      let prefix = if self.standard == Some(unit) {
        "@std::"
      } else {
        graph.units.get(unit).map_or("", |p| p.prefix.as_str())
      };
      for (name, locations) in names {
        // Neither a private helper nor a public overload group changes
        // the host spelling of an ordinary public function or constant.
        let mut public = locations.iter().filter(|&&i| {
          let declaration = &self.files[i].declarations[name];
          declaration.public && declaration.kind != DefinitionKind::Overloads
        });
        let unique = public.next().filter(|_| public.next().is_none());
        for &index in locations {
          let file = &mut self.files[index];
          let short = format!("{prefix}{name}");
          let definition = file.declarations.get_mut(name).unwrap();
          if locations.len() == 1 {
            definition.key = short.into();
            continue;
          }
          let qualified = format!("{prefix}{}::{name}", file.path);
          definition.key = if unique == Some(&index) {
            short.as_str()
          } else {
            qualified.as_str()
          }
          .into();
          self
            .namesakes
            .insert(definition.key.to_string(), Spellings { short, qualified });
        }
      }
    }
  }

  fn resolve_import(
    &self,
    owners: &[Owners],
    module: &Module,
    import: &Import,
  ) -> Result<Target, Diagnostic> {
    if self.python_path(&import.dependency) {
      return self.python_import(import);
    }
    self.import_source(owners, import).map_err(|error| {
      match self.alias_import_hint(owners, module, import) {
        Some(help) => error.help(help),
        None => error,
      }
    })
  }

  fn split_import<'a>(&self, path: &'a Ident) -> (&'a str, Option<&'a str>, Option<usize>) {
    let unit = self.files[path.span.file].unit;
    let (head, tail) = path
      .value
      .split_once("::")
      .map_or((path.value.as_str(), None), |(h, t)| (h, Some(t)));
    (head, tail, self.dependency(unit, head, tail))
  }

  fn import_source(&self, owners: &[Owners], import: &Import) -> Result<Target, Diagnostic> {
    let local = &import.local;
    let path = &import.dependency;
    let unit = self.files[local.span.file].unit;
    let (head, submodule, edge) = self.split_import(path);
    let Some(member) = &import.name else {
      if matches!(local.value.as_str(), "package" | "Self") {
        return Err(
          local
            .span
            .error(format!("reserved module alias `{}`", local.value))
            .help("Choose a different local name with `as`."),
        );
      }
      if let Some(module) = self.builtin_module_import(unit, &path.value) {
        return Ok(Target::BuiltinModule(module));
      }
      let index = if let Some(target) = edge {
        let file = submodule.ok_or_else(|| {
          path
            .span
            .error(format!("expected a file path within dependency `{head}`"))
            .help(format!(
              "Use `use mod {head}::file;` to select one source file."
            ))
        })?;
        self.modules[target].get(file).copied()
      } else {
        self.module(unit, &path.value)
      }
      .ok_or_else(|| {
        path
          .span
          .error(format!("unknown module `{}`", path.value))
          .help("Name one source file relative to src/ or to a direct dependency.")
      })?;
      return Ok(Target::Module(index));
    };
    let name = &member.value;
    if let Some(target) = self.standard_import(unit, path, member)? {
      return Ok(target);
    }
    let target = if let Some(target) = edge {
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
            member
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
      return Err(member.span.error(format!(
        "{role} `{}` has no declaration `{name}`",
        path.value
      )));
    };
    if !item.public && (import.public || edge.is_some()) {
      return Err(private_member(
        &format!("{}::{name}", path.value),
        member.span,
        item.span,
      ));
    }
    Ok(Target::Declaration(item.clone()))
  }

  fn check_import_name(&self, local: &Ident, target: &Target) -> Result<(), Diagnostic> {
    if local.value == "_" {
      return Err(local.span.error("an import needs a local name"));
    }
    // Re-importing a built-in type under its own name preserves its identity.
    if self.builtins.contains(&local.value)
      && !matches!(target, Target::Declaration(d)
        if d.kind == DefinitionKind::Type && *d.key == local.value)
    {
      return Err(
        local
          .span
          .error(format!("import `{}` shadows a built-in type", local.value))
          .help("Choose a different local name with `as`."),
      );
    }
    Ok(())
  }

  fn bind_import(
    &mut self,
    local: &Ident,
    target: Target,
    block: Option<Span>,
  ) -> Result<(), Diagnostic> {
    self.check_import_name(local, &target)?;
    match &target {
      Target::Python(path) => {
        self
          .python_imports
          .get_or_insert_default()
          .insert(path.clone());
      }
      Target::Declaration(def) if &*def.key == "$PyObject" => {
        self.python_imports.get_or_insert_default();
      }
      _ => (),
    }
    let file = &mut self.files[local.span.file];
    let import = Imported {
      target,
      span: local.span,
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
      return Err(duplicate_import(local, previous));
    }
    file.imports.insert(local.value.clone(), import);
    Ok(())
  }

  pub(super) fn qualify(&self, module: &mut Module) -> Result<(), Diagnostic> {
    for item in &mut module.items {
      let file = &self.files[item.name.span.file];
      if let Some(implementation) = item.implementation() {
        let target = &implementation.target;
        let (_, member) = item.name.value.rsplit_once("::").unwrap();
        let Some(owner) = self
          .declaration(&target.value, target.span)
          .filter(|d| d.origin == file.unit)
        else {
          return Err(target.span.error(format!(
            "impl target `{}` must be a struct or enum declared in this package",
            target.value
          )));
        };
        item.name.value = format!("{}::{member}", owner.key);
      } else {
        item.name.value = file.declarations[&item.name.value].key.to_string();
      }
    }
    Ok(())
  }
}
