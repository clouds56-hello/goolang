use super::*;

const GUIDE: &str = include_str!("../../rfcs/0284-unannotated-python-functions.md");

#[test]
fn unannotated_guide_and_python_dispatch() {
  let (_, docs) = include_str!("../../docs/python.md")
    .split_once("## Start without annotations")
    .unwrap();
  for host in hosts() {
    for guide in [GUIDE, docs] {
      let script = format!(
        "import sys\nsys.path.insert(0, '.')\n{}",
        rfc_sample(guide, "python")
      );
      python_client(host, "ops", rfc_sample(guide, "rust"), &script);
    }
    python_client(
      host,
      "advanced",
      include_str!("../fixtures/python_dynamic.goo"),
      include_str!("../fixtures/python_dynamic.py"),
    );
  }
}

#[test]
fn only_omitted_slots_accept_implicit_python_values() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let strict = "this declaration requires explicit parameter types";
  for (source, message) in [
    ("fn f(x) -> int { x }", "expected int, found PyObject"),
    (
      "fn f(x) { x } fn g() { let n: int = f(1); }",
      "expected int, found PyObject",
    ),
    ("fn f(x: int) { x }", "expected None, found int"),
    ("fn f(x) -> PyObject { x }", "unknown type `PyObject`"),
    (
      "use python::PyObject; fn f(x) -> PyObject { 1 }",
      "expected PyObject, found i32",
    ),
    (
      "use python::PyObject; fn f(x: PyObject, y) { x } fn g() { f(1, 2); }",
      "expected PyObject, found i32",
    ),
    (
      "use python::PyObject; fn f(x) { x } fn g() { let op: (PyObject) => PyObject = f; op(1); }",
      "expected PyObject, found i32",
    ),
    (
      "fn f(x, n: int) { x * n } fn g() { f(1, true); }",
      "expected int, found bool",
    ),
    (
      "fn f(x) { x } fn g() { f(); }",
      "expected 1 argument, found 0",
    ),
    ("fn f(x) { x } fn g() { f(y: 1); }", "unknown argument `y`"),
    (
      "struct Row { n: int } fn f(x) { x } fn g() { f(Row { n: 1n }); }",
      "cannot pass Row directly to Python",
    ),
    (
      "struct Row { n: int } fn f(x) { Row { n: 1n } }",
      "cannot pass Row directly to Python",
    ),
    (
      "fn same<T>(x: T, y: T) -> T { x } fn f(n) { same(1, true) }",
      "expected i32, found bool",
    ),
    (
      "fn apply<T>(f: (T) => T, x: T) -> T { f(x) } fn echo(x) { x } fn g() { apply(echo, 1); }",
      "expected PyObject, found i32",
    ),
    (
      "fn echo(x) { x } fn g() { let f: (int) => int = echo; }",
      "expected (int) => int",
    ),
    (
      "fn echo(x) { x } fn g() { let items = [1]; items.map(echo); }",
      "expected (i32) => _",
    ),
    ("multi fn f(x) { x }", strict),
    ("#[kernel] pub fn f(x) -> float { x }", strict),
    ("use python::math; fn f(x) -> float = math::sqrt;", strict),
    (
      "struct S {} impl S { #[protocol(enter)] fn enter(self, x) {} }",
      strict,
    ),
    ("fn f((x, y)) { x }", "expected `:`"),
    ("fn f(mut x) { x }", "parameters are immutable"),
  ] {
    write(root, "bad.goo", source);
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn packages_check_offline_and_preserve_lexical_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'demo'");
  write(root, "src/ops.goo", rfc_sample(GUIDE, "rust"));
  let caller = r#"
struct PyObject { n: i32 }
fn main() {
  println(add(20, b: 22));
  println(add([1], [2]));
  let name = "go";
  println(name.repeat(2n));
  println(checked(20, 22) + 1n);
}
#[test]
fn direct() { assert(add(1, 2)$int == 3n); }
"#;
  write(root, "src/main.goo", "fn main() { checked(1, 2); }");
  fails(root, &["check"], "unknown function `checked`");
  write(
    root,
    "src/main.goo",
    &format!("use ops::{{add, repeat, checked}};\n{caller}"),
  );
  let offline = check_without_python(root);
  assert!(
    offline.status.success(),
    "{}",
    String::from_utf8_lossy(&offline.stderr)
  );
  assert_eq!(success(root, &["run"]), "42\n[1, 2]\ngogo\n43\n");
  assert!(success(root, &["test"]).contains("1 passed, 0 failed"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target]),
      "42\n[1, 2]\ngogo\n43\n"
    );
    success(root, &["test", "-t", target]);
  }
  for command in ["check", "build", "run", "test"] {
    fails(root, &[command, "-t", "wasm"], "unannotated parameters");
  }
  if goolang::native::check_host().is_ok() {
    // Checking a source path still finds the whole application. Only
    // removing its entry point turns a native build into a C library.
    success(root, &["check", "src/ops.goo", "-t", "native"]);
    write(root, "src/main.goo", "");
    fails(root, &["check", "-t", "native"], "--target extension");
  }
  write(root, "build/demo.pyc", "previous");
  fails(root, &["build", "-t", "both"], "Use --target python");
  assert_eq!(fs::read(root.join("build/demo.pyc")).unwrap(), b"previous");
  assert!(!root.join("build/demo.wasm").exists());
}

#[test]
fn adding_explicit_types_restores_a_portable_dependency() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'demo'\n[dependencies]\nhelper = { path = 'lib' }",
  );
  write(root, "lib/Goo.toml", "[package]\nname = 'helper'");
  write(root, "lib/src/lib.goo", "fn hidden(x) { x }");
  write(root, "src/main.goo", "fn main() { println(6); }");
  fails(root, &["check", "-t", "wasm"], "hidden");
  write(
    root,
    "lib/src/lib.goo",
    "pub fn add(a: int, b: int) -> int { a + b }",
  );
  write(
    root,
    "src/main.goo",
    "use helper::add; fn main() { println(add(2, 4)); }",
  );
  both(root, ".", "6\n");
  if goolang::native::check_host().is_ok() {
    assert_eq!(success(root, &["run", "-t", "native"]), "6\n");
  }
}

#[test]
#[ignore = "requires PyTorch"]
fn torch_operands_preserve_gradients() {
  let ops = format!(
    r#"{}
pub fn step(x, y) {{ add(repeat(x, 2), y) }}

pub fn loss(model, batch, objective) {{
  objective(model(batch["x"]), batch["target"])
}}"#,
    rfc_sample(GUIDE, "rust")
  );
  for host in hosts() {
    python_client(
      host,
      "ops",
      &ops,
      r#"
import sys
import torch

sys.path.insert(0, ".")
import ops

x = torch.tensor([2., 3.], requires_grad=True)
y = torch.tensor(5., requires_grad=True)
for f, ref in ((ops.add, x + y), (ops.step, x * 2 + y)):
  result = f(x, y)
  assert torch.equal(result, ref)
  actual = torch.autograd.grad(result.square().sum(), (x, y))
  expected = torch.autograd.grad(ref.square().sum(), (x, y))
  for got, want in zip(actual, expected):
    assert torch.equal(got, want)

class Batch(dict):
  def __getitem__(self, name):
    reads.append(name)
    return super().__getitem__(name)

reads = []
inputs = []
model = torch.nn.Linear(2, 1)
model.register_forward_pre_hook(lambda layer, args: inputs.append(args[0]))
batch = Batch(x=x, target=y.reshape(1))
objective = torch.nn.MSELoss()
actual = ops.loss(model, batch, objective)
assert reads == ["x", "target"]
assert len(inputs) == 1 and inputs[0] is x
expected = objective(model(x), y.reshape(1))
assert torch.equal(actual, expected)
variables = (x, y, model.weight)
for got, want in zip(torch.autograd.grad(actual, variables), torch.autograd.grad(expected, variables)):
  assert torch.equal(got, want)
"#,
    );
  }
}
