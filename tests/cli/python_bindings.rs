use super::*;

fn run_hosts(root: &Path, file: &str, expected: &str) {
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, file]), expected);
  }
}

#[test]
fn typed_python_guide_and_target_selection() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0165-typed-python-bindings.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  let program = section("```rust\n");
  goolang::parse(program).unwrap();
  write(root, "guide.goo", program);
  run_hosts(root, "guide.goo", section("```text\n"));
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");

  write(
    root,
    "late.goo",
    "fn load() -> int = lib::missing; use python::goo_unavailable_165 as lib; fn main() {}",
  );
  success(root, &["check", "late.goo"]);
  success(root, &["build", "late.goo", "-t", "python"]);
  fails(
    root,
    &["run", "late.goo", "-t", "python"],
    "ModuleNotFoundError",
  );
}

#[test]
fn lexical_bindings_support_overloads_defaults_and_receiver_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nutils = {path = 'utils'}",
  );
  write(root, "utils/Goo.toml", "[package]\nname = 'utils'");
  let declarations = [
    "pub multi fn count(x: str) -> i32 = measure;",
    "pub multi fn count(x: [float]) -> i32 = measure;",
    "pub fn root(x: float) -> Real = m::sqrt;",
    "pub fn power(x: Real, exponent: Real = 2.0) -> Real = m::pow;",
    "type Real = float;",
    "use python::builtins::len as measure;",
    "use python::math as m;",
  ];
  write(
    root,
    "src/main.goo",
    r#"
    use utils::api::{count, root, power};
    struct Score { n: i32 }
    impl Score { fn count(self) -> i32 { self.n } }
    fn main() {
      let values = [1.0, 9.0].map(root);
      let s = Score { n: 7 };
      println(values, count(values), "水🌊".count(), count(s), s.count());
      println(power(5.0), power(exponent: 3.0, x: 2.0));
    }
    "#,
  );
  for lines in [
    declarations.join("\n"),
    declarations
      .into_iter()
      .rev()
      .collect::<Vec<_>>()
      .join("\n"),
  ] {
    write(root, "utils/src/api.goo", &lines);
    run_hosts(root, ".", "[1.0, 3.0] 2 2 7 7\n25.0 8.0\n");
  }
  write(
    root,
    "utils/src/api.goo",
    "pub fn n() -> float = alias::pi;",
  );
  write(root, "utils/src/other.goo", "use python::math as alias;");
  write(root, "src/main.goo", "fn main() {}");
  fails(root, &["check"], "requires an imported Python name");

  // A local module named python retains priority over the special namespace.
  write(root, "utils/src/other.goo", "");
  write(
    root,
    "utils/src/python.goo",
    "fn inc(x: int) -> int { x + 1 }",
  );
  write(
    root,
    "utils/src/api.goo",
    "use python::inc; pub fn f(x: int) -> int = inc;",
  );
  fails(root, &["check"], "requires an imported Python name");
}

#[test]
fn invalid_signatures_are_checked_before_python_loads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (program, message) in [
    (
      "fn f() -> int = bad::member;",
      "requires an imported Python name",
    ),
    (
      "fn f() -> int = PyObject;",
      "requires an imported Python name",
    ),
    ("fn f<T>(x: T) -> int = m::sqrt;", "non-generic function"),
    ("#[test] fn f() = m::sqrt;", "without attributes"),
    (
      "#[kernel] pub fn f(x: float) -> float = m::sqrt;",
      "without attributes",
    ),
    (
      "fn f() -> [Result<float, int>] = m::sqrt;",
      "unsupported Python binding result",
    ),
    (
      "fn f() -> range? = m::sqrt;",
      "unsupported Python binding result",
    ),
    (
      "fn f() -> memoryview = m::sqrt;",
      "unsupported Python binding result",
    ),
    ("fn f(cb: (int) => int) = m::sqrt;", "cannot pass"),
    ("struct S {} fn f(items: [S]) = m::sqrt;", "cannot pass"),
    (
      "fn f(x: float) -> float = m::sqrt; fn main() { f(\"4\"); }",
      "expected float",
    ),
    (
      "fn f(x: float) -> float = m::sqrt; fn main() { f(); }",
      "expected 1 argument",
    ),
    (
      "fn local() { use python::math::sqrt; } fn f(x: float) = sqrt;",
      "requires an imported Python name",
    ),
    ("fn f(x: int) = m::sqrt(x);", "expected `;`"),
  ] {
    write(
      root,
      "bad.goo",
      &format!("use python::math as m; use python::PyObject; {program}"),
    );
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn result_checks_participate_in_python_context_unwinding() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "caught.goo",
    r#"
    use python::builtins::{TypeError, ValueError};
    use python::contextlib::suppress;
    use python::math;
    fn mismatch(x: float) -> i32 = math::sqrt;
    fn correct(x: float) -> float = math::sqrt;
    fn main() {
      with suppress(TypeError) { println(mismatch(4.0)); }
      with suppress(ValueError) { println(correct(-1.0)); }
      println(correct(25.0));
    }
    "#,
  );
  run_hosts(root, "caught.goo", "5.0\n");
}

#[test]
fn sequence_result_guide_and_rejections() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let rfc = include_str!("../../rfcs/0194-python-sequence-results.md");
  write(root, "rows.goo", rfc_sample(rfc, "rust"));
  run_hosts(root, "rows.goo", rfc_sample(rfc, "text"));
  fails(root, &["check", "rows.goo", "-t", "wasm"], "Python import");
  for ty in [
    "[range]",
    "[(int, Result<str, bool>)]",
    "[(bool, [memoryview])]",
    "[Result<i32, PyObject>]",
  ] {
    write(
      root,
      "bad.goo",
      &format!("use python::{{json, PyObject}}; fn rows(x: str) -> {ty} = json::loads;"),
    );
    fails(
      root,
      &["check", "bad.goo"],
      "unsupported Python binding result",
    );
  }
}

#[test]
fn sequence_results_are_checked_and_snapshotted() {
  let fields = vec!["i32"; 300].join(", ");
  let source = include_str!("../fixtures/python_sequence_results.goo");
  let wide = format!("pub fn wide(value: PyObject) -> ({fields}) = lib::read;");
  check_library(
    "row_values",
    &format!("{source}\n{wide}"),
    include_str!("../fixtures/python_sequence_results.py"),
  );
}

#[test]
fn dictionary_guide_and_key_restrictions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let rfc = include_str!("../../rfcs/0199-python-dictionaries.md");
  write(root, "records.goo", rfc_sample(rfc, "rust"));
  run_hosts(root, "records.goo", rfc_sample(rfc, "text"));
  fails(
    root,
    &["check", "records.goo", "-t", "wasm"],
    "Python import",
  );
  for ty in [
    "dict<i32, str>",
    "dict<str, Result<int, int>>",
    "[dict<str, dict<bool, str>>]",
  ] {
    write(
      root,
      "bad.goo",
      &format!("use python::json; fn read(x: str) -> {ty} = json::loads;"),
    );
    fails(
      root,
      &["check", "bad.goo"],
      "unsupported Python binding result",
    );
    fails(root, &["check", "bad.goo"], "dictionaries with str keys");
  }
  if goolang::native::check_host().is_ok() {
    write(
      root,
      "bad.goo",
      "pub fn f(x: dict<int, str>) -> i32 { x.len() }",
    );
    fails(
      root,
      &["check", "bad.goo", "-t", "extension"],
      "cannot expose parameter",
    );
  }
}

#[test]
fn string_dictionaries_check_nested_entries_on_both_hosts() {
  check_library(
    "records_api",
    include_str!("../fixtures/python_dictionaries.goo"),
    include_str!("../fixtures/python_dictionaries.py"),
  );
}

#[test]
fn checked_returns_on_bytecode_and_native_extensions() {
  check_library(
    "bindings",
    include_str!("../fixtures/python_bindings.goo"),
    include_str!("../fixtures/python_bindings.py"),
  );
}

#[test]
fn recoverable_calls_preserve_exception_identity_and_cleanup() {
  check_library(
    "recovery",
    include_str!("../fixtures/python_results.goo"),
    include_str!("../fixtures/python_results.py"),
  );
}

fn check_library(module: &str, source: &str, script: &str) {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "lib.goo", source);
  write(root, "verify.py", script);
  for (target, suffix) in [("python", "pyc"), ("extension", "so")] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    let name = format!("{module}.{suffix}");
    success(root, &["build", "lib.goo", "-t", target, "-o", &name]);
    assert!(
      Command::new(goolang::python::interpreter())
        .current_dir(root)
        .args(["-X", "dev", "-I", "-S", "verify.py", &name])
        .status()
        .unwrap()
        .success()
    );
  }
}

#[test]
fn recoverable_binding_guide_and_unsupported_results() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0166-python-results.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  write(root, "recover.goo", section("```rust\n"));
  run_hosts(root, "recover.goo", section("```text\n"));
  fails(
    root,
    &["check", "recover.goo", "-t", "wasm"],
    "Python import",
  );
  for (ty, error) in [
    ("Result<int, str>", "requires PyObject as the Result error"),
    (
      "Result<int, Option<PyObject>>",
      "requires PyObject as the Result error",
    ),
    (
      "Result<Result<int, PyObject>, PyObject>",
      "unsupported Python binding result",
    ),
    (
      "Result<[(str, memoryview)], PyObject>",
      "unsupported Python binding result",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::PyObject; use python::builtins as py; fn parse(x: str) -> {ty} = py::int;"
      ),
    );
    fails(root, &["check", "bad.goo"], error);
  }
  // Import errors precede every call and cannot become an Err.
  write(
    root,
    "late.goo",
    "use python::PyObject; use python::unavailable_166 as u; fn f() -> Result<int, PyObject> = u::num; fn main() { println(f().is_err()); }",
  );
  success(root, &["check", "late.goo"]);
  fails(
    root,
    &["run", "late.goo", "-t", "python"],
    "ModuleNotFoundError",
  );
}

#[test]
fn inspect_json_lines_continues_after_bad_records() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "inspect.goo",
    include_str!("../../workloads/inspect_records.goo"),
  );
  write(
    root,
    "workloads/byte_lm/train.jsonl",
    include_str!("../../workloads/byte_lm/train.jsonl"),
  );
  run_hosts(
    root,
    "inspect.goo",
    "3 accepted, 0 rejected, 41 training bytes\n",
  );
  write(
    root,
    "rows.jsonl",
    r#"{"body":"a\r\nb"}
{
{"text":"missing"}
{"body":false}
{"body":"\ud800"}
{"body":"海"}
"#,
  );
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(
        root,
        &[
          "run",
          "-t",
          target,
          "inspect.goo",
          "--",
          "rows.jsonl",
          "body"
        ]
      ),
      "line 2 JSONDecodeError\nline 3 KeyError\nline 4 TypeError\nline 5 UnicodeEncodeError\n2 accepted, 4 rejected, 8 training bytes\n"
    );
  }
}

#[test]
fn callbacks_outlive_the_creating_call_and_are_collected() {
  check_library(
    "callbacks",
    include_str!("../fixtures/python_callbacks.goo"),
    include_str!("../fixtures/python_callbacks.py"),
  );
}

#[test]
fn retained_batch_callback_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let rfc = include_str!("../../rfcs/0196-python-batch-callbacks.md");
  write(root, "batch.goo", rfc_sample(rfc, "rust"));
  run_hosts(root, "batch.goo", rfc_sample(rfc, "text"));
  fails(root, &["check", "batch.goo", "-t", "wasm"], "Python import");
}

#[test]
fn checked_batch_callbacks_and_exceptions() {
  let fields = vec!["i32"; 300].join(", ");
  let source = include_str!("../fixtures/python_batch_callbacks.goo");
  let wide = format!("pub fn wide() -> PyObject {{ PyObject::callback((x: ({fields})) => x) }}");
  check_library(
    "batch_api",
    &format!("{source}\n{wide}"),
    include_str!("../fixtures/python_batch_callbacks.py"),
  );
}

#[test]
fn python_callback_guide_imports_and_lazy_calls() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0167-python-callbacks.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  write(root, "key.goo", section("```rust\n"));
  run_hosts(root, "key.goo", section("```text\n"));
  fails(root, &["check", "key.goo", "-t", "wasm"], "Python import");
  write(
    root,
    "lazy.goo",
    r#"
    use python::builtins as py;
    use python::PyObject as Object;
    use python::contextlib::suppress;
    struct PyObject {}
    impl PyObject { fn callback(n: i32) -> i32 { n + 50 } }
    multi fn repeat(x: str) -> str { x + x }
    multi fn repeat(x: i32) -> i32 { x + x }
    fn stream(bias: i32) -> Object {
      let convert: (i32) => i32 = repeat;
      let key = Local::callback((n: i32) => convert(n) + bias);
      use python::{PyObject as Local, math};
      py::map(key, [1, 2, 3])
    }
    fn main() {
      println(PyObject::callback(2));
      let values = stream(10);
      println(str(py::list(values)));
      let f = Object::callback((x: i32) => x + 2);
      with suppress(py::TypeError) { f(true); }
      println(int(f(5)));
      let g = Object::callback((x: Object) => x());
      with suppress(py::ValueError) {
        let fail = Object::callback(() => py::int("bad"));
        g(fail);
      }
      println(int(f(6)));
    }
  "#,
  );
  run_hosts(root, "lazy.goo", "52\n[12, 14, 16]\n7\n8\n");
}

#[test]
fn python_callbacks_require_concrete_supported_functions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (expression, message) in [
    ("PyObject::callback(3)", "requires a Goo function"),
    ("PyObject::callback()", "expected 1 argument"),
    ("PyObject::callback(3, 4)", "expected 1 argument"),
    (
      "PyObject::callback((xs: [Result<i32, bool>]) => xs.len())",
      "unsupported Python callback parameter 1",
    ),
    (
      "PyObject::callback((_: [(str, dict<i32, i32>)]) => 1)",
      "unsupported Python callback parameter 1",
    ),
    (
      "PyObject::callback((_: [range]) => 1)",
      "unsupported Python callback parameter 1",
    ),
    (
      "PyObject::callback((_: PyObject, _: memoryview) => 1)",
      "unsupported Python callback parameter 2",
    ),
    (
      "PyObject::callback(() -> Result<int, int> { Result::Err(2n) })",
      "unsupported Python callback result",
    ),
    (
      "PyObject::callback(() -> Result<[Result<i32, str>], str> { Result::Ok([]) })",
      "unsupported Python callback result",
    ),
    (
      "PyObject::callback(() => [Result::<i32, bool>::Ok(7)])",
      "unsupported Python callback result",
    ),
    (
      "PyObject::callback((x: i32) => () => x)",
      "unsupported Python callback result",
    ),
    (
      "PyObject::callback::<int>((n: int) => n)",
      "does not take type arguments",
    ),
    (
      "PyObject::callback(key: 3)",
      "named arguments require a declared function",
    ),
    ("py::sorted([2, 1], key: (x: i32) => x)", "cannot pass"),
  ] {
    write(
      root,
      "reject.goo",
      &format!("use python::{{PyObject, builtins as py}}; fn main() {{ {expression}; }}"),
    );
    fails(root, &["check", "reject.goo"], message);
  }
  write(
    root,
    "reject.goo",
    "fn f<T>(x: T) { PyObject::callback((_: T) => 1); } use python::PyObject;",
  );
  fails(
    root,
    &["check", "reject.goo"],
    "unsupported Python callback parameter 1",
  );
}
