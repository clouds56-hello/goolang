//! The compiler carries a single copy of each Goo source. Install a
//! dependency edge only in units that actually request the library.

use super::*;
use crate::check::prelude_module;
use std::sync::LazyLock;

// Modules with no Goo source. The iter and collections modules also
// contain Goo declarations, so their module aliases select a real file.
fn compiler_module(path: &str) -> Option<&'static str> {
  ["buffer", "core", "io", "num", "text"]
    .into_iter()
    .find(|&name| name == path)
}

pub(in crate::package) static STANDARD: LazyLock<Vec<(&str, Source)>> = LazyLock::new(|| {
  [
    (
      "collections",
      include_str!("../../../std/src/collections.goo"),
    ),
    ("env", include_str!("../../../std/src/env.goo")),
    ("fs", include_str!("../../../std/src/fs.goo")),
    ("iter", include_str!("../../../std/src/iter.goo")),
    ("json", include_str!("../../../std/src/json.goo")),
    ("logging", include_str!("../../../std/src/logging.goo")),
    ("path", include_str!("../../../std/src/path.goo")),
    ("random", include_str!("../../../std/src/random.goo")),
    ("stats", include_str!("../../../std/src/stats.goo")),
  ]
  .into_iter()
  .map(|(name, text)| {
    let source = Source {
      path: format!("<std>/{name}.goo").into(),
      text: text.to_owned(),
    };
    (name, source)
  })
  .collect()
});

impl Scopes {
  // A local module tree or a manifest dependency owns its entire namespace.
  // Once the bundle has been loaded, its own edge also has the name std.
  fn standard_available(&self, unit: usize) -> bool {
    self
      .standard
      .is_some_and(|target| self.dependency(unit, "std", None) == Some(target))
      || !self.has_namespace(unit, "std")
  }

  pub(super) fn standard_namespace(&self, span: Span) -> bool {
    self.files.get(span.file).is_none_or(|file| {
      file.imported("std", span.start).is_none()
        && !file
          .declarations
          .get("std")
          .is_some_and(|d| d.kind == DefinitionKind::Type)
        && self.standard_available(file.unit)
    })
  }

  pub(super) fn standard_module(&self, path: &str, span: Span) -> bool {
    (path == "std"
      || path.strip_prefix("std::").is_some_and(|tail| {
        compiler_module(tail).is_some() || STANDARD.iter().any(|&(name, _)| name == tail)
      }))
      && self.standard_namespace(span)
  }

  // Calling a built-in by its full path does not load the source library.
  pub(crate) fn standard_source_path(path: &str) -> bool {
    path
      .strip_prefix("std::")
      .and_then(|tail| tail.split_once("::"))
      .is_some_and(|(module, name)| {
        compiler_module(module).is_none() && prelude_module(name) != Some(module)
      })
  }

  pub(super) fn standard_file(&self, path: &str, span: Span) -> Option<&File> {
    let name = path.strip_prefix("std::")?;
    let unit = self.files[span.file].unit;
    let standard = self.standard?;
    if self.dependency(unit, "std", None) != Some(standard) || !self.standard_namespace(span) {
      return None;
    }
    self.modules[standard]
      .get(name)
      .map(|&file| &self.files[file])
  }

  pub(super) fn builtin_module_import(&self, unit: usize, path: &str) -> Option<&'static str> {
    let module = compiler_module(path.strip_prefix("std::")?)?;
    self.standard_available(unit).then_some(module)
  }

  pub(super) fn standard_import(
    &self,
    unit: usize,
    path: &Ident,
    member: &Ident,
  ) -> Result<Option<Target>, Diagnostic> {
    let name = member.value.as_str();
    if path.value == "std" && self.standard_available(unit) {
      let module = prelude_module(name);
      let help = module.map_or_else(
        || "Include the file in the import, for example `use std::iter::chunks;`.".to_owned(),
        |m| format!("Use `use std::{m}::{name};` or the prelude name `{name}`."),
      );
      return Err(
        path
          .span
          .error("a standard library import needs a module name")
          .help(help),
      );
    }
    let Some(module) = path.value.strip_prefix("std::") else {
      return Ok(None);
    };
    if !self.standard_available(unit) {
      return Ok(None);
    }
    if prelude_module(name) != Some(module) {
      if compiler_module(module).is_some() {
        return Err(member.span.error(format!(
          "module `{}` has no declaration `{name}`",
          path.value
        )));
      }
      return Ok(None);
    }
    // Imported operations need a distinct key even if a function in the
    // caller's package has the same spelling. Re-exports keep this key.
    let ty = crate::resolve::prelude_type_key(name)
      .or_else(|| self.builtins.contains(name).then_some(name));
    Ok(Some(Target::Declaration(Definition {
      key: if let Some(key) = ty {
        key.into()
      } else {
        format!("$prelude::{name}").into()
      },
      span: member.span,
      public: true,
      origin: unit,
      kind: if ty.is_some() {
        DefinitionKind::Type
      } else {
        DefinitionKind::Value
      },
    })))
  }

  pub(super) fn standard_member<'a>(&self, name: &'a str, span: Span) -> Option<&'a str> {
    let (path, member) = name.rsplit_once("::")?;
    let owner = prelude_module(member)?;
    if let Some(module) = path.strip_prefix("std::") {
      return (module == owner && self.standard_namespace(span)).then_some(member);
    }
    let alias = self.files.get(span.file)?.imported(path, span.start)?;
    let module = match alias.target {
      Target::BuiltinModule(module) => module,
      Target::Module(id) if Some(self.files[id].unit) == self.standard => &self.files[id].path,
      _ => return None,
    };
    (module == owner).then_some(member)
  }

  /// Resolve qualified and imported built-ins without changing the
  /// written name used for lexical shadowing and receiver dispatch.
  pub(crate) fn operation<'a>(&'a self, name: &'a str, span: Span) -> &'a str {
    if let Some(member) = self.standard_member(name, span) {
      return member;
    }
    if !self.files.is_empty()
      && let Some(definition) = self.declaration(name, span)
    {
      let key = &*definition.key;
      if self.builtins.contains(key) {
        return key;
      }
      if let Some(op) = key.strip_prefix("$prelude::") {
        return op;
      }
    }
    name
  }

  pub(in crate::package) fn include_standard(&mut self, module: &Module) {
    let index = self.modules.len();
    let imports = module
      .imports
      .iter()
      .chain(module.block_imports.iter().flat_map(|b| &b.imports));
    let sources = imports.filter_map(|import| {
      let path = &import.dependency;
      let module = path.value.strip_prefix("std::")?;
      let builtin = import
        .name
        .as_ref()
        .is_some_and(|n| prelude_module(&n.value) == Some(module));
      (!builtin && compiler_module(module).is_none()).then_some(path.span)
    });
    for span in sources.chain(module.standard_paths.iter().copied()) {
      let unit = self.files[span.file].unit;
      if self.has_namespace(unit, "std") {
        continue;
      }
      self.dependencies.resize_with(index, BTreeMap::new);
      self.dependencies[unit].insert("std".into(), index);
      self.standard = Some(index);
    }
    // The private TileLang adapter needs the same stable source numbering
    // as other bundled code. It does not introduce a visible std import.
    let tiles = module.items.iter().any(|item| item.tile().is_some());
    if tiles {
      self.standard = Some(index);
    }
    if self.standard.is_some() {
      let mut modules = BTreeMap::new();
      for &(name, _) in STANDARD.iter() {
        modules.insert(name.to_owned(), self.files.len());
        self.files.push(File::new(index, name.to_owned()));
      }
      if tiles {
        self.tile_runtime = Some(Span {
          file: self.files.len(),
          ..Span::default()
        });
        modules.insert("$tilelang".into(), self.files.len());
        self.files.push(File::new(index, "$tilelang".into()));
      }
      self.modules.push(modules);
    }
  }

  pub(in crate::package) fn parse_standard(&self, module: &mut Module) -> Result<(), Diagnostic> {
    if let Some(unit) = self.standard {
      for (name, source) in STANDARD.iter() {
        let file = self.modules[unit][*name];
        append_file(module, parser::SourceTokens::new(&source.text, file)?, self)?;
      }
    }
    if let Some(span) = self.tile_runtime {
      let input = parser::SourceTokens::new(&crate::tilelang::RUNTIME.text, span.file)?;
      append_file(module, input, self)?;
    }
    Ok(())
  }
}
