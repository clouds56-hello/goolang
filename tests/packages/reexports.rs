//! Public names keep the identity and access rules of their definitions.
use super::*;

#[test]
fn file_scope_and_visibility_apply_to_every_member_of_a_group() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "pub fn value() -> i32 { 3 } fn hidden() {}",
  );
  write(
    root,
    "app/src/mod.goo",
    "pub use lib::value as exposed; use lib::value; fn secret() {}",
  );
  for (source, expected) in [
    ("pub use mod::secret;", "`mod::secret` is private"),
    ("pub use mod::value;", "has no declaration `value`"),
    ("pub use lib::{value, hidden};", "`lib::hidden` is private"),
    ("pub use mod::{exposed, bad};", "has no declaration `bad`"),
    ("pub use missing::value;", "unknown dependency `missing`"),
    ("pub use mod lib::module;", "must name a declaration"),
    ("fn f() { pub use lib::value; }", "requires file scope"),
    ("pub use lib::value as _;", "an import needs a local name"),
    ("pub use lib::value as int;", "shadows a built-in type"),
    (
      "pub use lib::{value, value};",
      "duplicate package name `value`",
    ),
    (
      "pub use lib::value; use lib::value;",
      "duplicate package name `value`",
    ),
    (
      "use lib::value; pub use lib::value;",
      "duplicate package name `value`",
    ),
    (
      "fn value() {} pub use lib::value;",
      "duplicate package name `value`",
    ),
    (
      "pub use lib::value; pub use mod::exposed as value;",
      "duplicate package name `value`",
    ),
    ("fn f() { exposed(); }", "Add `use mod::exposed;`"),
    (
      "use mod mod as m; fn f() { exposed(); }",
      "Add `use mod::exposed;`",
    ),
    (
      "pub use m::exposed as x; use mod mod as m;",
      "Use `pub use mod::exposed as x;`",
    ),
  ] {
    package(root, "app", LIB, source);
    let err = error(root);
    assert!(err.contains(expected), "{source}\n{err}");
    if source.contains("secret") {
      assert!(err.contains("mod.goo:1:"), "{err}");
    }
  }
  package(
    root,
    "app",
    LIB,
    "fn read() -> i32 { mod::secret(); get() }
    pub use mod::exposed as get;",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn forwarding_a_dependency_does_not_grant_implementation_or_private_access() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "base",
    "",
    "pub struct Row { n: i32 }
    impl Row {
      pub fn read(self) -> i32 { self.secret() }
      fn secret(self) -> i32 { self.n }
      fn empty() -> Self { Self { n: 0 } }
    }
    pub fn other() {}",
  );
  package(
    root,
    "lib",
    "base = { path = '../base' }",
    "pub use base::Row as Line;",
  );
  write(root, "app/src/api.goo", "pub use lib::Line as Item;");
  for (imports, ty) in [
    ("", "api::Item"),
    ("use api::Item;", "Item"),
    ("use api::Item as Entry;", "Entry"),
    ("use mod api as front;", "front::Item"),
    ("pub use api::Item;", "Item"),
    ("pub use lib::Line as Entry;", "Entry"),
    ("use mod lib::module as remote;", "remote::Line"),
  ] {
    let source = format!("{imports} impl {ty} {{ fn install(self) {{}} }}");
    package(root, "app", LIB, &source);
    let err = error(root);
    assert!(err.contains("declared in this package"), "{source}\n{err}");
  }
  for (code, expected) in [
    (
      "fn read(x: api::Item) { x.secret(); }",
      "method `secret` is private",
    ),
    (
      "fn read(x: api::Item) { secret(x); }",
      "method `secret` is private",
    ),
    (
      "fn f() { api::Item::empty(); }",
      "associated function `empty` is private",
    ),
    ("use lib::other;", "has no declaration `other`"),
    ("pub use base::Row;", "unknown dependency `base`"),
  ] {
    package(root, "app", LIB, code);
    let err = error(root);
    assert!(err.contains(expected), "{code}\n{err}");
    assert!(!err.contains("= help: Add `use"), "{err}");
  }
}

#[test]
fn short_imports_and_hints_distinguish_unique_targets_from_distinct_declarations() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "lib", "", "pub fn extra(n: i32) -> i32 { n + 1 }");
  write(root, "lib/src/first.goo", "pub use module::extra;");
  write(root, "lib/src/second.goo", "pub use first::extra;");
  for (source, expected) in [
    ("fn f() { 1.extra(); }", "Add `use lib::first::extra;`"),
    ("fn f() { lib::extra(1); }", "Add `use mod lib::first;`"),
  ] {
    package(root, "app", LIB, source);
    let err = error(root);
    assert!(err.contains(expected), "{err}");
  }
  write(
    root,
    "lib/src/different.goo",
    "pub fn extra(n: i32) -> i32 { n + 2 }",
  );
  for source in [
    "fn f() { 1.extra(); }",
    "fn f() { lib::extra(1); }",
    "use lib::extra;",
    "pub use lib::extra;",
  ] {
    package(root, "app", LIB, source);
    let err = error(root);
    assert!(!err.contains("= help: Add `use"), "{err}");
    if source.contains("use ") {
      assert!(err.contains("ambiguous import `lib::extra`"), "{err}");
    }
  }
  package(
    root,
    "app",
    LIB,
    "pub use lib::second::extra;
    fn f() -> i32 { 1.extra() }",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn cycles_follow_names_instead_of_files_and_require_no_recursion() {
  let mut pkg = Package::single(
    "pub use other::call;
    pub fn answer() -> i32 { 42 }
    fn main() { println(call()); }",
  );
  pkg.sources.push(goolang::Source {
    path: "other.goo".into(),
    text: "pub use main::answer as call;".into(),
  });
  pkg.check().unwrap();
  for target in ["other::call", "main::call"] {
    pkg.sources[1].text = format!("pub use {target} as call;");
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains("re-export cycle"), "{err:?}");
    assert!(err.previous.is_some());
  }
  pkg.sources[1].text = (0..6000)
    .map(|i| format!("pub use other::name{} as name{i};\n", i + 1))
    .collect();
  pkg.sources[1]
    .text
    .push_str("pub use other::name0 as call; pub use main::answer as name6000;");
  pkg.check().unwrap();
  pkg.sources[1].text = pkg.sources[1].text.replace("main::answer", "other::name0");
  let err = pkg.check().unwrap_err();
  assert!(err.message.contains("re-export cycle"), "{err:?}");
}
