use super::*;

fn check(target: &str) {
  python_client(
    target,
    "callback_names",
    include_str!("../fixtures/python_keyword_callbacks.goo"),
    include_str!("../fixtures/python_keyword_callbacks.py"),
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
  let rfc = include_str!("../../rfcs/0219-python-keyword-callbacks.md");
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
fn no_labels_from_indirect_functions() {
  let dir = tempdir().unwrap();
  let need = "named_callback needs an inline lambda, function or bound method";
  for (expr, diagnostic) in [
    ("stored", need),
    ("given", need),
    ("returned()", need),
    ("holder.op", need),
    ("[direct][0]", need),
    ("if true { direct } else { direct }", need),
    ("2", "Python callback requires a Goo function"),
    ("(b: Box) => 1", "unsupported Python callback parameter 1"),
    (
      "(n: i32) => Box { n }",
      "unsupported Python callback result",
    ),
    ("(x: i32, x: i32) => x", "duplicate lambda parameter"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!(
        "
use python::PyObject;
type Op = (i32) => i32;
struct Holder {{ op: Op }}
struct Box {{ n: i32 }}
fn direct(value: i32) -> i32 {{ value }}
fn returned() -> Op {{ direct }}
fn bad(given: Op) {{
  let holder = Holder {{ op: direct }};
  let stored = direct;
  PyObject::named_callback({expr});
}}"
      ),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn module_reference_keeps_its_own_labels_in_either_order() {
  let mut pkg = goolang::Package::single("");
  pkg.sources = [
    (
      "a.goo",
      "use python::PyObject;
use b::shift as imported;
pub fn named() -> PyObject { PyObject::named_callback(imported) }
pub fn other() -> PyObject { PyObject::named_callback(shift) }
fn shift(start: i32) -> i32 { start + 2 }",
    ),
    ("b.goo", "fn shift(input: i32) -> i32 { input + 1 }"),
  ]
  .into_iter()
  .map(|(path, text)| goolang::Source {
    path: path.into(),
    text: text.into(),
  })
  .collect();
  let first = pkg.check().unwrap();
  pkg.sources.reverse();
  let second = pkg.check().unwrap();
  for program in [&first, &second] {
    let mut names: Vec<_> = program
      .functions
      .iter()
      .filter(|f| !f.public && !f.parameter_labels.is_empty())
      .map(|f| f.parameter_labels[0].as_deref().unwrap())
      .collect();
    names.sort_unstable();
    assert_eq!(names, ["input", "start"]);
  }
  for version in ["3.12", "3.13", "3.14"] {
    let emit = |p| goolang::python::emit_for(p, version.parse().unwrap()).unwrap();
    assert!(emit(&first) == emit(&second));
  }
}
