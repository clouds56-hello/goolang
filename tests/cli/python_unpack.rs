use super::*;

fn check(target: &str) {
  // Exercise EXTENDED_ARG, stack limits and field order beyond 255.
  let fields = (0..257)
    .map(|i| format!("x{i}"))
    .collect::<Vec<_>>()
    .join(", ");
  let source = format!(
    "{}\npub fn wide(({fields}): Object) -> [Object] {{ [{fields}] }}",
    include_str!("../fixtures/python_unpack.goo")
  );
  let script = format!(
    "{}\nassert api.wide(iter(range(257))) == list(range(257))",
    include_str!("../fixtures/python_unpack.py")
  );
  python_client(target, "unpacked", &source, &script);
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
  let rfc = include_str!("../../rfcs/0211-python-unpacking.md");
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
fn only_fixed_unconditional_bindings_consume_python_iterables() {
  let dir = tempdir().unwrap();
  let tuple = "expected a tuple, found PyObject";
  for (body, diagnostic) in [
    ("let (a, b) = x else { return; };", tuple),
    ("if let (a, b) = x { }", tuple),
    ("while let (a, b) = x { }", tuple),
    ("let (a, b) | (a, b) = x;", tuple),
    ("match x { (a, b) => (), _ => () };", tuple),
    ("let (a, ..rest) = x;", tuple),
    ("let () = x;", tuple),
    ("let [a, b] = x;", "this pattern can fail to match"),
    ("let (a, a) = x;", "duplicate pattern binding"),
    (
      "let (a, b) = x; let i: int = a;",
      "expected int, found PyObject",
    ),
    (
      "let (a, b) = (1, 2, 3);",
      "tuple has 3 fields, pattern has 2",
    ),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; fn f(x: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}
