use super::*;

#[test]
fn visibility_must_agree_before_an_import_can_see_the_group() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (first, second) in [("pub ", ""), ("", "pub ")] {
    let lines = format!(
      "{first}multi fn rate(n: i32) -> i32 {{ n }}\n{second}multi fn rate(b: bool) -> i32 {{ 2 }}"
    );
    // A raw syntax module does not pass through the package binder.
    let syntax = goolang::parse(&lines).unwrap();
    let err = goolang::check(&syntax).unwrap_err();
    assert!(err.message.contains("agree on visibility"), "{err:?}");
    assert!(err.previous.is_some());
    package(root, "lib", "", &lines);
    for use_site in ["", "use lib::rate;", "pub use lib::module::rate;"] {
      package(root, "app", LIB, use_site);
      let err = error(root);
      assert!(err.contains("overloads must agree on visibility"), "{err}");
      assert!(err.contains("lib/src/module.goo:2:"), "{err}");
      assert!(err.contains("lib/src/module.goo:1:"), "{err}");
    }
    for receiver in ["", "self, "] {
      package(
        root,
        "lib",
        "",
        &format!(
          "pub struct Price {{}}
          impl Price {{ {first}multi fn rate({receiver}n: i32) -> i32 {{ n }} }}"
        ),
      );
      write(
        root,
        "lib/src/part.goo",
        &format!(
          "use module::Price as P;
          impl P {{ {second}multi fn rate({receiver}b: bool) -> i32 {{ 2 }} }}"
        ),
      );
      package(root, "app", LIB, "use lib::Price;");
      let err = error(root);
      assert!(err.contains("overloads must agree on visibility"), "{err}");
      assert!(err.contains("lib/src/module.goo:2:"), "{err}");
      assert!(err.contains("lib/src/part.goo:2:"), "{err}");
    }
    write(root, "lib/src/part.goo", "");
  }
}

#[test]
fn public_groups_keep_overload_and_entry_point_restrictions() {
  for (code, expected) in [
    ("pub multi fn main() {}", "main must be a single function"),
    ("#[test] pub multi fn check() {}", "invalid test function"),
    (
      "pub fn sum(n: i32) {} pub multi fn sum(n: bool) {}",
      "duplicate package name",
    ),
    (
      "pub multi fn f<T>(n: T) {} pub multi fn f<V>(n: V) {}",
      "duplicate overload",
    ),
    (
      "pub multi fn f(n: bool) { let x: i32 = false; }",
      "expected i32, found bool",
    ),
    (
      "struct S {} impl S { pub multi fn f(self) {} pub multi fn f(x: i32) {} }",
      "whether they take a receiver",
    ),
    (
      "enum E { Run } impl E { pub multi fn Run(self) {} }",
      "conflicts with an enum variant",
    ),
    (
      "pub multi fn f(x: i32) {} pub multi fn f(x: bool) {} fn g() { let h = f; }",
      "use a direct call",
    ),
  ] {
    let err = Package::single(code).check().unwrap_err();
    assert!(err.message.contains(expected), "{code} {err:?}");
  }

  let program = Package::single(
    "pub multi fn memory() {} pub multi fn size(n: i32) -> i32 { n }
    pub multi fn size(x: str) -> i32 { x.len() }",
  )
  .check()
  .unwrap();
  assert!(program.functions.is_empty());
  assert!(program.entry.is_none());
}

#[test]
fn groups_reexport_as_one_name_and_remain_separate_across_files() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "pub multi fn pick(n: i32) -> i32 { n }
    pub multi fn pick(s: str) -> i32 { s.len() }
    multi fn hidden(n: bool) {}
    multi fn hidden(n: str) {}",
  );
  write(
    root,
    "lib/src/front.goo",
    "pub use module::{pick, pick as select};",
  );
  package(
    root,
    "app",
    LIB,
    "use lib::{pick, select};
    fn read() -> i32 { 2.pick() + select(\"red\") }",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
  write(
    root,
    "lib/src/other.goo",
    "pub multi fn pick(value: bool) -> i32 { 3 }
    pub multi fn pick(value: [int]) -> i32 { 5 }",
  );
  for (source, expected) in [
    ("use lib::pick;", "ambiguous import `lib::pick`"),
    (
      "use lib::module::pick; use lib::other::pick;",
      "duplicate package name `pick`",
    ),
    (
      "use lib::front::pick; fn f() { pick(true); }",
      "no matching overload",
    ),
    (
      "use lib::other::pick; fn f() { 1.pick(); }",
      "no matching overload",
    ),
    (
      "use mod lib::front; fn f() { 1.pick(); }",
      "no method or function in scope",
    ),
    ("fn f() { select(1); }", "Add `use lib::front::select;`"),
    ("pub use lib::hidden;", "`lib::hidden` is private"),
  ] {
    package(root, "app", LIB, source);
    let err = error(root);
    assert!(err.contains(expected), "{source}\n{err}");
  }
  package(
    root,
    "app",
    LIB,
    "use lib::front::select;
    use lib::other::pick as flag;
    fn result() -> i32 { select(2) + flag(true) }",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn private_or_ambiguous_members_do_not_fall_back_to_a_public_function() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "pub struct Row {}
    impl Row {
      multi fn hidden(self) -> i32 { 0 }
      multi fn hidden(self, n: bool) -> i32 { 1 }
      pub multi fn combine(self, x: i32, y: i32 | bool) -> i32 { 1 }
      pub multi fn combine(self, x: i32 | bool, y: i32) -> i32 { 2 }
    }
    pub multi fn hidden(row: Row) -> i32 { 3 }
    pub multi fn combine(row: Row, x: i32, y: i32) -> i32 { 4 }",
  );
  for (expression, expected) in [
    ("hidden(row)", "method `hidden` is private"),
    ("row.hidden()", "method `hidden` is private"),
    ("row.combine(2, 3)", "ambiguous call"),
    ("combine(row, 2, 3)", "ambiguous call"),
    ("row.combine", "ambiguous method reference"),
    (
      "let cb: () => i32 = row.hidden",
      "method `hidden` is private",
    ),
    ("let cb: (Row) => i32 = Row::hidden", "`hidden` is private"),
    ("[row].map(Row::hidden)", "`hidden` is private"),
    (
      "let cb: (i32, i32) => i32 = row.combine",
      "no matching reference to `combine`",
    ),
    ("Row::combine", "use a direct call"),
  ] {
    package(
      root,
      "app",
      LIB,
      &format!("use lib::{{Row, combine, hidden}}; fn f(row: Row) {{ {expression}; }}"),
    );
    let err = error(root);
    assert!(err.contains(expected), "{expression}\n{err}");
  }
  package(
    root,
    "app",
    LIB,
    "use mod lib::module as api;
    fn f(row: api::Row) -> i32 { api::hidden(row) + api::combine(row, 2, 3) }",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}
