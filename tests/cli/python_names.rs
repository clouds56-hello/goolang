use super::*;

fn run_hosts(root: &Path, input: &str, expected: &str) {
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, input]), expected);
  }
}

#[test]
fn explicit_selectors_bypass_dynamic_python_attributes() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "calls.goo",
    r#"
    use python::builtins as py;
    fn upper(value) -> str { "lexical" }
    fn read(value) {
      println(str(value.upper()), value.::upper(), ::upper(value));
      println(value.py::len()$int, str(value.py::type().__name__));
    }
    fn main() { read("go"); }
    "#,
  );
  run_hosts(root, "calls.goo", "GO lexical lexical\n2 str\n");
}

#[test]
fn keyword_member_guide_and_lexical_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0149-python-member-names.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  let source = section("```rust\n");
  goolang::parse(source).unwrap();
  write(root, "words.goo", source);
  run_hosts(root, "words.goo", section("```text\n"));
  fails(root, &["check", "-t", "wasm", "words.goo"], "Python import");

  write(root, "Goo.toml", "[package]\nname = 'names'");
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let item = tokens::make();
      println(str(api::type(item).__name__));
      {
        println(str(api::match("go", item.match).group()));
        use python::re as api;
      }
      println(str(api::type(item.type).__name__));
      println(str(item.None), i32(item.fn), i32(item.枚));
    }
    use python::builtins as api;
  "#,
  );
  write(
    root,
    "src/tokens.goo",
    r#"
    use python::PyObject;
    use python::builtins::{type as type_of, str as to_text};
    use python::enum::{Enum, IntEnum};
    use python::enum as kinds;
    fn make() -> PyObject {
      assert(str(Enum.__name__) == str(kinds::Enum.__name__));
      assert(str(type_of(3).__name__) == "int");
      SimpleNamespace(type: to_text(2), match: "goo", None: IntEnum.__name__, fn: 4, 枚: 5)
    }
    use python::types::SimpleNamespace;
  "#,
  );
  run_hosts(root, ".", "SimpleNamespace\ngo\nstr\nIntEnum 4 5\n");
  write(root, "src/other.goo", "fn missing() { api::type(1); }");
  fails(root, &["check", "."], "import its owner from `python`");
}

#[test]
fn keywords_cannot_become_goo_bindings() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (source, message) in [
    ("use python::re::match;", "needs a local alias"),
    ("use python::enum;", "needs a local alias"),
    ("use python::re::{search, match};", "needs a local alias"),
    ("use python::re::match as type;", "expected an identifier"),
    ("fn type() {}", "expected an identifier"),
    ("fn f(match: i32) {}", "expected an identifier"),
    ("fn f() { let enum = 3; }", "expected an identifier"),
    ("fn f() { println(1.type); }", "no field `type`"),
    (
      "fn f(x: i32) {} fn g() { f(type: 1); }",
      "unknown argument `type`",
    ),
    (
      "use python::builtins as py; fn f() { py::dict(fn: 1, fn: 2); }",
      "duplicate named argument",
    ),
    (
      "use python::re; fn f() { re::match::<int>(1); }",
      "cannot take Goo type arguments",
    ),
  ] {
    write(root, "invalid.goo", source);
    fails(root, &["check", "invalid.goo"], message);
  }
  write(root, "Goo.toml", "[package]\nname = 'local'");
  write(root, "src/python.goo", "fn run() -> i32 { 3 }");
  write(
    root,
    "src/main.goo",
    "use python::match as find; fn main() {}",
  );
  fails(root, &["check", "."], "expected an identifier");
  write(
    root,
    "src/main.goo",
    r#"
    use python::run;
    fn main() {
      let value: Option<i32> = Option::None;
      println(value.unwrap_or(run()));
    }
  "#,
  );
  both(root, ".", "3\n");
}

#[test]
fn keyword_lookup_preserves_receiver_order_and_python_errors() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "members.goo",
    r#"
    use python::PyObject;
    pub fn call(factory: PyObject, read: PyObject) -> PyObject {
      factory().match(read(0), type: read(1), match: read(2), in: read(3))
    }
    pub fn field(obj: PyObject) -> PyObject { obj.type }
  "#,
  );
  for (target, name) in [("python", "members.pyc"), ("extension", "members.so")] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    success(root, &["build", "members.goo", "-t", target, "-o", name]);
    let script = r#"
import importlib.util
import sys
spec = importlib.util.spec_from_file_location("members", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)
events = []

class Subject:
  @property
  def match(self):
    events.append("lookup")
    return lambda arg, **options: (arg, list(options.items()))

def factory():
  events.append("factory")
  return Subject()

def read(index):
  events.append(index)
  return index

assert api.call(factory, read) == (0, [("type", 1), ("match", 2), ("in", 3)])
assert events == ["factory", "lookup", 0, 1, 2, 3]
try:
  api.field(Subject())
except AttributeError as error:
  assert "type" in str(error)
else:
  raise AssertionError("missing attribute was accepted")
"#;
    assert!(
      Command::new(goolang::python::interpreter())
        .current_dir(root)
        .args(["-I", "-S", "-c", script, name])
        .status()
        .unwrap()
        .success()
    );
  }
}
