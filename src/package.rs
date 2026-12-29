//! Package discovery and independent parsing of source files (RFC 0001).

mod graph;
mod imports;

pub(crate) use imports::Scopes;

use crate::{Diagnostic, parser, syntax::Module};
use graph::Graph;
use serde::Deserialize;
use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
};

const MANIFEST: &str = "Goo.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
  package: Metadata,
  #[serde(default)]
  dependencies: BTreeMap<String, Dependency>,
  #[serde(default)]
  native: BTreeMap<String, PathBuf>,
  #[serde(default, deserialize_with = "python_table")]
  python: PythonMetadata,
}

// Serde also accepts a struct's fields in a positional array. Require
// named fields even when the table uses TOML's inline form.
fn python_table<'de, D: serde::Deserializer<'de>>(input: D) -> Result<PythonMetadata, D::Error> {
  toml::Table::deserialize(input)?
    .try_into()
    .map_err(serde::de::Error::custom)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PythonMetadata {
  name: Option<String>,
  #[serde(default)]
  requires: Vec<String>,
  type_paths: Option<Vec<PathBuf>>,
}

impl PythonMetadata {
  fn roots(&self, root: &Path) -> Vec<PathBuf> {
    if let Some(paths) = &self.type_paths {
      paths.iter().map(|p| root.join(p)).collect()
    } else if root.is_absolute() {
      vec![root.join("stubs"), root.to_owned(), root.join("src")]
    } else {
      // Package::single has no directory on disk.
      Vec::new()
    }
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependency {
  path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
  name: String,
  version: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Source {
  pub path: PathBuf,
  pub text: String,
}

/// One compilation unit. The order of this vector only determines diagnostic order.
#[derive(Clone, Debug)]
pub struct Package {
  pub name: String,
  pub version: Option<String>,
  pub root: PathBuf,
  pub sources: Vec<Source>,
  native: BTreeMap<String, PathBuf>,
  python: PythonMetadata,
  graph: Graph,
}

fn read(path: &Path) -> Result<String, String> {
  fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<(), String> {
  let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
  for entry in entries {
    let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = entry.path();
    let kind = entry
      .file_type()
      .map_err(|e| format!("{}: {e}", path.display()))?;
    if kind.is_file() && path.extension().is_some_and(|ext| ext == "goo") {
      paths.push(path);
    } else if kind.is_dir() && !path.join(MANIFEST).is_file() {
      collect(&path, paths)?;
    }
  }
  Ok(())
}

pub fn valid_package_name(name: &str) -> bool {
  let mut bytes = name.bytes();
  bytes
    .next()
    .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
    && bytes.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
}

impl Package {
  pub fn load(input: impl AsRef<Path>) -> Result<Self, String> {
    let path = input.as_ref();
    let path = path
      .canonicalize()
      .map_err(|e| format!("{}: {e}", path.display()))?;
    let is_source = path.is_file() && path.extension().is_some_and(|ext| ext == "goo");
    if !is_source && !path.is_dir() && path.file_name().is_none_or(|name| name != MANIFEST) {
      return Err(format!(
        "expected a package directory, {MANIFEST}, or .goo file, got {}",
        path.display()
      ));
    }
    let dir = if path.is_dir() {
      &path
    } else {
      path.parent().unwrap()
    };
    if let Some(root) = dir.ancestors().find(|dir| dir.join(MANIFEST).is_file())
      && (!is_source || path.starts_with(root.join("src")))
    {
      return Self::from_manifest(root);
    }
    if is_source {
      let name = path.file_stem().unwrap().to_string_lossy().into_owned();
      return Ok(Package {
        name,
        root: dir.to_owned(),
        version: None,
        native: BTreeMap::new(),
        python: PythonMetadata::default(),
        graph: Graph::default(),
        sources: vec![Source {
          text: read(&path)?,
          path,
        }],
      });
    }
    Err(format!(
      "no {MANIFEST} found in {} or its ancestors",
      dir.display()
    ))
  }

  fn from_manifest(root: &Path) -> Result<Self, String> {
    let Manifest {
      package: Metadata { name, version },
      dependencies,
      native,
      python,
    } = Self::manifest(root)?;
    Ok(Self {
      name,
      version,
      native,
      python,
      root: root.to_owned(),
      sources: Self::read_sources(root)?,
      graph: Graph::load(root, dependencies)?,
    })
  }

  fn manifest(root: &Path) -> Result<Manifest, String> {
    let path = root.join(MANIFEST);
    let mut manifest: Manifest =
      toml::from_str(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = &manifest.package.name;
    if !valid_package_name(name) {
      return Err(format!("{}: invalid package name {name:?}", path.display()));
    }
    for (alias, archive) in &mut manifest.native {
      if !parser::valid_identifier(alias) || alias == "_" {
        return Err(format!(
          "{}: invalid native library name `{alias}`",
          path.display()
        ));
      }
      if archive.is_absolute()
        || archive.extension().is_none_or(|ext| ext != "a")
        || archive.as_os_str().as_encoded_bytes().contains(&0)
      {
        return Err(format!(
          "{}: native.{alias} requires a relative .a archive path",
          path.display()
        ));
      }
      // Package roots are canonical. Sibling bindings can name a
      // common archive with leading ../ without opening it at check time.
      // Keep internal parent traversals intact in case they cross a symlink.
      let mut base = root;
      let mut relative = archive.as_path();
      while let Ok(rest) = relative.strip_prefix("..") {
        base = base.parent().unwrap_or(base);
        relative = rest;
      }
      *archive = base.join(relative);
    }
    if let Some(roots) = &manifest.python.type_paths
      && roots.iter().any(|p| p.as_os_str().is_empty())
    {
      return Err(format!(
        "{}: empty path in python.type_paths",
        path.display()
      ));
    }
    Ok(manifest)
  }

  fn read_sources(root: &Path) -> Result<Vec<Source>, String> {
    let dir = root.join("src");
    if dir.is_symlink() || !dir.is_dir() || dir.join(MANIFEST).is_file() {
      return Err(format!("expected a source directory at {}", dir.display()));
    }
    let mut paths = vec![];
    collect(&dir, &mut paths)?;
    if paths.is_empty() {
      return Err(format!("no .goo files under {}", dir.display()));
    }
    paths.sort();
    paths
      .into_iter()
      .map(|path| {
        Ok(Source {
          text: read(&path)?,
          path,
        })
      })
      .collect()
  }

  /// Construct a single in-memory package, e.g. for a host embedding the compiler.
  pub fn single(source: impl Into<String>) -> Self {
    Self {
      name: "main".to_owned(),
      version: None,
      native: BTreeMap::new(),
      python: PythonMetadata::default(),
      root: PathBuf::from("."),
      graph: Graph::default(),
      sources: vec![Source {
        path: "main.goo".into(),
        text: source.into(),
      }],
    }
  }

  /// Number of distinct local dependencies, including transitive ones.
  pub fn dependency_count(&self) -> usize {
    self.graph.units.len().saturating_sub(1)
  }

  /// Explicit Python wheel name of this package, before any CLI override.
  pub fn python_name(&self) -> Option<&str> {
    self.python.name.as_deref()
  }

  fn python_settings(&self) -> impl Iterator<Item = (&Path, &PythonMetadata)> {
    std::iter::once((self.root.as_path(), &self.python)).chain(
      self
        .graph
        .units
        .iter()
        .skip(1)
        .map(|u| (u.root.as_path(), &u.python)),
    )
  }

  /// Python requirements and their source manifest, once per declaring package.
  pub fn python_requirements(&self) -> impl Iterator<Item = (PathBuf, &[String])> {
    self
      .python_settings()
      .filter(|(_, python)| !python.requires.is_empty())
      .map(|(root, python)| (root.join(MANIFEST), python.requires.as_slice()))
  }

  fn inputs(&self) -> impl Iterator<Item = (usize, &Source)> {
    self
      .sources
      .iter()
      .map(|s| (0, s))
      .chain(self.graph.sources.iter().map(|(unit, s)| (*unit, s)))
  }

  pub(crate) fn source(&self, file: usize) -> &Source {
    if let Some(source) = self.sources.get(file) {
      return source;
    }
    let index = file - self.sources.len();
    if let Some((_, source)) = self.graph.sources.get(index) {
      return source;
    }
    let bundled = index - self.graph.sources.len();
    if bundled == imports::STANDARD.len() {
      return &crate::tilelang::RUNTIME;
    }
    &imports::STANDARD[bundled].1
  }

  pub fn parse(&self) -> Result<Module, Diagnostic> {
    let mut scopes = Scopes::discover(self)?;
    let scanned = scopes.type_owners(self)?;
    let mut module = self.parse_files(&scopes, scanned)?;
    scopes.include_standard(&module);
    scopes.parse_standard(&mut module)?;
    scopes.bind(&self.graph, &module)?;
    if module.imports.iter().any(|i| i.public) && scopes.confirm_type_owners() {
      // The imports and item headers are unchanged. Only the resolved
      // type versus file choice in expression and pattern paths can differ.
      drop(module);
      module = self.parse_files(&scopes, BTreeMap::new())?;
      scopes.parse_standard(&mut module)?;
    }
    scopes.qualify(&mut module)?;
    module.scopes = scopes;
    parser::finish(module)
  }

  fn parse_files<'s>(
    &'s self,
    scopes: &Scopes,
    mut scanned: BTreeMap<usize, parser::SourceTokens<'s>>,
  ) -> Result<Module, Diagnostic> {
    let mut module = Module::default();
    for (file, (_, source)) in self.inputs().enumerate() {
      let input = match scanned.remove(&file) {
        Some(input) => input,
        None => parser::SourceTokens::new(&source.text, file)?,
      };
      append_file(&mut module, input, scopes)?;
    }
    Ok(module)
  }

  pub fn render(&self, diagnostic: &Diagnostic) -> String {
    let source = self.source(diagnostic.span.file);
    let mut result = diagnostic.render(&source.path.to_string_lossy(), &source.text);
    if let Some(span) = &diagnostic.previous {
      let source = self.source(span.file);
      let (line, column) = span.location(&source.text);
      result.push_str(&format!(
        "\n  = note: first declared at {}:{line}:{column}",
        source.path.display()
      ));
    }
    for site in &diagnostic.expansions {
      let source = self.source(site.span.file);
      let (line, column) = site.span.location(&source.text);
      result.push_str(&format!(
        "\n  = note: in expansion of `{}` at {}:{line}:{column}",
        site.value,
        source.path.display()
      ));
    }
    result
  }
}

fn append_file(
  module: &mut Module,
  input: parser::SourceTokens<'_>,
  scopes: &Scopes,
) -> Result<(), Diagnostic> {
  let parsed = parser::parse_file(input, scopes)?;
  module.items.extend(parsed.items);
  module.python_stubs.extend(parsed.python_stubs);
  module.imports.extend(parsed.imports);
  module.block_imports.extend(parsed.block_imports);
  module.standard_paths.extend(parsed.standard_paths);
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::tempdir;

  fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
  }

  const META: &str = "[package]\nname = 'parity'\nversion = '0.1.0'";

  #[test]
  fn all_member_paths_select_the_entire_package() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write(root, MANIFEST, META);
    write(root, "src/main.goo", "fn main() {}");
    write(root, "src/math/n.goo", "const n: i32 = 4;");
    write(root, "src/ignored.txt", "skip");
    write(root, "src/sub/Goo.toml", META);
    write(root, "src/sub/src/bad.goo", "ignored in outer package");
    write(root, "scratch.goo", "fn scratch() {}");
    #[cfg(unix)]
    std::os::unix::fs::symlink(root, root.join("src/loop")).unwrap();
    for selector in [
      ".",
      MANIFEST,
      "src",
      "src/math",
      "src/math/n.goo",
      "src/main.goo",
    ] {
      let pkg = Package::load(root.join(selector)).unwrap();
      assert_eq!(pkg.name, "parity");
      assert_eq!(pkg.version.as_deref(), Some("0.1.0"));
      assert_eq!(pkg.sources.len(), 2);
      assert_eq!(pkg.parse().unwrap().items.len(), 2);
    }
    assert_eq!(
      Package::load(root.join("scratch.goo")).unwrap().name,
      "scratch"
    );
    let nested = Package::load(root.join("src/sub")).unwrap();
    assert!(nested.parse().is_err());
  }

  #[test]
  fn files_have_independent_syntax_and_diagnostics() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write(root, MANIFEST, META);
    write(root, "src/a.goo", "/* start of comment");
    write(root, "src/b.goo", "*/");
    let pkg = Package::load(root).unwrap();
    let msg = pkg.render(&pkg.parse().unwrap_err());
    assert!(msg.contains("a.goo:1:1") && msg.contains("unterminated"));
    write(root, "src/a.goo", "");
    let pkg = Package::load(root).unwrap();
    assert!(pkg.render(&pkg.parse().unwrap_err()).contains("b.goo:1:1"));
  }

  #[test]
  fn invalid_inputs_are_rejected() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    assert!(Package::load(root).is_err());
    write(root, MANIFEST, "[package]\nname = '../bad'");
    assert!(
      Package::load(root)
        .unwrap_err()
        .contains("invalid package name")
    );
    write(root, MANIFEST, "not a manifest");
    assert!(Package::load(root).unwrap_err().contains(MANIFEST));
    write(root, MANIFEST, META);
    write(root, "src/empty.txt", "");
    assert!(Package::load(root).unwrap_err().contains("no .goo files"));
  }
}
