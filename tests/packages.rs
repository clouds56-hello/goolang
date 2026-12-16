//! Check visibility, graph identity and diagnostics independently of a host.
use goolang::Package;
use std::{fs, path::Path};
use tempfile::tempdir;

fn write(root: &Path, file: &str, text: &str) {
  let path = root.join(file);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn package(root: &Path, folder: &str, deps: &str, code: &str) {
  let path = root.join(folder);
  // Distinct directories with the same display name must stay independent.
  write(
    &path,
    "Goo.toml",
    &format!("[package]\nname = 'same'\n[dependencies]\n{deps}"),
  );
  write(&path, "src/module.goo", code);
}

fn error(root: &Path) -> String {
  let pkg = Package::load(root.join("app")).unwrap();
  let error = pkg.check().unwrap_err();
  pkg.render(&error)
}

const LIB: &str = "lib = { path = '../lib' }";

#[test]
fn import_rules_and_source_locations() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "pub fn add_two(x: i32) -> i32 { x + hidden }\nconst hidden: i32 = 2;",
  );
  for (source, message) in [
    ("use lib::hidden;", "`lib::hidden` is private"),
    ("use lib::absent;", "has no declaration `absent`"),
    ("use nope::add_two;", "unknown dependency `nope`"),
    ("use lib::add_two as _;", "needs a local name"),
    ("use lib::add_two as int;", "shadows a built-in type"),
    (
      "use lib::add_two; fn add_two() {}",
      "duplicate package name `add_two`",
    ),
    (
      "use lib::{add_two, add_two};",
      "duplicate package name `add_two`",
    ),
    (
      "use lib::add_two as f; use lib::add_two as f;",
      "duplicate package name `f`",
    ),
    ("use lib::{};", "at least one name"),
    ("use lib::add_two", "expected `;`"),
    ("fn f() { add_two(1); }", "unknown function `add_two`"),
    ("fn f() { println(hidden); }", "unknown name `hidden`"),
  ] {
    package(root, "app", LIB, source);
    let err = error(root);
    assert!(
      err.contains(message) && err.contains("app/src/module.goo:1:"),
      "{source}: {err}"
    );
    if message.contains("private") {
      assert!(err.contains("lib/src/module.goo:2:"), "{err}");
    }
  }
  let module = goolang::parse("use lib::add_two;").unwrap();
  assert!(
    goolang::check(&module)
      .unwrap_err()
      .message
      .contains("unknown dependency")
  );
  let pkg = Package::single("use lib::add_two;");
  assert!(
    pkg
      .check()
      .unwrap_err()
      .message
      .contains("unknown dependency")
  );
}

#[test]
fn package_names_do_not_capture_unrelated_names_or_skip_unused_members() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(
    root,
    "app",
    LIB,
    "
    struct Local { n: i32 }
    fn hidden() -> i32 { 2 }
    fn compute() -> i32 { 2 }
    const NUMBER: i32 = 2;
    type Own = i32;
    fn main() {}
  ",
  );
  for (code, message) in [
    ("fn f() { hidden(); }", "unknown function `hidden`"),
    ("fn f() { let f = compute; }", "unknown name `compute`"),
    (
      "fn f() { let x = Local { n: 3 }; }",
      "unknown struct `Local`",
    ),
    ("fn f(x: Own) {}", "unknown type `Own`"),
    ("type Bad = Own;", "unknown type `Own`"),
    ("fn f() { println(NUMBER); }", "unknown name `NUMBER`"),
    ("const N: i32 = NUMBER;", "unknown constant `NUMBER`"),
    ("fn unused() -> bool { 1 }", "expected bool"),
    (
      "#[test] fn bad() { let forgotten = 42; forgotten = 1; }",
      "immutable",
    ),
    ("fn main(x: i32) {}", "main must be a single function"),
    ("type A = B; type B = A;", "type alias cycle"),
    ("const A: i32 = B; const B: i32 = A;", "constant cycle"),
    ("fn ok() {} /*", "unterminated"),
  ] {
    package(root, "lib", "", &format!("fn previous() {{}}\n{code}"));
    let err = error(root);
    assert!(
      err.contains(message) && err.contains("lib/src/module.goo:2:"),
      "{code}: {err}"
    );
  }
}

#[test]
fn imported_names_are_local_unless_deliberately_exposed() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(
    root,
    "base",
    "",
    "pub struct Item { n: i32 } pub fn id<T>(x: T) -> T { x }",
  );
  package(
    root,
    "lib",
    "base = { path = '../base' }",
    "
    use base::{Item, id as select};
    pub type Public = Item;
    pub fn create(n: i32) -> Public { select(Item { n }) }
  ",
  );
  for (source, expected) in [
    ("use lib::Item;", "has no declaration `Item`"),
    ("use lib::select;", "has no declaration `select`"),
    ("use base::id;", "unknown dependency `base`"),
    (
      "use lib::Public as T; fn f<T>(x: T) {}",
      "shadows a package type",
    ),
  ] {
    package(root, "app", LIB, source);
    assert!(error(root).contains(expected));
  }
  package(
    root,
    "app",
    LIB,
    "
    use lib::{Public as Item, create};
    fn main() {
      let first = create(3);
      let second = Item { n: 4 };
      let Item { n } = first;
      assert(n + second.n == 7);
    }
  ",
  );
  let pkg = Package::load(root.join("app")).unwrap();
  assert_eq!(pkg.dependency_count(), 2);
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn identity_uses_directories_even_with_multiple_paths_and_equal_package_names() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = "pub enum Flag { On, Off } pub fn read(flag: Flag) -> bool {
    match flag { Flag::On => true, Flag::Off => false }
  }";
  package(root, "one", "", source);
  package(root, "two", "", source);
  let code = "use first::Flag; use second::read; fn main() { println(read(Flag::On)); }";
  package(
    root,
    "app",
    "first = { path = '../one' }\nsecond = { path = '../two' }",
    code,
  );
  let err = error(root);
  assert!(
    err.contains("expected second::Flag, found first::Flag"),
    "{err}"
  );
  package(
    root,
    "app",
    "first = { path = '../one' }\nsecond = { path = '../two/../one' }",
    code,
  );
  let pkg = Package::load(root.join("app")).unwrap();
  assert_eq!(pkg.dependency_count(), 1);
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn invalid_dependencies_diagnose_their_own_manifest_or_cycle() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (dep, message) in [
    ("missing = { path = '../unknown' }", "dependency `missing`"),
    ("missing = { path = 'src' }", "src/Goo.toml"),
    ("empty = { path = '' }", "expected a package directory"),
    ("not-a-name = { path = '.' }", "invalid dependency key"),
    ("while = { path = '.' }", "invalid dependency key"),
    ("_ = { path = '.' }", "invalid dependency key"),
    ("self = { path = '.' }", "package dependency cycle"),
    ("item = { path = '.', typo = 1 }", "unknown field"),
    ("item = { version = '3' }", "unknown field"),
  ] {
    package(root, "app", dep, "fn main() {}");
    let err = Package::load(root.join("app")).unwrap_err();
    assert!(
      err.contains(message) && err.contains("app/Goo.toml"),
      "{dep}: {err}"
    );
  }
  package(root, "app", LIB, "");
  package(root, "lib", "other = { path = '../other' }", "");
  package(root, "other", LIB, "");
  let err = Package::load(root.join("app")).unwrap_err();
  assert!(err.contains("package dependency cycle"), "{err}");
  assert!(!err.contains("app/Goo.toml"), "{err}");
  assert_eq!(err.matches("lib/Goo.toml").count(), 2);
  assert_eq!(err.matches("other/Goo.toml").count(), 1);
}

#[test]
fn associated_functions_follow_the_defining_package_through_aliases() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "
    pub struct Boxed<T> { value: T }
    pub type Count = Boxed<i32>;
    impl<U> Boxed<U> {
      fn hidden(value: U) -> Self { Self { value } }
      fn secret(self) -> U { self.value }
    }
    ",
  );
  write(
    root,
    "lib/src/helpers.goo",
    "impl<T> Boxed<T> {
      pub fn make(value: T) -> Self { Self::hidden(value) }
      pub fn read(self) -> T { self.secret() }
    }",
  );
  for (code, message) in [
    (
      "use lib::Boxed as B; impl<T> B<T> { fn extra() {} }",
      "impl target `B` must be a struct or enum declared in this package",
    ),
    (
      "use lib::Boxed; fn f() { Boxed::hidden(5); }",
      "associated function `hidden` is private",
    ),
    (
      "use lib::Count; type N = Count; fn f() { let c = N::hidden; }",
      "associated function `hidden` is private",
    ),
    (
      "use lib::Count; fn f() { Count::make(3).secret(); }",
      "method `secret` is private",
    ),
    (
      "use lib::Count; fn f() { let g = Count::make(4).secret; }",
      "method `secret` is private",
    ),
    (
      "use lib::Count; fn f() { let g = Count::secret; }",
      "method `secret` is private",
    ),
    ("use lib::make;", "has no declaration `make`"),
  ] {
    package(root, "app", LIB, code);
    let err = error(root);
    assert!(
      err.contains(message) && err.contains("app/src/module.goo:"),
      "{err}"
    );
    if message.contains("is private") {
      assert!(err.contains("lib/src/module.goo:"), "{err}");
    }
  }
  package(
    root,
    "app",
    LIB,
    "use lib::{Boxed, Count};
    fn f() -> Boxed<i32> {
      let read = Count::make(5).read;
      Count::make(read())
    }",
  );
  let pkg = Package::load(root.join("app")).unwrap();
  pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
}
