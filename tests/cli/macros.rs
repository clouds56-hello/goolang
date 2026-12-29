use super::*;

fn package() -> tempfile::TempDir {
  let dir = tempdir().unwrap();
  write(dir.path(), "Goo.toml", "[package]\nname='app'");
  dir
}

#[test]
fn templates_keep_definition_imports_and_arguments_keep_caller_bindings() {
  let dir = package();
  let root = dir.path();
  write(root, "src/math.goo", "fn add(x: i32) -> i32 { x + 10 }");
  write(
    root,
    "src/tools.goo",
    r#"
    macro combine($arg) {
      let value = #inner(1);
      helper(value) + $arg
    }
    macro inner($x) { $x * 2 }
    use math::add as helper;
    macro trace($item: FunctionDecl) {
      println("call", $item.name);
      $item.body
    }
  "#,
  );
  write(root, "src/other.goo", "macro combine($n) { $n * 5 }");
  let main = r#"
    #[t::trace]
    fn run(value: i32, println: i32) -> i32 {
      let helper = (x: i32) => x + 100;
      #combine(helper(value)) + println
    }
    fn main() {
      println(run(3, 1));
      println(#t::combine(7));
      {
        println(#combine(3));
        use other::combine;
      }
    }
    use mod tools as t;
  "#;
  write(root, "src/main.goo", main);
  fails(root, &["check", "."], "unknown macro `combine`");
  write(root, "src/main.goo", &format!("{main}use tools::combine;"));
  both(root, ".", "call run\n116\n19\n15\n");
}

#[test]
fn dependencies_can_publish_macros_whose_helpers_are_private() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  write(
    root,
    "model/src/impls.goo",
    r#"
    fn helper(n: i32) -> i32 { n + 3 }
    macro hidden($e) { helper($e) }
    pub macro offset($e) { #hidden($e) }
    pub macro name($f: FunctionDecl) {
      println($f.name);
      $f.body
    }
  "#,
  );
  write(
    root,
    "model/src/api.goo",
    "pub use impls::{offset as add, name};",
  );
  let main = r#"
    use model::api::{name as trace, add as offset};
    #[trace]
    fn main() { println(#offset(helper(5))); }
    fn helper(n: i32) -> i32 { n * 10 }
  "#;
  write(root, "src/main.goo", main);
  both(root, ".", "main\n53\n");
  write(
    root,
    "src/main.goo",
    &main.replace("#offset", "#model::impls::hidden"),
  );
  fails(root, &["check", "."], "is private");
  write(
    root,
    "src/main.goo",
    "use model::impls::hidden; fn main() { #hidden(0); }",
  );
  fails(root, &["check", "."], "is private");
}

#[test]
fn macro_scope_is_lexical_and_import_errors_suggest_the_exact_kind() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "src/logging.goo",
    "macro trace($f: FunctionDecl) { $f.body } macro show($x) { $x }",
  );
  write(root, "src/main.goo", "#[trace] fn main() {}");
  fails(root, &["check", "."], "Add `use logging::trace;`");
  write(
    root,
    "src/main.goo",
    "fn main() { { use logging::show; #show(1); } #show(2); }",
  );
  fails(root, &["check", "."], "Add `use logging::show;`");
  write(
    root,
    "src/main.goo",
    "fn main() { println(#logging::show(2)); }",
  );
  both(root, ".", "2\n");
}

#[test]
fn stacked_test_attribute_keeps_the_test_entry() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "src/checks.goo",
    r#"
    macro run($f: FunctionDecl, $expected) {
      assert($f.name == $expected);
      $f.body
    }
    #[test]
    #[run(expected: "before")]
    fn before() { assert(true); }
    #[run("after")]
    #[test]
    fn after() { assert(true); }
  "#,
  );
  assert_eq!(
    success(root, &["test", ".", "-t", "both"]),
    "test after ... ok\ntest before ... ok\n2 passed, 0 failed\n"
  );
}

#[test]
fn diagnostics_keep_the_original_file_and_location() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "src/macros.goo",
    "macro id($e) { $e }\nmacro bad() { unavailable }",
  );
  write(root, "src/main.goo", "fn main() { #macros::id(missing); }");
  fails(root, &["check", "."], "main.goo:1:25");
  write(
    root,
    "src/main.goo",
    "fn main() { let unavailable = 10; #macros::bad(); }",
  );
  fails(root, &["check", "."], "macros.goo:2:15");
  fails(root, &["check", "."], "in expansion of `macros::bad`");
}

#[test]
fn diagnostics_trace_nested_templates_back_to_the_written_attribute() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "src/main.goo",
    "use tools::wrap as log;\n#[log]\nfn main() {}",
  );
  for (body, message) in [
    ("#missing()", "unknown macro `missing`"),
    ("missing", "unknown name `missing`"),
  ] {
    write(
      root,
      "src/tools.goo",
      &format!(
        "macro read() {{ {body} }}\nmacro wrap($f: FunctionDecl) {{\n  #read();\n  $f.body\n}}"
      ),
    );
    for action in ["check", "test"] {
      let output = command(root, &[action, "."]);
      let error = String::from_utf8_lossy(&output.stderr);
      assert!(
        !output.status.success() && error.contains(message),
        "{error}"
      );
      let notes = error
        .lines()
        .filter(|line| line.contains("= note:"))
        .collect::<Vec<_>>();
      assert_eq!(notes.len(), 2, "{error}");
      assert!(
        notes[0].contains("in expansion of `read`") && notes[0].ends_with("tools.goo:3:4"),
        "{error}"
      );
      assert!(
        notes[1].contains("in expansion of `log`") && notes[1].ends_with("main.goo:2:3"),
        "{error}"
      );
    }
  }
}

#[test]
fn implicit_lookups_follow_the_header_when_the_operand_is_spliced() {
  let dir = package();
  let root = dir.path();
  write(
    root,
    "src/tasks.goo",
    r#"
    struct Batch { id: i32 }
    fn enter(b: Batch) -> i32 { b.id + 10 }
    fn exit(b: Batch) { println("template"); }
    fn iter(b: Batch) -> [i32] { [b.id, 2] }
    macro explain($e) {
      with n = $e { println(n); }
      println([x for x in $e]);
    }
    macro create() { Batch { id: 4 } }
  "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tasks::Batch;
    fn enter(b: Batch) -> i32 { b.id + 20 }
    fn exit(b: Batch) { println("caller"); }
    fn iter(b: Batch) -> [i32] { [b.id, 8] }
    fn main() {
      let batch = Batch { id: 3 };
      #tasks::explain(batch);
      with n = #tasks::create() { println(n); }
      println([x for x in #tasks::create()]);
    }
  "#,
  );
  both(root, ".", "13\ntemplate\n[3, 2]\n24\ncaller\n[4, 8]\n");
}
