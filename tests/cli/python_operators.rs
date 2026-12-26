use super::*;

fn check(target: &str) {
  python_client(
    target,
    "arithmetic",
    include_str!("../fixtures/python_operators.goo"),
    include_str!("../fixtures/python_operators.py"),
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
#[ignore = "requires NumPy"]
fn numpy_broadcasts_collection_operands() {
  let source = r#"
use python::numpy as np;
pub fn add(x: np::ndarray) -> np::ndarray { x + [1, 2.5] }
pub fn subtract(x: np::ndarray) -> np::ndarray { [1, 2.5] - x }
pub fn mask(x: np::ndarray) -> np::ndarray { x == (2, 1) }
pub fn matches(x: np::ndarray, row: [int]) -> np::ndarray { row == x }
pub fn bad(x: np::ndarray) -> bool { (x * [1, 2, 3]).#try(ValueError).is_err() }
"#;
  let client = r#"
import sys
import numpy as np
sys.path.insert(0, ".")
import operands as op

for dtype in [np.uint8, np.float32, np.float64]:
  x = np.arange(12, dtype=dtype).reshape(6, 2)[::-1, ::-1]
  for values in [x, x[:0]]:
    np.testing.assert_equal(op.add(values), values + [1, 2.5])
    np.testing.assert_equal(op.subtract(values), [1, 2.5] - values)
    np.testing.assert_equal(op.mask(values), values == (2, 1))
    np.testing.assert_equal(op.matches(values, [3, 2]), [3, 2] == values)
    assert op.bad(values) is True
"#;
  for host in python_types::hosts() {
    python_client(host, "operands", source, client);
  }
}

#[test]
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0207-python-arithmetic.md");
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(rfc, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "guide.goo"]);
    assert_eq!(output, rfc_sample(rfc, "text"));
  }
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");
}

#[test]
fn arithmetic_preserves_static_boundaries() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    ("let n: int = x + 1;", "expected int, found PyObject"),
    ("let mut n = 4; n += x;", "expected i32, found PyObject"),
    ("x.name += 1;", "Python object assignment only supports"),
    ("x[0] *= 1;", "Python object assignment only supports"),
    ("x + [Box { a: 1 }];", "cannot pass Box directly to Python"),
    ("x * Box { a: 1 };", "cannot pass Box directly to Python"),
    ("let m: bool = x + [1];", "expected bool, found PyObject"),
    ("let ok = !x;", "expected bool, found PyObject"),
    ("if x + 2 {}", "expected bool, found PyObject"),
    ("let total = [x, x].sum();", "sum requires numeric elements"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; struct Box {{ a: i32 }} fn bad(x: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}
