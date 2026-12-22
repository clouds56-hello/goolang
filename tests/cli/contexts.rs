use super::*;

fn hosted(root: &Path, file: &str, expected: &str) {
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, file]),
      expected,
      "{target} {file}"
    );
  }
}

#[test]
fn goo_hooks_are_resolved_at_the_header_in_file_and_block_scope() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='stages'");
  write(
    root,
    "src/tasks.goo",
    r#"
    struct Job { id: i32 }
    fn enter(j: Job) -> i32 { j.id }
    fn exit(j: Job) { println("end", j.id); }
    fn label(j: Job) -> str { f"job-{j.id}" }
    fn finish(j: Job) { println("finish", j.id); }
    "#,
  );
  write(
    root,
    "src/other.goo",
    "fn enter(s: str) {} fn exit(j: tasks::Job) -> bool { true }",
  );
  let source = r#"
    use tasks::Job;
    use mod tasks as t;
    fn main() {
      let j = Job { id: 8 };
      with id = j, next = (Job { id: id + 1 }) {
        println(next);
        use tasks::finish as exit;
      }
      {
        with name = j { println(name.upper()); }
        use tasks::{label as enter, finish as exit};
      }
      with j {}
    }
    "#;
  write(root, "src/main.goo", source);
  fails(root, &["check", "."], "Add `use tasks::enter;`");
  write(root, "src/main.goo", &format!("{source}use tasks::enter;"));
  fails(root, &["check", "."], "Add `use tasks::exit;`");
  write(
    root,
    "src/main.goo",
    &format!("{source}use tasks::{{enter, exit}};"),
  );
  both(root, ".", "9\nend 9\nend 8\nJOB-8\nfinish 8\nend 8\n");
}

#[test]
fn a_dependency_controls_the_visibility_of_each_hook() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let api = r#"
    pub struct Step { id: i32 }
    impl Step {
      pub fn enter(self) -> i32 { self.id }
      pub fn exit(self) { print("done"); }
    }
    "#;
  write(root, "model/src/stages.goo", api);
  write(
    root,
    "src/main.goo",
    r#"
    use model::stages::Step as Job;
    fn enter(j: Job) -> i32 { -1 }
    fn exit(j: Job) { print("wrong"); }
    fn main() {
      let j = Job { id: 7 };
      with value = j { print(value); }
    }
    "#,
  );
  both(root, ".", "7done");
  for name in ["enter", "exit"] {
    let hidden = api.replace(&format!("pub fn {name}"), &format!("fn {name}"));
    write(root, "model/src/stages.goo", &hidden);
    fails(
      root,
      &["check", "."],
      &format!("method `{name}` is private"),
    );
  }
}

#[test]
fn reject_invalid_goo_manager_signatures_and_bindings() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = r#"
    struct Token { n: i32 }
    impl Token {
      fn enter(self) -> i32 { self.n }
      fn exit(self) {}
    }
    fn run(t: Token) { with x = t { print(x); } }
    "#;
  for (before, after, message) in [
    (
      "fn enter",
      "fn start",
      "no `enter` for context manager of type Token",
    ),
    (
      "fn exit",
      "fn stop",
      "no `exit` for context manager of type Token",
    ),
    (
      "enter(self)",
      "enter(self, n: i32)",
      "context manager `enter`",
    ),
    ("exit(self)", "exit(self, n: i32)", "context manager `exit`"),
    (
      "exit(self) {}",
      "exit(self) -> bool { true }",
      "`exit` must return None, found bool",
    ),
    ("print(x);", "x = 3;", "cannot assign to immutable `x`"),
    ("print(x);", "x", "expected None, found i32"),
    ("print(x); }", "} print(x);", "unknown name `x`"),
    (
      "print(x); }",
      "return; } print(1);",
      "unreachable statement",
    ),
  ] {
    write(root, "bad.goo", &source.replace(before, after));
    fails(root, &["check", "bad.goo"], message);
  }
  write(
    root,
    "bad.goo",
    r#"
    #[kernel] pub fn enter(x: float) -> float { x }
    fn exit(x: float) {}
    #[kernel] pub fn invalid(x: float) -> float { with v = x { return v; } }
  "#,
  );
  fails(root, &["check", "bad.goo"], "context managers");
}

#[test]
fn generic_managers_keep_python_inference_and_goo_receiver_types() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "mixed.goo",
    r#"
    use python::contextlib::{nullcontext, suppress};
    use python::builtins as py;
    fn first<T>(items: [T]) -> T { items[0] }
    fn enter(n: i32) -> i32 { n + 1 }
    fn exit(n: i32) { println("end", n); }
    fn main() {
      with suppress(py::Exception) {
        let values = loop {
          if false { break []; }
          with value = first([]) { break [value]; }
        };
        println(len(values));
      }
      with n = first([nullcontext(17)]) { println(i32(n)); }
      with n = first([5]) { println(n * 2); }
      let enter = py::str;
      with text = first([6]) { println(str(text) + "!"); }
    }
    "#,
  );
  hosted(root, "mixed.goo", "17\n12\nend 5\n6!\nend 6\n");
}

#[test]
fn narrowing_through_nested_contexts_depends_on_exception_suppression() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "guards.goo",
    r#"
    use python::contextlib::suppress;
    use python::builtins as py;
    fn enter(n: i32) -> i32 { n + 1 }
    fn exit(n: i32) { println("end", n); }
    fn narrow(value: str | i32) {
      let words = loop {
        if false { break []; }
        if value is i32 {
          let manager = value;
          with next = manager { with next { return; } }
        }
        break [value];
      };
      println(words[0].upper());
    }
    fn resume(value: str | i32) {
      let items = loop {
        if false { break []; }
        if value is i32 {
          with value {
            let manager = suppress(py::Exception);
            with manager { assert(false); return; }
          }
        }
        break [value];
      };
      println(items);
    }
    fn main() {
      narrow(2);
      narrow("typed");
      resume(5);
      resume("ok");
    }
    "#,
  );
  hosted(
    root,
    "guards.goo",
    "end 3\nend 2\nTYPED\nend 5\n[5]\n[\"ok\"]\n",
  );
}

#[test]
fn contexts_guide_and_lexical_errors() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0148-python-contexts.md");
  for (index, file) in [(1, "stream.goo"), (2, "lines.goo")] {
    let section = |fence: &str| {
      guide
        .split(fence)
        .nth(index)
        .unwrap()
        .split_once("```")
        .unwrap()
        .0
    };
    write(root, file, section("```rust\n"));
    hosted(root, file, section("```text\n"));
    fails(root, &["check", "-t", "wasm", file], "Python import");
  }
  for (body, expected) in [
    (
      r#"let path = "abc"; with path {}"#,
      "no `enter` for context manager of type str",
    ),
    ("with v = ctx {} println(v);", "unknown name `v`"),
    (
      "with v = ctx { v = ctx; }",
      "cannot assign to immutable `v`",
    ),
    ("with ctx { 1 }", "expected None, found i32"),
    ("with v = {}", "expected a context manager after `=`"),
    ("with v = , ctx {}", "expected a context manager after `=`"),
    ("with ctx, v = {}", "expected a context manager after `=`"),
    ("with StringIO() as stream {}", "expected `{`"),
    ("with v = ctx as other {}", "expected `{`"),
    ("with ctx, {}", "expected a context manager after `,`"),
    ("with ctx,, ctx {}", "expected a context manager after `,`"),
    ("with ctx, ctx as v {}", "expected `{`"),
    ("with ctx, later = later {}", "unknown name `later`"),
    ("with x = ctx, y = x {} println(x);", "unknown name `x`"),
    ("with x = ctx, y = x {} println(y);", "unknown name `y`"),
    (
      "with ctx, y = ctx { y = ctx; }",
      "cannot assign to immutable `y`",
    ),
    (
      "with ctx, (42) {}",
      "no `enter` for context manager of type i32",
    ),
  ] {
    let source = format!("use python::PyObject; fn bad(ctx: PyObject) {{ {body} }}");
    write(root, "bad.goo", &source);
    fails(root, &["check", "bad.goo"], expected);
  }
  write(
    root,
    "plain.goo",
    r#"
    fn with<T>(x: T) -> T { x }
    struct Scope {}
    impl Scope {
      fn enter(self) {}
      fn exit(self) { println("done"); }
    }
    fn open() -> Scope { Scope {} }
    fn main() {
      with(2);
      with::<int>(2);
      with ::open() {}
      {
        use mod std::stats as with;
        with::mean([1.0]);
      }
      let values = {with(4), with(5)};
      assert(values.len() == 2);
      let mut with = 2;
      with = 3;
      println(with);
    }
    "#,
  );
  both(root, "plain.goo", "done\n3\n");
}

#[test]
fn contexts_share_the_same_python_protocol() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "contexts.goo",
    include_str!("../fixtures/contexts.goo"),
  );
  let mut run = Command::new(goolang::python::interpreter());
  run.args(["-I", "-S", "-X", "dev", "tests/contexts.py"]);
  for (target, output) in [("python", "contexts.pyc"), ("extension", "contexts.so")] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    success(root, &["build", "contexts.goo", "-t", target, "-o", output]);
    run.arg(root.join(output));
  }
  assert!(run.status().unwrap().success());
}

#[test]
fn contexts_preserve_outer_bindings_across_large_exception_ranges() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let statements = (0..310)
    .map(|i| format!("total += {i};\n"))
    .collect::<String>();
  let src = format!(
    r#"
    use python::contextlib::{{nullcontext, suppress}};
    use python::builtins as py;
    fn bad() {{ py::int("broken"); }}
    fn main() {{
      let value = 7;
      let mut total = 0;
      with value = nullcontext(3) {{
        with suppress(py::ValueError) {{
          {statements}
          bad();
          total = -1;
        }}
        total += i32(value);
      }}
      println(total + value);
    }}
  "#
  );
  write(root, "large.goo", &src);
  hosted(root, "large.goo", "47905\n");
}

#[test]
fn contexts_unwind_through_many_nested_managers() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let mut src = String::from(
    r#"
    use python::contextlib::{nullcontext, suppress};
    use python::builtins as py;
    fn main() {
      with suppress(py::KeyError) {
    "#,
  );
  src.push_str(&"with nullcontext() {\n".repeat(36));
  src.push_str("py::dict()[123];\n");
  src.push_str(&"}\n".repeat(36));
  src.push_str("} println(7); }");
  write(root, "deep.goo", &src);
  hosted(root, "deep.goo", "7\n");
}

#[test]
fn context_lists_consume_the_nesting_budget() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let header = "use python::contextlib::nullcontext; fn main() { with ";
  let grouped = |n| {
    format!(
      "{header}{} {{ println(7); }} }}",
      vec!["nullcontext()"; n].join(", ")
    )
  };
  write(root, "group.goo", &grouped(36));
  hosted(root, "group.goo", "7\n");
  write(root, "many.goo", &grouped(1024));
  fails(root, &["check", "many.goo"], "nesting limit exceeded");
}
