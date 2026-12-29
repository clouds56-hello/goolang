use super::*;
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn details(bytes: &[u8]) -> String {
  let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
  let mut metadata = String::new();
  archive
    .by_name("wheel_demo-1.2.0.dist-info/METADATA")
    .unwrap()
    .read_to_string(&mut metadata)
    .unwrap();
  metadata
}

fn diamond(root: &Path, reverse: bool) {
  package(root);
  let mut branches = [
    "math_helper = { path = 'helper' }",
    "secondary = { path = 'other' }",
  ];
  if reverse {
    branches.reverse();
  }
  write(
    root,
    "Goo.toml",
    &format!(
      r#"[package]
name = "internal"
version = "1.2.0"
[python]
name = "Wheel--Demo"
requires = ["Torch>=2.9", "Goo.Log", "ABC==1", "BIG>=18446744073709551619"]
[dependencies]
{}
"#,
      branches.join("\n")
    ),
  );
  for (dir, requires) in [
    ("helper", "['torch>=2.10', 'abc==1.0', 'Goo-Log>=1']"),
    (
      "other",
      "['Torch', 'abc>=1.0.0', 'goo_log>=1.0.0', 'big>=18446744073709551620']",
    ),
  ] {
    write(
      root,
      &format!("{dir}/Goo.toml"),
      &format!(
        "[package]\nname = '{dir}'\n[dependencies]\ncommon = {{ path = '../shared' }}\n[python]\nrequires = {requires}\n"
      ),
    );
  }
  write(root, "other/src/lib.goo", "pub fn value() -> i32 { 2 }");
  write(
    root,
    "shared/Goo.toml",
    "[package]\nname = 'common'\nversion = 'not-a-wheel-version'\n[python]\nname = 'class'\nrequires = ['Shared', 'ABC>=0.999.99', 'extra>=1.0.1']\n",
  );
  write(root, "shared/src/lib.goo", "pub fn value() -> i32 { 1 }");
}

#[test]
fn combine_the_complete_graph_in_stable_order() {
  let mut previous = None;
  for reverse in [false, true] {
    let dir = tempdir().unwrap();
    let root = dir.path();
    diamond(root, reverse);
    let package = goolang::Package::load(root).unwrap();
    assert_eq!(package.python_name(), Some("Wheel--Demo"));
    assert_eq!(package.dependency_count(), 3);
    assert_eq!(package.python_requirements().count(), 4);
    let mut extra = ["torch==2.10.0", "extra>=1", "shared", "ZZZ"];
    if reverse {
      extra.reverse();
    }
    let mut args = vec!["wheel", "src/lib.goo"];
    for value in extra {
      args.extend(["--requires", value]);
    }
    let output = success(root, &args);
    let bytes = fs::read(output.trim().strip_prefix("built ").unwrap()).unwrap();
    let metadata = details(&bytes);
    assert!(metadata.contains("Name: Wheel--Demo\n"));
    let requirements = metadata
      .lines()
      .filter_map(|line| line.strip_prefix("Requires-Dist: "))
      .collect::<Vec<_>>();
    assert_eq!(
      requirements,
      [
        "ABC==1",
        "big>=18446744073709551620",
        "extra>=1.0.1",
        "Goo-Log>=1",
        "Shared",
        "torch==2.10.0",
        "ZZZ",
      ]
    );
    if let Some(first) = previous {
      assert!(
        first == bytes,
        "manifest or argument order affected wheel bytes"
      );
    }
    previous = Some(bytes);
    let output = success(root, &["wheel", "--name", "other-name"]);
    assert!(output.contains("other_name-1.2.0-"));
  }
}

#[test]
fn conflicts_identify_both_sources_and_keep_existing_artifacts() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  diamond(root, false);
  let old = success(root, &["wheel"]);
  let file = Path::new(old.trim().strip_prefix("built ").unwrap());
  let saved = fs::read(file).unwrap();
  for (item, other, source) in [
    ("torch==2.9.99", "torch>=2.10", "helper/Goo.toml"),
    ("abc>=1.0.0.1", "ABC==1", "Goo.toml"),
    ("ABC==2", "ABC==1", "Goo.toml"),
    ("extra==1", "extra>=1.0.1", "shared/Goo.toml"),
  ] {
    let result = command(root, &["wheel", "--requires", item]);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    for expected in [
      "conflicting Python requirements",
      item,
      other,
      source,
      "--requires",
    ] {
      assert!(error.contains(expected), "{error}");
    }
  }
  for (items, expected) in [
    ("['abc==2']", "conflicting Python requirements"),
    ("['my.Name', 'MY--name==1']", "duplicate Python dependency"),
    ("['a>=1.0.0.01']", "invalid [python].requires"),
    ("['a,b']", "invalid [python].requires"),
    (
      "[\"x\\nRequires-Dist: injected\"]",
      "invalid [python].requires",
    ),
  ] {
    write(
      root,
      "shared/Goo.toml",
      &format!("[package]\nname = 'common'\n[python]\nrequires = {items}\n"),
    );
    let result = command(root, &["wheel"]);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
      error.contains(expected) && error.contains("shared/Goo.toml"),
      "{error}"
    );
    success(root, &["check", "-t", "wasm"]);
    success(root, &["build", "-t", "python"]);
    assert!(fs::read(file).unwrap() == saved);
  }
}

#[test]
fn wheel_metadata_does_not_change_portable_modules() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(root);
  success(root, &["build", "-t", "both", "--out-dir", "before"]);
  let manifest = fs::read_to_string(root.join("Goo.toml")).unwrap();
  write(
    root,
    "Goo.toml",
    &format!("{manifest}\n[python]\nname = 'my_module'\nrequires = ['absent>=1']\n"),
  );
  write(
    root,
    "helper/Goo.toml",
    "[package]\nname = 'math_helper'\n[python]\nrequires = ['absent==0']\n",
  );
  fails(root, &["wheel"], "conflicting Python requirements");
  success(root, &["build", "-t", "both", "--out-dir", "after"]);
  for suffix in ["pyc", "wasm"] {
    let file = format!("Wheel--Demo.{suffix}");
    let bytes = |dir: &str| fs::read(root.join(dir).join(&file)).unwrap();
    assert!(bytes("before") == bytes("after"), "{file} changed");
  }
}

#[test]
fn validate_table_types_on_load_and_selected_name_on_packaging() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "src/lib.goo", "pub fn value() -> i32 { 5 }");
  for table in ["['numbers']", "['numbers', ['torch']]", "'pkg'", "true"] {
    write(
      root,
      "Goo.toml",
      &format!("python = {table}\n[package]\nname = 'demo'\n"),
    );
    fails(root, &["check"], "Goo.toml");
  }
  let manifest = |field: &str| {
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname = 'demo'\nversion = '1'\n[python]\n{field}\n"),
    );
  };
  for bad in [
    "unknown = 0",
    "name = 4",
    "requires = 'pkg'",
    "requires = [1]",
  ] {
    manifest(bad);
    fails(root, &["check"], "Goo.toml");
  }
  manifest("name = 'import'");
  success(root, &["check"]);
  fails(root, &["wheel"], "invalid wheel name");
  success(root, &["wheel", "--name", "valid"]);
}
