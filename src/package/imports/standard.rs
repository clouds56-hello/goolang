//! The compiler carries a single copy of each Goo source. Install a
//! dependency edge only in units that actually request the library.

use super::*;
use std::sync::LazyLock;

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
  pub(in crate::package) fn include_standard(&mut self, module: &Module) {
    let index = self.modules.len();
    let imports = module
      .imports
      .iter()
      .chain(module.block_imports.iter().flat_map(|b| &b.imports));
    for import in imports {
      let path = &import.dependency;
      if path.value.split("::").next() != Some("std") {
        continue;
      }
      let unit = self.files[path.span.file].unit;
      if self.has_namespace(unit, "std") {
        continue;
      }
      self.dependencies.resize_with(index, BTreeMap::new);
      self.dependencies[unit].insert("std".into(), index);
      self.standard = Some(index);
    }
    if self.standard.is_some() {
      let mut modules = BTreeMap::new();
      for &(name, _) in STANDARD.iter() {
        modules.insert(name.to_owned(), self.files.len());
        self.files.push(File::new(index, name.to_owned()));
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
    Ok(())
  }
}
