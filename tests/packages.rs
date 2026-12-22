//! Check visibility, graph identity and diagnostics independently of a host.
use goolang::Package;
use std::{fs, path::Path};
use tempfile::tempdir;

#[path = "packages/public_overloads.rs"]
mod public_overloads;
#[path = "packages/reexports.rs"]
mod reexports;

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
    "impl<T> module::Boxed<T> {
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
    (
      "use lib::Count; fn f() { secret(Count::make(3)); }",
      "method `secret` is private",
    ),
    (
      "use lib::Count; fn secret(n: Count) {} fn f() { secret(Count::make(3)); }",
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
      let boxed = Count::make(read());
      Count::make(boxed.read())
    }",
  );
  let pkg = Package::load(root.join("app")).unwrap();
  pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
}

#[test]
fn only_the_current_files_declarations_and_imports_are_unqualified() {
  let root = tempdir().unwrap();
  let dir = root.path();
  package(dir, "app", "", "");
  write(
    dir,
    "app/src/module_a.goo",
    "
    fn func(n: i32) -> i32 { n + limit }
    const limit: Count = 1;
    type Count = i32;
    struct Point { x: i32 }
  ",
  );
  write(
    dir,
    "app/src/other.goo",
    "
    use module_a::{func, func as renamed, limit, Count, Point};
    fn call(n: Count) -> i32 { renamed(Point { x: n }.x) + n.func() + limit }
  ",
  );
  for (code, missing) in [
    ("fn f() { func(1); }", "func"),
    ("fn f() { 1.func(); }", "func"),
    ("fn f() { let x = func; }", "func"),
    ("fn f() { println(limit); }", "limit"),
    ("fn f(n: Count) {}", "Count"),
    ("fn f(n: Point) {}", "Point"),
  ] {
    write(dir, "app/src/module.goo", code);
    let err = error(dir);
    assert!(err.contains(&format!("use module_a::{missing};")), "{err}");
    assert!(err.contains("module.goo:1:"), "{err}");
  }
  for (code, diagnostic) in [
    ("fn f() { renamed(1); }", "unknown function `renamed`"),
    (
      "fn f() { other::func(1); }",
      "unknown function `other::func`",
    ),
    ("use other::renamed;", "has no declaration `renamed`"),
    (
      "use module_a::func; fn func() {}",
      "duplicate package name `func`",
    ),
    ("fn f(n: Point) {}", "unknown type `Point`"),
    ("const n: i32 = limit;", "unknown constant `limit`"),
  ] {
    write(dir, "app/src/module.goo", code);
    let err = error(dir);
    assert!(err.contains(diagnostic), "{err}");
  }
}

#[test]
fn identical_spelling_never_unifies_types_or_combines_sibling_overloads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "app", "", "");
  for (module, ty) in [("east", "str"), ("west", "bool")] {
    write(
      root,
      &format!("app/src/{module}.goo"),
      &format!(
        "
      struct Flag {{ id: i32 }}
      multi fn select(x: {ty}) -> {ty} {{ x }}
      multi fn select(x: i32) -> i32 {{ x }}
      fn score() -> i32 {{ 1 }}
    "
      ),
    );
  }
  for (code, message) in [
    (
      "fn test(x: east::Flag) -> west::Flag { x }",
      "expected west::Flag, found east::Flag",
    ),
    (
      "use east::select; fn f() { select(true); }",
      "no matching overload",
    ),
    (
      "use west::select; fn f() { \"x\".select(); }",
      "no matching overload",
    ),
    ("fn f() { score(); }", "unknown function `score`"),
    (
      "fn f() { let f = east::score => 2; }",
      "a lambda parameter must be a local name",
    ),
    (
      "fn f() { let west::value = 2; }",
      "expected a struct or enum pattern",
    ),
  ] {
    write(root, "app/src/module.goo", code);
    let err = error(root);
    assert!(err.contains(message), "{err}");
    assert!(!err.contains("= help: Add `use"), "{err}");
  }
}

#[test]
fn importing_the_exact_dependency_module_keeps_visibility_and_identity() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "lib", "", "pub fn sample() -> i32 { 5 }");
  write(
    root,
    "lib/src/nested/second.goo",
    "
    pub fn sample() -> i32 { 6 }
    fn private() {}
    use module::sample as alias;
  ",
  );
  write(root, "app/src/lib.goo", "fn sample() -> i32 { 7 }");
  for (code, message) in [
    ("use lib::sample;", "ambiguous import `lib::sample`"),
    (
      "use lib::nested::second::private;",
      "`lib::nested::second::private` is private",
    ),
    (
      "use lib::nested::second::alias;",
      "has no declaration `alias`",
    ),
    ("use lib::module::private;", "has no declaration `private`"),
  ] {
    package(root, "app", LIB, code);
    let err = error(root);
    assert!(err.contains(message), "{err}");
  }
  package(
    root,
    "app",
    LIB,
    "
    fn main() { assert(left() + right() + sample() == 18); }
    use lib::module::sample as left;
    use lib::nested::second::{sample as right};
    use package::lib::sample;
  ",
  );
  let pkg = Package::load(root.join("app")).unwrap();
  pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
}

#[test]
fn duplicate_entries_report_both_files_and_constants_keep_cycle_checks() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(root, "app", "", "\nfn main() {}");
  write(root, "app/src/other.goo", "\n\nfn main() {}");
  let err = error(root);
  assert!(
    err.contains("other.goo:3:4") && err.contains("module.goo:2:4"),
    "{err}"
  );
  write(root, "app/src/module.goo", "const N: i32 = other::M;");
  write(
    root,
    "app/src/other.goo",
    "use module::N; const M: i32 = N;",
  );
  let err = error(root);
  assert!(err.contains("constant cycle"), "{err}");
}

#[test]
fn explicit_selectors_never_fall_back_to_a_method_or_field() {
  for (body, message) in [
    ("x.::read()", "unknown function `read`"),
    ("::read(x)", "unknown function `read`"),
    ("x.::callback()", "unknown function `callback`"),
    ("x.missing::read()", "missing"),
    ("x.::read", "expected `(` after a function selector"),
    ("::read", "expected `(` after a function selector"),
    ("x.main::read", "expected `(` after a function selector"),
    ("x.::sum()", "cannot call"),
  ] {
    let pkg = Package::single(format!(
      r#"
      struct T {{ callback: () => i32 }}
      impl T {{ fn read(self) -> i32 {{ 3 }} fn sum(self) -> i32 {{ 4 }} }}
      fn f(x: T) {{ let sum = 0; {body}; }}
    "#
    ));
    let error = pkg.render(&pkg.check().unwrap_err());
    assert!(error.contains(message), "{body}: {error}");
  }
}

#[test]
fn uniform_calls_reject_hidden_names_and_report_the_selected_method() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "app", "", "");
  write(
    root,
    "app/src/module_a.goo",
    "
    struct Row { value: i32 }
    impl Row {
      fn sum(self) -> i32 { self.value }
      fn score(self, x: i32) -> i32 { self.value + x }
      fn static_only(row: Row) -> i32 { row.value }
    }
    fn func(r: Row) -> i32 { r.value + 1 }
    fn sum(r: Row, x: i32) -> i32 { x }
    fn score(r: Row, x: str) -> str { x }
    ",
  );
  write(
    root,
    "app/src/other.goo",
    "use module_a::func; fn visible(r: module_a::Row) -> i32 { r.func() }",
  );
  for (imports, call, message) in [
    ("", "func(row)", "unknown function `func`"),
    ("", "row.func()", "no field `func`"),
    (
      "",
      "func([row for _ in range(1)][0])",
      "unknown function `func`",
    ),
    ("", "[row for _ in range(1)][0].func()", "no field `func`"),
    ("", "row.func(extra: 3)", "no field `func`"),
    ("", "row.func::<i32>()", "no field `func`"),
    ("", "row.func::<i32>(extra: 3)", "no field `func`"),
    (
      "use module_a::func as apply;",
      "func(row)",
      "unknown function `func`",
    ),
    (
      "use module_a::func as apply;",
      "row.func()",
      "no field `func`",
    ),
    ("", "static_only(row)", "unknown function `static_only`"),
    ("", "row.static_only()", "requires a type-qualified path"),
    (
      "",
      "let saved = sum",
      "prelude function `sum` needs a callback type",
    ),
    (
      "",
      "sum(self: row)",
      "named arguments require a declared function",
    ),
    (
      "use module_a::sum;",
      "sum(row, 1)",
      "expected 0 arguments, found 1",
    ),
    (
      "use module_a::sum;",
      "row.sum(1)",
      "expected 0 arguments, found 1",
    ),
    (
      "use module_a::score;",
      "score(row, \"a\")",
      "expected i32, found str",
    ),
    (
      "use module_a::score;",
      "row.score(\"a\")",
      "expected i32, found str",
    ),
    (
      "use module_a::score;",
      "score([row for _ in range(1)][0], \"a\")",
      "expected i32, found str",
    ),
    (
      "use module_a::score;",
      "[row for _ in range(1)][0].score(\"a\")",
      "expected i32, found str",
    ),
    (
      "",
      "let sum = 5; [1].sum()",
      "cannot call a value of type i32",
    ),
    (
      "",
      "let sum = 5; sum([1])",
      "cannot call a value of type i32",
    ),
    (
      "",
      "let sum = (x: str) => x; [1].sum()",
      "expected str, found [i32]",
    ),
    (
      "",
      "let sum = (x: str) => x; sum([1])",
      "expected str, found [i32]",
    ),
  ] {
    write(
      root,
      "app/src/module.goo",
      &format!("use module_a::Row; {imports} fn f(row: Row) {{ {call}; }}"),
    );
    let err = error(root);
    assert!(err.contains(message), "{call}: {err}");
    if call == "let saved = sum" {
      assert!(err.contains("use module_a::sum;"), "{call}: {err}");
    }
    if imports.is_empty() && call.contains("func") {
      assert!(err.contains("use module_a::func;"), "{call}: {err}");
    }
  }
}

#[test]
fn constant_calls_respect_later_declarations_and_imports_in_both_forms() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "app", "", "");
  write(root, "app/src/settings.goo", "const upper: i32 = 12;");
  for arg in ["upper(\"hi\")", "\"hi\".upper()"] {
    for decl in ["const upper: i32 = 12;", "use settings::upper;"] {
      for body in [
        format!("const TEXT: str = {arg};"),
        format!("fn f() {{ {arg}; }}"),
      ] {
        let path = "app/src/module.goo";
        write(root, path, &format!("{body} {decl}"));
        let err = error(root);
        assert!(err.contains("cannot call a value of type i32"), "{err}");
      }
    }
  }
  write(
    root,
    "app/src/module.goo",
    "const x: str = \"hi\".upper(); const y: str = upper(\"hi\");",
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn type_paths_suggest_the_file_only_for_an_explicit_module_function() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(
    root,
    "app/src/model.goo",
    "struct Point {} enum State { Empty }",
  );
  for name in ["Point", "State"] {
    write(
      root,
      &format!("app/src/model/{name}.goo"),
      "fn make() -> i32 { 2 } const count: i32 = 4;",
    );
    for member in ["make", "count", "absent"] {
      let path = format!("model::{name}::{member}");
      package(root, "app", "", &format!("fn f() {{ {path}(); }}"));
      let pkg = Package::load(root.join("app")).unwrap();
      let err = pkg.check().unwrap_err();
      assert!(err.message.contains(member), "{}", pkg.render(&err));
      let hint =
        (member == "make").then(|| format!("Use `package::{path}` to select the module function."));
      assert_eq!(err.help, hint);
    }
  }
  // A file's import shadows a name in that file only.
  write(root, "app/src/model.goo", "use other::Point;");
  write(root, "app/src/other.goo", "struct Point {}");
  package(root, "app", "", "fn f() -> i32 { model::Point::make() }");
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn block_imports_reject_escaping_names_and_invalid_aliases() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    "fn hidden() {} pub fn cost(s: str) -> i32 { s.len() }",
  );
  write(
    root,
    "app/src/util.goo",
    "fn helper(x: i32) -> i32 { x + 1 } struct Row {} const amount: i32 = 9;",
  );
  for (src, expected) in [
    ("fn f() { use lib::hidden; }", "`lib::hidden` is private"),
    ("fn f() { use lib::absent; }", "has no declaration `absent`"),
    (
      "fn f() { use missing::helper; }",
      "unknown dependency `missing`",
    ),
    ("fn f() { use util::{}; }", "at least one name"),
    ("fn f() { use util::helper }", "expected `;`"),
    (
      "fn f() { use util::helper as _; }",
      "an import needs a local name",
    ),
    (
      "fn f() { use util::helper as str; }",
      "shadows a built-in type",
    ),
    (
      "fn f() { use util::{helper, helper}; }",
      "duplicate block import `helper`",
    ),
    (
      "fn f() { use lib::cost as h; use util::helper as h; }",
      "duplicate block import `h`",
    ),
    (
      "fn f<T>(v: T) { use util::Row as T; }",
      "shadows a type parameter",
    ),
    (
      "fn f<T>(v: T, n: i32 = { use util::Row as T; 0 }) {}",
      "shadows a type parameter",
    ),
    (
      "struct X {} impl X { fn go(self) { use util::Row as X; } }",
      "shadows the implementation type",
    ),
    (
      "struct X {} impl X { fn go() { use util::Row as Self; } }",
      "shadows the implementation type",
    ),
    (
      "fn f() { { use util::helper; helper(1); } helper(2); }",
      "unknown function `helper`",
    ),
    (
      "fn f() { { use util::helper; } { 1.helper(); } }",
      "no field `helper`",
    ),
    (
      "fn f() { if true { use util::helper; } else { 1.helper(); } }",
      "no field `helper`",
    ),
    (
      "fn f() { if helper(1) > 0 { use util::helper; } }",
      "unknown function `helper`",
    ),
    (
      "fn f() { for x in [helper(1)] { use util::helper; } }",
      "unknown function `helper`",
    ),
    (
      "fn f() { let f = (x: i32) => { use util::helper; x.helper() }; helper(1); }",
      "unknown function `helper`",
    ),
    (
      "fn f() { use util::helper; } fn g() { 1.helper(); }",
      "no field `helper`",
    ),
    (
      "fn f(a: i32 = 1.helper()) { use util::helper; }",
      "no field `helper`",
    ),
    (
      "fn f(a: i32 = { use util::helper; 1.helper() }) { helper(a); }",
      "unknown function `helper`",
    ),
    ("fn f(a: Row) { use util::Row; }", "unknown type `Row`"),
    (
      "fn f() { { use util::Row; } let x: Row = 1; }",
      "unknown type `Row`",
    ),
    (
      "fn f() { { use util::amount; } println(amount); }",
      "unknown name `amount`",
    ),
    (
      "fn f() { use util::helper; let helper = 0; 1.helper(); }",
      "cannot call a value of type i32",
    ),
    (
      "fn f() { return; use lib::hidden; }",
      "`lib::hidden` is private",
    ),
    (
      "fn f() { use module::helper; } fn g() { use util::helper; }",
      "has no declaration `helper`",
    ),
    (
      "fn f() { use util::helper; { use lib::cost as helper; 1.helper(); } }",
      "expected str, found i32",
    ),
    (
      "fn f() { let x = { use util::helper; 1: helper(2) }; }",
      "expected `;` or the end of the block",
    ),
    (
      "fn f() { let x = { use util::helper; helper(2), }; }",
      "expected `;` or the end of the block",
    ),
  ] {
    package(root, "app", LIB, src);
    let diagnostic = error(root);
    assert!(diagnostic.contains(expected), "{src}\n{diagnostic}");
    assert!(diagnostic.contains("app/src/module.goo:1:"), "{diagnostic}");
    if expected == "no field `helper`" || expected == "unknown function `helper`" {
      assert!(
        diagnostic.contains("help: Add `use util::helper;`"),
        "{diagnostic}"
      );
    }
    if expected.starts_with("duplicate block") {
      assert!(diagnostic.contains("first declared at"), "{diagnostic}");
    }
  }
}

#[test]
fn block_import_hints_apply_to_calls_and_not_plain_field_reads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "app/src/util.goo",
    "fn scale(n: i32) -> i32 { n * 2 }",
  );
  package(root, "app", "", "fn f() { 3.scale(); }");
  let diagnostic = error(root);
  assert!(
    diagnostic.contains("no method or function in scope"),
    "{diagnostic}"
  );
  assert!(diagnostic.contains("use util::scale;"), "{diagnostic}");
  assert!(diagnostic.contains("enclosing block"), "{diagnostic}");
  for import in ["", "use util::scale;"] {
    package(
      root,
      "app",
      "",
      &format!("fn f() {{ {import} let x = 3.scale; }}"),
    );
    let diagnostic = error(root);
    assert!(
      diagnostic.contains("no field `scale` on i32"),
      "{diagnostic}"
    );
    assert!(!diagnostic.contains("help: Add"), "{diagnostic}");
  }
  package(root, "app", "", "fn f() { use util::scale; 3.scale(); }");
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn module_aliases_keep_dependencies_private_and_imports_local() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(
    root,
    "lib",
    "",
    r#"
    use local::wrapper;
    const FEE: i32 = 3;
    fn charge(n: i32) -> i32 { n + FEE }
    struct Hidden { n: i32 }
    enum Internal { Ready }
    pub struct Row { n: i32 }
    impl Row {
      fn create() -> Self { Self { n: FEE } }
      fn secret(self) -> i32 { charge(self.n) }
    }
    "#,
  );
  write(root, "lib/src/local.goo", "pub fn wrapper() {}");
  write(root, "lib/src/module/other.goo", "pub fn call() {}");
  for (source, expected) in [
    ("const X: i32 = m::FEE;", "`m::FEE` is private"),
    ("fn f() { m::charge(4); }", "`m::charge` is private"),
    ("fn f() { let g = m::charge; }", "`m::charge` is private"),
    ("fn f(x: m::Hidden) {}", "`m::Hidden` is private"),
    ("fn f() { m::Hidden { n: 1 }; }", "`m::Hidden` is private"),
    (
      "fn f(x: m::Row) { match x { m::Hidden { n } => n }; }",
      "`m::Hidden` is private",
    ),
    ("fn f() { m::Internal::Ready; }", "`m::Internal` is private"),
    (
      "fn f() { m::Row::create(); }",
      "function `create` is private",
    ),
    (
      "fn f(x: m::Row) { secret(x); }",
      "method `secret` is private",
    ),
    (
      "impl m::Row { fn change(self) {} }",
      "must be a struct or enum declared in this package",
    ),
    (
      "fn f() { m::wrapper(); }",
      "module `m` has no declaration `wrapper`",
    ),
    (
      "fn f() { m::other::call(); }",
      "module `m` has no declaration `other`",
    ),
    ("fn f() { let g = m; }", "Use `m::item`"),
    ("fn f(x: m) {}", "Use `m::item`"),
    ("fn f() { m(); }", "Use `m::item`"),
    ("use m::Row;", "unknown dependency `m`"),
  ] {
    package(
      root,
      "app",
      LIB,
      &format!("{source}\nuse mod lib::module as m;"),
    );
    let diagnostic = error(root);
    assert!(diagnostic.contains(expected), "{source}\n{diagnostic}");
    assert!(diagnostic.contains("app/src/module.goo:1:"), "{diagnostic}");
    if expected.starts_with("`m::") {
      assert!(diagnostic.contains("lib/src/module.goo:"), "{diagnostic}");
    }
  }
}

#[test]
fn importing_a_file_never_opens_its_namespace() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "lib", "", "pub struct Row {}");
  write(
    root,
    "app/src/math/squares.goo",
    "fn double(x: i32) -> i32 { 2 * x } struct Row {}",
  );
  write(root, "app/src/u/Row.goo", "fn new() {}");
  for (source, expected) in [
    (
      "use mod lib;",
      "expected a file path within dependency `lib`",
    ),
    ("use mod lib::secret;", "unknown module `lib::secret`"),
    ("use mod missing;", "unknown module `missing`"),
    ("use mod math::{squares};", "a module import names one file"),
    (
      "use mod math::squares as _;",
      "an import needs a local name",
    ),
    ("use mod math::squares as str;", "shadows a built-in type"),
    (
      "use mod math::squares as Self;",
      "reserved module alias `Self`",
    ),
    (
      "use mod math::squares as package;",
      "reserved module alias `package`",
    ),
    (
      "use mod math::squares; fn squares() {}",
      "duplicate package name `squares`",
    ),
    (
      "fn f() { use mod math::squares as x; use math::squares::Row as x; }",
      "duplicate block import `x`",
    ),
    (
      "fn f<T>(x: T) { use mod math::squares as T; }",
      "shadows a type parameter",
    ),
    (
      "use mod math::squares as m; impl m::Row { fn new() { use lib::Row as m; } }",
      "shadows the implementation type",
    ),
    (
      "impl math::squares::Row { fn new() { use mod lib::module as math; } }",
      "shadows the implementation type",
    ),
    (
      "use mod math::squares as u; fn f() { u::Row::new(); }",
      "package::u::Row::new",
    ),
    (
      "use mod math::squares; fn f() { double(4); }",
      "use math::squares::double;",
    ),
    (
      "fn f() { use mod math::squares as s; 4.double(); }",
      "use math::squares::double;",
    ),
    (
      "fn f() { { use mod math::squares as s; s::double(1); } s::double(2); }",
      "module alias `s` is out of scope",
    ),
  ] {
    package(root, "app", LIB, source);
    let diagnostic = error(root);
    assert!(diagnostic.contains(expected), "{source}\n{diagnostic}");
  }
}

#[test]
fn argument_context_never_imports_a_sibling_or_bypasses_method_visibility() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  package(
    root,
    "lib",
    "",
    r#"
    pub enum Slot<T> { Empty, Full(T) }
    impl<T> Slot<T> {
      pub fn pick(self, item: T) -> T { item }
      fn hidden(self, item: T) -> T { item }
    }
    "#,
  );
  write(
    root,
    "app/src/tools.goo",
    "fn merge<T>(left: [T], right: [T]) -> [T] { left + right }",
  );
  for (body, expected) in [
    ("merge([], [1]);", "unknown function `merge`"),
    (
      "use mod tools as t; t::merge([], [3]); [1].merge([2]);",
      "no method or function in scope",
    ),
    (
      "{ use tools::merge; [].merge([1]); } merge([], [2]);",
      "unknown function `merge`",
    ),
    ("Slot::Empty.hidden(4);", "method `hidden` is private"),
    ("hidden(Slot::Empty, 4);", "method `hidden` is private"),
    (
      "let pick = (s: Slot<i32>) => 2; pick(Slot::Empty);",
      "expected 1 argument, found 0",
    ),
    (
      "Slot::Empty.pick(other: 4);",
      "unknown argument `other` for `pick`",
    ),
  ] {
    package(
      root,
      "app",
      LIB,
      &format!(
        "use lib::Slot;
        fn hidden(s: Slot<i32>, n: i32) -> i32 {{ n }}
        fn run() {{ {body} }}"
      ),
    );
    let diagnostic = error(root);
    assert!(diagnostic.contains(expected), "{body}\n{diagnostic}");
  }
  package(
    root,
    "app",
    LIB,
    r#"
    use lib::Slot;
    use tools::merge as add;
    fn pick(n: i32) -> str { "unused" }
    fn run() {
      let a = [].add([1]);
      let b = Slot::Empty.pick(4);
      let c = pick(Slot::Empty, item: 7);
      assert(a == [1] && b + c == 11);
    }
    "#,
  );
  Package::load(root.join("app")).unwrap().check().unwrap();
}

#[test]
fn dependency_import_hints_repair_calls_constants_types_and_patterns() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "lib", "", "");
  write(
    root,
    "lib/src/office/cards.goo",
    r#"
    pub struct Pass { level: i32 }
    impl Pass {
      pub fn new(level: i32) -> Self { Self { level } }
      fn private() -> Self { Self { level: 0 } }
    }
    pub enum Kind { Regular, Other }
    pub type Ticket<T> = (T, Pass);
    pub type Mask = int;
    pub type Flags<T> = dict<str, T>;
    pub struct Batch<T> { item: T }
    pub const FEE: i32 = 5;
    pub fn rate<T>(x: T) -> T { x }
    "#,
  );
  // A type and a nested file can both declare a matching member.
  write(
    root,
    "lib/src/office/cards/Pass.goo",
    "pub fn new(n: i32) -> i32 { n }",
  );
  // Either key names the same declaration. The hint uses the first.
  let deps = format!("{LIB}\nshop = {{ path = '../lib' }}");
  package(root, "app", &deps, "");
  write(
    root,
    "app/src/extra.goo",
    "use mod lib::office::cards as hidden;",
  );
  let mut pkg = Package::load(root.join("app")).unwrap();
  for (member, code) in [
    ("rate", "fn f() { rate(4); }"),
    ("rate", "fn f() { 4.rate::<i32>(); }"),
    ("rate", "fn f() { let g = rate::<i32>; g(4); }"),
    ("FEE", "const C: i32 = FEE + 2;"),
    ("FEE", "fn f() { println(FEE); }"),
    ("Pass", "fn f() { Pass::new(2); }"),
    ("Pass", "fn f() { let p = Pass { level: 1 }; }"),
    ("Pass", "fn f(p: Pass) { println(p.level); }"),
    ("Kind", "fn f() { let k = Kind::Regular; }"),
    ("Ticket", "type A = Ticket<i32>;"),
    ("Mask", r#"const M: int = Mask::from_bytes(b"A");"#),
    ("Mask", r#"fn f() { Mask::from_bytes(b"B"); }"#),
    (
      "Kind",
      "use lib::Kind as K; fn f(k: K) { match k { Kind::Regular => (), _ => (), } }",
    ),
    (
      "Pass",
      "use lib::Pass as P; fn f(p: P) { let Pass { level } = p; }",
    ),
  ] {
    for _ in 0..2 {
      pkg.sources.reverse();
      let main = pkg
        .sources
        .iter()
        .position(|s| s.path.ends_with("module.goo"))
        .unwrap();
      pkg.sources[main].text = code.into();
      let err = pkg.check().unwrap_err();
      let import = format!("use lib::office::cards::{member};");
      let help = err.help.as_deref().unwrap_or("");
      assert!(help.contains(&import), "{code}\n{}", pkg.render(&err));
      pkg.sources[main].text.push_str(&format!("\n{import}"));
      pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    }
  }
  for (member, code) in [
    ("rate", "fn f() { $path::<i32>(4); }"),
    ("rate", "fn f() { let g = $path::<i32>; g(3); }"),
    ("FEE", "const C: i32 = $path;"),
    ("FEE", "fn f() { println($path); }"),
    ("Pass", "fn f() { $path::new(2); }"),
    ("Pass", "fn f(p: $path) { println(p.level); }"),
    ("Pass", "fn f() { let p = $path { level: 1 }; }"),
    ("Kind", "fn f() { let k = $path::Regular; }"),
    ("Ticket", "type A = $path<i32>;"),
    ("Mask", r#"const M: int = $path::from_bytes(b"A");"#),
    ("Mask", r#"fn f() { $path::from_bytes(b"B"); }"#),
    (
      "Flags",
      r#"fn f() { $path::<[i32]>::fromkeys("ab", [1]); }"#,
    ),
    (
      "Batch",
      "fn f() { let b = $path::<Option<i32>> { item: Option::None }; }",
    ),
    (
      "Kind",
      "use lib::Kind as K; fn f(k: K) { match k { $path::Regular => (), _ => (), } }",
    ),
    (
      "Pass",
      "use lib::Pass as P; fn f(p: P) { let $path { level } = p; }",
    ),
  ] {
    for prefix in ["shop", "shop::office::cards"] {
      let name = format!("{prefix}::{member}");
      let main = pkg
        .sources
        .iter()
        .position(|s| s.path.ends_with("module.goo"))
        .unwrap();
      pkg.sources[main].text = code.replace("$path", &name);
      let err = pkg.check().unwrap_err();
      let import = "use mod shop::office::cards;";
      let replacement = format!("cards::{member}");
      assert_eq!(
        err.help,
        Some(format!("Add `{import}` and use `{replacement}` here.")),
        "{}",
        pkg.render(&err)
      );
      pkg.sources[main].text = format!("{import} {}", code.replace("$path", &replacement));
      pkg.sources.reverse();
      pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    }
  }
}

#[test]
fn import_advice_keeps_private_transitive_and_ambiguous_names_hidden() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "base", "", "pub fn indirect() {}");
  package(
    root,
    "lib",
    "base = { path = '../base' }",
    r#"
    use base::indirect;
    fn secret() {}
    pub fn duplicate() {}
    pub fn shared() {}
    pub struct Pass {}
    impl Pass { fn private() {} }
  "#,
  );
  write(root, "lib/src/other.goo", "pub fn duplicate() {}");
  write(root, "app/src/local.goo", "fn shared() {}");
  for code in [
    "fn f() { secret(); }",
    "fn f() { indirect(); }",
    "fn f() { base::indirect(); }",
    "fn f() { lib::module::indirect(); }",
    "fn f() { lib::duplicate(); }",
    "fn f() { duplicate(); }",
    "fn f() { shared(); }",
    "fn f() { Pass::private(); }",
    "fn f() { Pass::missing(); }",
    "fn f() { lib::module::missing(); }",
    "fn f() { let a = 4.duplicate; }",
  ] {
    package(root, "app", LIB, code);
    let diagnostic = error(root);
    assert!(!diagnostic.contains("help:"), "{code}\n{diagnostic}");
  }
  package(root, "app", LIB, "fn f() { lib::module::secret(); }");
  let private = error(root);
  assert!(
    private.contains("`lib::module::secret` is private"),
    "{private}"
  );
  assert!(private.contains("lib/src/module.goo"), "{private}");
  package(root, "app", LIB, "fn f() { lib::other::duplicate(); }");
  assert!(error(root).contains("use mod lib::other;"));
}

#[test]
fn import_hints_follow_the_nearest_alias_and_keep_import_paths_rooted() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  package(root, "lib", "", "pub fn rate(n: i32) -> i32 { n * 2 }");
  write(
    root,
    "app/src/other.goo",
    "fn rate(n: i32) -> i32 { n + 2 }",
  );
  for (code, hint) in [
    (
      "use desk::rate as price; use mod lib::module as desk;",
      "use lib::module::rate as price;",
    ),
    (
      "use mod other as desk; fn f() { { use desk::rate; } use mod lib::module as desk; }",
      "use lib::module::rate;",
    ),
    (
      "use mod lib::module as desk; fn f() { use mod other as desk; use desk::rate; }",
      "use other::rate;",
    ),
    (
      "use mod lib::module as desk; fn f() { lib::module::rate(3); }",
      "Use `desk::rate` here.",
    ),
    (
      "fn f() { lib::module::rate(3); use mod lib::module as counter; }",
      "Use `counter::rate` here.",
    ),
    (
      "use mod lib::module as desk; fn f() { use mod other as desk; lib::module::rate(3); }",
      "Add `use mod lib::module as lib_module;`",
    ),
    (
      "fn f() { { use lib::rate as price; } 4.price(); }",
      "The import of `price` is out of scope",
    ),
  ] {
    package(root, "app", LIB, code);
    let diagnostic = error(root);
    assert!(diagnostic.contains(hint), "{code}\n{diagnostic}");
  }
}

#[path = "packages/standard.rs"]
mod standard;
