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
  for rfc in [
    include_str!("../../rfcs/0211-python-unpacking.md"),
    include_str!("../../rfcs/0235-python-rest-bindings.md"),
  ] {
    guide(rfc);
  }
}

fn guide(rfc: &str) {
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
fn only_unconditional_tuple_bindings_consume_python_iterables() {
  let dir = tempdir().unwrap();
  let tuple = "expected a tuple, found PyObject";
  for (body, diagnostic) in [
    ("let (a, b) = x else { return; };", tuple),
    ("if let (a, b) = x { }", tuple),
    ("while let (a, b) = x { }", tuple),
    ("let (a, b) | (a, b) = x;", tuple),
    ("match x { (a, b) => (), _ => () };", tuple),
    ("let (a, ..rest) = x else { return; };", tuple),
    ("if let (a, ..rest) = x {}", tuple),
    ("while let (..rest) = x {}", tuple),
    ("let (a, ..rest) | (a, ..rest) = x;", tuple),
    ("match x { (..rest) => (), _ => () };", tuple),
    ("let (a, ..a) = x;", "duplicate pattern binding"),
    (
      "let (..rest) = x; let y: [PyObject] = rest;",
      "found PyObject",
    ),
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

fn check_rest(target: &str) {
  // The low argument byte holds the prefix. Exercise the maximum and
  // a suffix large enough to require two EXTENDED_ARG instructions.
  let source = format!(
    "{}\npub fn wide(({}, ..extra, {}): Object) -> (Object, Object, Object, Object, Object) {{
      (a0, a254, extra, b0, b256)
    }}",
    include_str!("../fixtures/python_rest.goo"),
    (0..255)
      .map(|i| format!("a{i}"))
      .collect::<Vec<_>>()
      .join(", "),
    (0..257)
      .map(|i| format!("b{i}"))
      .collect::<Vec<_>>()
      .join(", "),
  );
  let script = format!(
    "{}\nassert api.wide(iter(range(515))) == (0, 254, [255, 256, 257], 258, 514)",
    include_str!("../fixtures/python_rest.py")
  );
  python_client(target, "rest", &source, &script);
}

#[test]
fn rest_bytecode() {
  check_rest("python");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn rest_extension() {
  check_rest("extension");
}

#[test]
fn python_rest_prefix_limit_has_a_diagnostic() {
  let dir = tempdir().unwrap();
  let fields = "_, ".repeat(256);
  write(
    dir.path(),
    "wide.goo",
    &format!("use python::PyObject; fn f(x: PyObject) {{ let ({fields}..rest) = x; }}"),
  );
  fails(dir.path(), &["check", "wide.goo"], "at most 255 fields");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn rest_tensors() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    python_client(
      target,
      "rest",
      include_str!("../fixtures/python_rest.goo"),
      include_str!("../fixtures/python_rest_tensors.py"),
    );
  }
}
