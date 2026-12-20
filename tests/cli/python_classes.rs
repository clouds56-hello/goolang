use super::*;

const GUIDE: &str = include_str!("../../rfcs/0256-python-class-types.md");

fn check(target: &str) {
  python_client(
    target,
    "python_classes",
    include_str!("../fixtures/python_classes.goo"),
    include_str!("../fixtures/python_classes.py"),
  );
}

#[test]
fn bytecode() {
  check("python");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension");
}

#[test]
fn guide_and_qualified_types() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "guide.goo", rfc_sample(GUIDE, "rust"));
  write(
    root,
    "qualified.goo",
    r#"
    use python::pathlib as fs;
    fn name(path: fs::Path) -> str { path.name$str }
    fn main() {
      let f = fs::Path("data/checkpoint.bin")$fs::Path;
      println(name(f));
    }
  "#,
  );
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    for input in ["guide.goo", "qualified.goo"] {
      assert_eq!(
        success(root, &["run", "-t", target, input]),
        rfc_sample(GUIDE, "text")
      );
    }
  }
  fails(root, &["check", "-t", "wasm", "guide.goo"], "Python import");
}

#[test]
fn class_paths_follow_package_scope_without_loading_python() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='app'");
  write(
    root,
    "src/tools.goo",
    r#"
    fn identity(x: Data) -> Data { x }
    use python::absent_goo_library::Tensor as Data;
  "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use python::absent_goo_library as lib;
    fn keep(value: lib::Tensor) -> lib::Tensor { tools::identity(value) }
    fn f(x: lib::Tensor) {
      use python::absent_goo_library::Tensor;
      let _: Tensor = keep(x);
    }
    fn main() {}
  "#,
  );
  success(root, &["check", "-t", "python", "."]);
  for (source, message) in [
    ("fn f(x: Tensor) {}", "unknown type `Tensor`"),
    ("use python::math; fn f(x: math) {}", "unknown type `math`"),
    (
      "use python::pathlib::Path; fn f(x: Path<int>) {}",
      "expects 0 type arguments",
    ),
    (
      "use python::pathlib::Path; fn f(x: Path) {} fn main() { f(1); }",
      "expected pathlib.Path",
    ),
    (
      "use python::other::Tensor; fn f(x: Tensor) { tools::identity(x); }",
      "expected absent_goo_library.Tensor",
    ),
    (
      "use python::pathlib::Path; fn f(x: Path) { x.as::<Path>(); }",
      "unsupported conversion target",
    ),
  ] {
    write(root, "src/main.goo", source);
    fails(root, &["check", "-t", "python", "."], message);
  }
}

#[test]
#[ignore = "requires PyTorch"]
fn real_tensors_keep_identity_and_gradients() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    python_client(
      target,
      "tensor_ref",
      r#"
      use python::torch::Tensor;
      use python::torch::nn::Linear;
      use python::PyObject;

      pub fn identity(x: Tensor) -> Tensor { x }
      pub fn require_tensor(x: PyObject) -> Tensor { x$Tensor }
      pub fn scale(x: Tensor) -> Tensor { (x * 2)$Tensor }
      pub fn project(layer: Linear, x: Tensor) -> Tensor { layer(x) }
      pub fn check_inputs(batch: [Tensor]) -> Tensor { batch[0] }
      pub fn callback() -> PyObject { PyObject::callback(identity) }
      "#,
      r#"
from pathlib import Path
import sys
import torch

sys.path.insert(0, str(Path.cwd()))
import tensor_ref as api

x = torch.arange(6.0).reshape(2, 3).requires_grad_()
layer = torch.nn.Linear(3, 2, bias=False)
with torch.no_grad():
  layer.weight.fill_(1.0)

assert api.identity(x) is x
assert api.identity(layer.weight) is layer.weight
assert api.callback()(x) is x
assert api.check_inputs([x, layer.weight]) is x
assert api.require_tensor(x) is x
z = api.project(layer, api.scale(x))
assert torch.equal(z, layer(2 * x))
z.sum().backward()
assert torch.equal(x.grad, torch.full_like(x, 4.0))
assert torch.equal(layer.weight.grad, (2 * x.sum(0)).expand(2, 3))

for call in [
  lambda: api.require_tensor([1, 2]),
  lambda: api.check_inputs([x, 1]),
  lambda: api.project(torch.nn.Identity(), x),
]:
  try:
    call()
  except TypeError:
    continue
  raise AssertionError("expected a checked instance")
      "#,
    );
  }
}
