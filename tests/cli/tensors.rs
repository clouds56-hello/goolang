use super::*;

const GUIDE: &str = include_str!("../../rfcs/0170-checked-tensors.md");

fn example(fence: &str) -> &'static str {
  GUIDE
    .split_once(fence)
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0
}

fn dependency(root: &Path) {
  write(
    root,
    "packages/tensors/Goo.toml",
    include_str!("../../packages/tensors/Goo.toml"),
  );
  write(
    root,
    "packages/tensors/src/torch.goo",
    include_str!("../../packages/tensors/src/torch.goo"),
  );
  write(
    root,
    "workloads/input/Goo.toml",
    include_str!("../../workloads/tensor_inputs/Goo.toml"),
  );
}

#[test]
fn markers_distinguish_python_objects_before_execution() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  dependency(root);
  let dir = root.join("workloads/input");
  let program = example("```rust\n");
  assert_eq!(
    program,
    include_str!("../../workloads/tensor_inputs/src/main.goo")
  );
  write(&dir, "src/main.goo", program);
  success(&dir, &["check", "-t", "python"]);
  fails(&dir, &["check", "-t", "wasm"], "Python import");
  write(
    &dir,
    "src/wrong.goo",
    "use main::first; use tensors::torch::{Tensor, Float32};
    fn wrong(value: Tensor<Float32>) -> int { first(value) }",
  );
  fails(
    &dir,
    &["check"],
    "expected tensors::Tensor<tensors::Int64>, found tensors::Tensor<tensors::Float32>",
  );
  write(&dir, "src/wrong.goo", "fn wrong(value: Tensor<Int64>) {}");
  fails(&dir, &["check"], "Tensor");
}

#[test]
fn tensor_markers_and_imports_ignore_file_order() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  dependency(root);
  let dir = root.join("workloads/input");
  let build = |reverse: bool| {
    let mut items = [
      "use python::PyObject;",
      "use tensors::torch::{int64 as ids, Tensor, TensorError, Int64};",
      "type Tokens = Tensor<Int64>;",
      "fn checked(x: PyObject) -> Result<Tokens, TensorError> { ids(x)!.require_shape([-1n, 4n]) }",
    ];
    if reverse {
      items.reverse();
    }
    let name = if reverse { "z" } else { "a" };
    write(&dir, "src/a.goo", "");
    write(&dir, "src/z.goo", "");
    write(&dir, &format!("src/{name}.goo"), &items.join("\n"));
    write(
      &dir,
      "src/main.goo",
      &format!(
        "use {name}::checked; use python::PyObject;
      pub fn valid(data: PyObject) -> bool {{ checked(data).is_ok() }}"
      ),
    );
    let mut files = vec![];
    for (target, file) in [("python", "values.pyc"), ("extension", "values.so")] {
      if target == "extension" && goolang::native::check_host().is_err() {
        continue;
      }
      success(&dir, &["build", "-t", target, "-o", file]);
      files.push(fs::read(dir.join(file)).unwrap());
    }
    files
  };
  assert!(build(false) == build(true));
}

#[test]
#[ignore = "requires PyTorch"]
fn tensor_package_with_pytorch() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  for host in ["python", "native"] {
    if host == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "workloads/tensor_inputs", "-t", host]),
      example("```text\n")
    );
    success(root, &["test", "packages/tensors", "-t", host]);
    success(root, &["test", "workloads/byte_lm", "-t", host]);
  }
}

#[test]
#[ignore = "requires PyTorch"]
fn python_callers_retain_their_tensor_views() {
  let tmp = tempdir().unwrap();
  dependency(tmp.path());
  let dir = tmp.path().join("workloads/input");
  write(
    &dir,
    "src/input.goo",
    r#"use python::PyObject;
use tensors::torch::float32;

pub fn matrix(data: PyObject) -> PyObject {
  match float32(data).and_then(x => x.require_shape([-1n, 2n])) {
    Result::Ok(x) => x.raw,
    Result::Err(error) => {
      use python::builtins as py;
      py::str(str(error))
    },
  }
}
"#,
  );
  let script = r#"
import sys
import torch
sys.path.insert(0, ".")
import checked

x = torch.arange(6, dtype=torch.float32, requires_grad=True)
view = x.view(2, 3).t()
out = checked.matrix(view)
assert out is view and not out.is_contiguous()
out.square().sum().backward()
assert torch.equal(x.grad, 2 * x)
assert "Shape" in checked.matrix(x)
assert "DType" in checked.matrix(view.long())
assert "NotTensor" in checked.matrix([1, 2])
nested = torch.nested.nested_tensor([torch.ones(1), torch.ones(2)], layout=torch.jagged)
assert "nested" in checked.matrix(nested)
"#;
  for (host, file) in [("python", "checked.pyc"), ("extension", "checked.so")] {
    if host == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    let folder = dir.join(host);
    fs::create_dir(&folder).unwrap();
    success(
      &dir,
      &["build", "-t", host, "-o", &format!("{host}/{file}")],
    );
    let result = Command::new(goolang::python::interpreter())
      .current_dir(folder)
      .args(["-I", "-c", script])
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{host}: {}",
      String::from_utf8_lossy(&result.stderr)
    );
  }
}
