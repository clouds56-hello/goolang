use super::*;

fn check(target: &str) {
  python_client(
    target,
    "loops",
    include_str!("../fixtures/python_iteration.goo"),
    include_str!("../fixtures/python_iteration.py"),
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

fn hosts(root: &Path, file: &str, expected: &str) {
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, file]), expected);
  }
}

#[test]
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0205-python-iteration.md");
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(rfc, "rust"));
  hosts(root, "guide.goo", rfc_sample(rfc, "text"));
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");
}

#[test]
fn opaque_items_remain_local_and_require_conversion() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    (
      "for (x, ..rest) in rows { let tail: [PyObject] = rest; }",
      "found PyObject",
    ),
    ("for item in rows {} println(item);", "unknown name `item`"),
    (
      "let n: i32 = [x for x in rows][0];",
      "expected i32, found PyObject",
    ),
    ("let n = sum(rows);", "expected a sequence, found PyObject"),
    ("let n = len(rows);", "expected a sequence, found PyObject"),
    ("let n = list(rows);", "expected a sequence, found PyObject"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; fn read(rows: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn adapters_preserve_lexical_scope_and_receiver_priority() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='reader'");
  let main = r#"
    fn main() {
      let xs = data::Rows { n: 3 };
      println([int(x) for x in xs]);
    }
  "#;
  write(root, "src/main.goo", main);
  write(root, "src/data.goo", "struct Rows { n: i32 }");
  let adapter = r#"
    use python::{builtins as py, PyObject};
    fn iter(rows: data::Rows) -> PyObject { py::range(rows.n) }
  "#;
  write(root, "src/loader.goo", adapter);
  fails(root, &["check", "."], "expected a sequence, found Rows");
  write(root, "src/main.goo", &format!("{main} use loader::iter;"));
  hosts(root, ".", "[0, 1, 2]\n");
  let method = r#"
    use python::{builtins as py, PyObject};
    impl data::Rows {
      #[protocol(iter)]
      fn items(self) -> PyObject { py::range(1, self.n) }
    }
  "#;
  write(root, "src/z.goo", method);
  hosts(root, ".", "[1, 2]\n");
  write(root, "src/z.goo", "");
  write(root, "src/a.goo", method);
  hosts(root, ".", "[1, 2]\n");
}
