use super::*;
use goolang::{python, wasm};

#[test]
fn lexical_scope_and_module_paths() {
  for (src, message) in [
    ("fn main() { [1].chunks(1); }", "chunks"),
    ("use std::chunks;", "needs a module"),
    ("use std::iter::missing;", "has no declaration"),
    (
      "fn f() { use std::path::Path; } fn g() { Path::new(\"data\"); }",
      "Path",
    ),
    (
      "use mod std::iter; fn main() { chunks([1], 1); }",
      "unknown function",
    ),
    (
      "fn f() { use std::iter::chunks; } fn g() { [1].chunks(1); }",
      "chunks",
    ),
    ("use std::stats::mean; fn main() { mean([true]); }", "float"),
  ] {
    let pkg = Package::single(src);
    let text = pkg.render(&pkg.check().unwrap_err());
    assert!(text.contains(message), "{src}: {text}");
  }
  let pkg = Package::single(
    "
    use std::iter::chunks;
    struct Data { x: i32 }
    impl Data { fn chunks(self, n: i32) -> i32 { self.x + n } }
    fn main() { let d = Data { x: 2 }; assert(d.chunks(3) == chunks(d, 3)); }
    ",
  );
  let p = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  assert!(p.functions.iter().all(|f| !f.name.contains("@std")));
}

#[test]
fn paths_require_a_local_import_in_each_source_file() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(
    root,
    "app",
    "",
    r#"
    use std::path::Path;
    fn main() { println(str(cache::index(Path::new("a")))); }
  "#,
  );
  let helper = "fn index(base: Path) -> Path { base.join(\"index\") }";
  write(root, "app/src/cache.goo", helper);
  assert!(error(root).contains("Path"));
  write(
    root,
    "app/src/cache.goo",
    &format!("{helper} use std::path::Path;"),
  );
  let pkg = Package::load(root.join("app")).unwrap();
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn imported_standard_code_is_shared_across_packages() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(root, "lib", "", "pub use std::iter::chunks as batch;");
  package(
    root,
    "app",
    LIB,
    "use lib::batch; fn main() { batch([1], 2); other::run(); }",
  );
  write(root, "app/src/other.goo", "fn run() { [true].chunks(3); }");
  assert!(error(root).contains("chunks"));
  write(
    root,
    "app/src/other.goo",
    "fn run() { [true].chunks(3); } use std::iter::chunks;",
  );
  let mut pkg = Package::load(root.join("app")).unwrap();
  assert_eq!(pkg.dependency_count(), 1);
  let check = |pkg: &Package| pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let p = check(&pkg);
  assert_eq!(
    p.functions
      .iter()
      .filter(|f| f.name.ends_with("::chunks"))
      .count(),
    1
  );
  assert!(!p.functions.iter().any(|f| f.public));
  pkg.sources.reverse();
  let other = check(&pkg);
  assert_eq!(wasm::emit(&p).unwrap(), wasm::emit(&other).unwrap());
  assert_eq!(python::emit(&p).unwrap(), python::emit(&other).unwrap());
  assert_eq!(pkg.test_suite("").unwrap().names().count(), 0);
}

#[test]
fn explicit_std_names_keep_their_meaning() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let code = "use std::iter::chunks; fn main() { assert(chunks() == 7); }";
  let local = "pub fn chunks() -> i32 { 7 }";
  package(root, "app", "", code);
  write(root, "app/src/std/iter.goo", local);
  package(root, "dep", "", "");
  write(root, "dep/src/iter.goo", local);
  package(root, "client", "std = { path = '../dep' }", code);
  for folder in ["app", "client"] {
    let pkg = Package::load(root.join(folder)).unwrap();
    let p = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    assert_eq!(p.functions.len(), 2);
  }
}

#[test]
fn unused_standard_imports_have_no_artifact_cost() {
  let code = "pub fn inc(n: i32) -> i32 { n + 1 }";
  let plain = Package::single(code).check().unwrap();
  let extra = Package::single(format!(
    "use std::iter::chunks; use std::logging::{{trace, debug}}; use std::path::Path;
    use std::env::{{args, var}}; use std::fs::{{read_chunks, write_text}};
    use std::json::{{loads, dumps, load, dump, Value, read_lines}};
    use std::fs::read_lines as text_lines; {code}"
  ))
  .check()
  .unwrap();
  assert_eq!(wasm::emit(&plain).unwrap(), wasm::emit(&extra).unwrap());
  assert_eq!(python::emit(&plain).unwrap(), python::emit(&extra).unwrap());
}
