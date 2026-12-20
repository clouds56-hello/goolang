use super::*;

const RFC: &str = include_str!("../../rfcs/0204-python-object-assignment.md");

fn check(target: &str) {
  python_client(
    target,
    "writes",
    include_str!("../fixtures/python_writes.goo"),
    include_str!("../fixtures/python_writes.py"),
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
fn guide_and_host_selection() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(RFC, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "guide.goo"]);
    assert_eq!(output, rfc_sample(RFC, "text"));
  }
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");
}

#[test]
fn assignment_requires_a_python_receiver_or_a_mutable_goo_collection() {
  let dir = tempdir().unwrap();
  for (statement, diagnostic) in [
    ("obj = py::dict();", "cannot assign to immutable"),
    ("obj.key += 1;", "Python object assignment only supports"),
    ("obj[1] |= 1;", "Python object assignment only supports"),
    ("obj[..] += [1];", "slice assignment only supports"),
    ("obj.0 = 1;", "a Python attribute needs a name"),
    ("obj.key = Box { x: 1 };", "cannot pass Box directly"),
    ("obj[Box { x: 1 }] = 1;", "cannot pass Box directly"),
    ("obj[0] = () => 2;", "cannot pass"),
    (
      "let mut b = Box { x: 1 }; b.x = 2;",
      "field assignment requires a Python object",
    ),
    ("let a = [obj]; a[0] = obj;", "cannot assign to immutable"),
    (
      "let mut a = [[1]]; a[0][0] = 2;",
      "indexed assignment requires a variable",
    ),
    ("let py = [1]; py[0] = 2;", "cannot assign to immutable"),
    ("py::type = 3;", "unknown local"),
    (
      "obj.type = { return; }; println(1);",
      "unreachable statement",
    ),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!(
        "use python::{{PyObject, builtins as py}}; struct Box {{ x: i32 }} fn bad(obj: PyObject) {{ {statement} }}"
      ),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn large_attribute_table_and_inline_caches() {
  let mut source = String::from("use python::PyObject; pub fn fill(obj: PyObject) {\n");
  for i in 0..300 {
    source += &format!("  obj.field_{i} = {i};\n");
  }
  source += "}\n";
  python_client(
    "python",
    "fields",
    &source,
    r#"
from types import SimpleNamespace
import sys
sys.path.insert(0, ".")
import fields
obj = SimpleNamespace()
expected = {f"field_{i}": i for i in range(300)}
for _ in range(40):
  fields.fill(obj)
  assert vars(obj) == expected
"#,
  );
}
