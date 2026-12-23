use super::*;

const GUIDE: &str = include_str!("../../rfcs/0306-live-python-containers.md");
const STUB: &str = include_str!("../fixtures/live_containers.pyi");
const SOURCE: &str = include_str!("../fixtures/live_containers.goo");

#[test]
fn guide_reads_only_the_requested_live_items() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "batches.py", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    check_python_guide(root, host, rfc_sample(GUIDE, "text"));
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn python_classes_preserve_identity_check_lazy_reads_and_use_real_methods() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(root, "live_containers.pyi", STUB);
  write(root, "src/main.goo", SOURCE);
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/live_containers.py"),
    );
  }
}

#[test]
fn nested_indexes_lower_to_python_reads_with_one_check_at_each_level() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "live_containers.pyi", STUB);
  write(root, "client.goo", SOURCE);
  let mir = success(root, &["mir", "client.goo"]);
  let cell = mir
    .split_once("fn cell(")
    .unwrap()
    .1
    .split_once("\n}")
    .unwrap()
    .0;
  let checks: Vec<_> = cell
    .lines()
    .filter_map(|line| {
      let op = line.split_once(" = python.")?.1;
      op.split_whitespace().next()
    })
    .collect();
  assert_eq!(
    checks,
    ["index", "check[PyList<int>]", "index", "check[int]"],
    "{cell}"
  );
  success(
    root,
    &["build", "client.goo", "-t", "pyi", "-o", "client.pyi"],
  );
  let stub = fs::read_to_string(root.join("client.pyi")).unwrap();
  for line in [
    "def cell(matrix: list[list[int]]) -> int: ...",
    "def groups(xs: dict[str, list[int]]) -> dict[str, list[int]]: ...",
    "def sets(xs: set[str]) -> set[str]: ...",
  ] {
    assert!(stub.contains(line), "{stub}");
  }
}

#[test]
fn live_contracts_reject_wrong_classes_keys_and_ambiguous_checks() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "live_containers.pyi", STUB);
  let imports = "use python::{List, Dict, Set, PyObject, live_containers as api};";
  for (source, error) in [
    ("fn f(xs: List<int, str>) {}", "expects 1 type argument"),
    ("fn f(xs: Dict<int>) {}", "expects 2 type arguments"),
    ("fn f(xs: Set<int, str>) {}", "expects 1 type argument"),
    ("fn f(xs: List<[int]>) {}", "unsupported Python list item"),
    ("fn f(xs: Set<bytearray>) {}", "unsupported Python set item"),
    (
      "fn f(d: Dict<str, [int]>) {}",
      "unsupported Python dict value",
    ),
    (
      "fn f(xs: List<int>) -> str { xs[0] }",
      "expected str, found int",
    ),
    ("fn f(xs: List<int>) -> int { xs[\"x\"] }", "expected int"),
    ("fn f(d: Dict<str, int>) { d.get(3); }", "expected str"),
    ("fn f(d: Dict<str, int>) { d[0]; }", "expected str"),
    (
      "fn f(d: Dict<str, int>) -> dict<str, int> { d }",
      "expected dict<str, int>",
    ),
    (
      "fn f(d: dict<str, bool>) -> Dict<str, int> { d }",
      "expected PyDict<str, int>",
    ),
    ("fn f(xs: List<int>) -> [int] { xs }", "expected [int]"),
    (
      "fn f(xs: List<str>) { api::count(xs); }",
      "expected PyList<int>",
    ),
    (
      "fn f(xs: Set<int>) { api::count(xs); }",
      "expected PyList<int>",
    ),
    (
      "fn f(xs: List<int>) { api::step(xs); }",
      "expected PyDict<str, int>",
    ),
    (
      "fn f(xs: Set<int>) { api::step(xs); }",
      "expected PyDict<str, int>",
    ),
    (
      "fn f(xs: Set<int>) -> [str] { [x for x in xs] }",
      "expected str, found int",
    ),
    (
      "fn f(x) { x$(List<int> | [int]); }",
      "unsupported Python type check",
    ),
    (
      "fn f(x) { x$(List<int> | List<str>); }",
      "unsupported Python type check",
    ),
    (
      "fn f(x) { x$(Dict<str, int> | dict<str, int>); }",
      "unsupported Python type check",
    ),
    (
      "fn f(x) { x$(Set<int> | Set<str>); }",
      "unsupported Python type check",
    ),
  ] {
    write(root, "bad.goo", &format!("{imports}\n{source}"));
    fails(root, &["check", "bad.goo"], error);
  }
}
