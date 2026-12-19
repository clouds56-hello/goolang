use super::*;

#[test]
fn process_inputs_separate_compiler_options_and_test_selection() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "app.goo",
    r#"
    use std::env::{args, arg, var};
    fn main() {
      assert(arg(-1) == Option::None && arg(2147483647) == Option::None);
      assert(var("GOO_INPUT\x00suffix") == Option::None);
      assert(var("GOO_INPUT=bad") == Option::None);
      assert(var("") == Option::None);
      println(args(), arg(0), arg(1));
      println(var("GOO_INPUT"), var("GOO_EMPTY"), var("GOO_MISSING"));
    }
    #[test]
    fn hidden_selector() { assert(args() == [] && arg(0) == Option::None); }
  "#,
  );
  let expected = concat!(
    "[\"\", \"--help\", \"a b\", \"语料\", \"--\", \"--python-version\", \"none\"] ",
    "Option::Some(\"\") Option::Some(\"--help\")\n",
    "Option::Some(\"é🌑\") Option::Some(\"\") Option::None\n",
  );
  for (target, runner) in [
    ("wasm", "bun"),
    ("wasm", "node"),
    ("python", ""),
    #[cfg(all(target_os = "linux", target_endian = "little"))]
    ("native", ""),
  ] {
    let run = Command::new(GOO)
      .current_dir(root)
      .args([
        "run",
        "--python-version",
        support::python_version(),
        "app.goo",
        "-t",
        target,
      ])
      .args([
        "--",
        "",
        "--help",
        "a b",
        "语料",
        "--",
        "--python-version",
        "none",
      ])
      .env("GOO_JS", runner)
      .env("GOO_INPUT", "é🌑")
      .env("GOO_EMPTY", "")
      .env_remove("GOO_MISSING")
      .output()
      .unwrap();
    assert!(
      run.status.success(),
      "{target}/{runner} {}",
      String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
      String::from_utf8(run.stdout).unwrap(),
      expected,
      "{target}/{runner}"
    );
    assert!(success(root, &["test", "app.goo", "-t", target]).contains("1 passed"));
  }
}

#[test]
fn process_guide_and_closed_host_signatures() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let guide = include_str!("../../rfcs/0158-process-inputs.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  write(root, "split.goo", section("```rust\n"));
  let run = Command::new(GOO)
    .current_dir(root)
    .args(["run", "split.goo", "--", "--limit", "10"])
    .env("GOO_SPLIT", "eval")
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  assert_eq!(String::from_utf8(run.stdout).unwrap(), section("```text\n"));
  for (declaration, error) in [
    ("fn a() = host::missing;", "unknown host operation"),
    (
      "fn a(i: str) -> Option<bytes> = host::argument;",
      "fn(i32) -> Option<bytes>",
    ),
    (
      "fn a(s: str) -> Option<str> = host::environment;",
      "fn(str) -> Option<bytes>",
    ),
    (
      "fn a(s: str, t: str) -> Option<bytes> = host::environment;",
      "fn(str) -> Option<bytes>",
    ),
    (
      "fn a<T>(s: str) -> Option<bytes> = host::environment;",
      "plain function",
    ),
    (
      "fn a(s: str = \"x\") -> Option<bytes> = host::environment;",
      "plain function",
    ),
    (
      "multi fn a(s: str) -> Option<bytes> = host::environment;",
      "plain function",
    ),
    ("#[test] fn a() = host::argument;", "plain function"),
    (
      "struct S {} impl S { fn a(self) -> Option<bytes> = host::argument; }",
      "plain function",
    ),
  ] {
    write(root, "bad.goo", declaration);
    fails(root, &["check", "bad.goo"], error);
  }
}
