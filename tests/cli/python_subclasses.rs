use super::*;

const GUIDE: &str = include_str!("../../rfcs/0318-python-classes.md");
const STATIC_GUIDE: &str = include_str!("../../rfcs/0320-python-static-methods.md");
const AUTOGRAD: &str = include_str!("../../examples/torch_layers/src/autograd.goo");
const SOURCE: &str = include_str!("../fixtures/python_subclasses.goo");
const CLIENT: &str = include_str!("../fixtures/python_subclasses.py");

#[test]
fn class_identity_binding_and_overrides() {
  for host in python_types::hosts() {
    python_client(host, "subclasses", SOURCE, CLIENT);
  }
}

#[test]
fn static_methods_decorate_before_binding_and_check_live_results() {
  let source = include_str!("../fixtures/python_static.goo");
  let program = goolang::Package::single(source).check().unwrap();
  let class = &program.python_classes["Calc"];
  let adjust = &class.methods["adjust"];
  assert!(adjust.is_static);
  assert_eq!(adjust.decorators, ["wrappers.outer", "wrappers.inner"]);
  assert!(!class.methods["bound"].is_static);
  let stub = goolang::python::emit_stub(&program).unwrap();
  assert!(stub.contains("  @staticmethod\n  def adjust(n: int = ...) -> int: ..."));
  assert!(stub.contains("  @staticmethod\n  def increment(n: int | None) -> int: ..."));
  assert!(stub.contains("  @staticmethod\n  def zero() -> int: ..."));
  assert!(stub.contains("  def bound(self, n: int) -> int: ..."));
  assert!(!stub.contains("wrappers"));
  for host in python_types::hosts() {
    python_client(
      host,
      "python_static",
      source,
      include_str!("../fixtures/python_static.py"),
    );
  }
}

#[test]
fn static_methods_round_trip_through_a_generated_stub() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'consumer'\n[python]\ntype_paths = ['.']",
  );
  write(
    root,
    "library.goo",
    r#"
use python::builtins::object;
#[python(class)]
pub type Calc: object {
  fn adjust(n: int = 2n) -> int { n + 1n }
  fn staticmethod(self) -> int { 1n }
  fn zero() -> int { 0n }
}
"#,
  );
  success(
    root,
    &["build", "library.goo", "-t", "pyi", "-o", "library.pyi"],
  );
  success(root, &["build", "library.goo", "-o", "library.pyc"]);
  let consumer = r#"
use python::library::Calc;

pub fn total() -> int {
  Calc::adjust(n: 3) + Calc.adjust() + Calc().adjust(1) + Calc.zero()
}
"#;
  write(root, "src/consumer.goo", consumer);
  let script = r#"
import sys
sys.path.insert(0, ".")
import consumer
import library

assert consumer.total() == 9
library.Calc.adjust = staticmethod(lambda n=2: 2 * n)
assert consumer.total() == 12
library.Calc.zero = staticmethod(lambda: "bad")
try:
  consumer.total()
except TypeError:
  pass
else:
  raise AssertionError("expected a checked result from the imported class")
"#;
  for host in python_types::hosts() {
    run_python_client(root, host, "consumer", ".", script);
  }
  for call in ["Calc.adjust", "Calc::adjust", "Calc().adjust"] {
    write(
      root,
      "src/consumer.goo",
      &format!("use python::library::Calc; fn bad() {{ {call}(\"x\"); }}"),
    );
    fails(root, &["check"], "expected int, found str");
  }
}

#[test]
fn a_shadowed_staticmethod_in_a_python_class_keeps_calls_dynamic() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'caller'\n[python]\ntype_paths = ['.']",
  );
  write(
    root,
    "lib.py",
    r#"
class Reader:
  staticmethod = lambda f: lambda text: text

  @staticmethod
  def read(n: int) -> int:
    return n
"#,
  );
  write(
    root,
    "src/caller.goo",
    r#"
use python::lib::Reader;
fn read() -> str { Reader.read("text")$str }
"#,
  );
  success(root, &["check"]);
}

#[test]
fn class_declarations_and_typed_calls() {
  let pkg = goolang::Package::single(SOURCE);
  let (program, hir, _) = pkg.check_with_mir().unwrap();
  let counter = &program.python_classes["Counter"];
  assert_eq!(counter.base, "builtins.object");
  assert!(counter.public);
  assert!(!program.python_classes["Hidden"].public);
  for (name, binding) in &counter.methods {
    let id = binding.function;
    let method = &program.functions[id];
    assert_eq!(method.name, format!("Counter::{name}"));
    assert!(!method.public && method.python_method);
    assert!(hir.functions.iter().any(|f| f.linked_function == Some(id)));
  }
  let stub = goolang::python::emit_stub(&program).unwrap();
  assert!(stub.contains("class Counter(object):\n  value: int\n"));
  assert!(stub.contains("  def __init__(self, value: int = ...) -> None: ..."));
  assert!(stub.contains("  def add(self, step: int = ...) -> int: ..."));
  assert!(stub.contains("  def next(self, n: int | None) -> int: ..."));
  assert!(stub.contains("def make(start: int) -> Counter: ..."));
  assert!(!stub.contains("Hidden") && !stub.contains("#[python(method)]"));
  let guide = goolang::Package::single(rfc_sample(GUIDE, "rust"))
    .check()
    .unwrap();
  let stub = goolang::python::emit_stub(&guide).unwrap();
  assert!(stub.contains("class Projection(_nn.Module):"));
  assert!(stub.contains("  def forward(self, x: _torch.Tensor) -> _torch.Tensor: ..."));
  let example =
    goolang::Package::single(include_str!("../../examples/torch_layers/src/layers.goo"))
      .check()
      .unwrap();
  let stub = goolang::python::emit_stub(&example).unwrap();
  assert!(stub.contains("  proj: _nn.Module"));
}

#[test]
fn autograd_sample_has_a_checked_python_interface() {
  assert_eq!(AUTOGRAD, rfc_sample(STATIC_GUIDE, "rust"));
  let guide = include_str!("../../docs/python.md")
    .split_once("## Write a custom backward pass")
    .unwrap()
    .1;
  assert_eq!(AUTOGRAD, rfc_sample(guide, "rust"));
  let program = goolang::Package::single(AUTOGRAD).check().unwrap();
  let class = &program.python_classes["Square"];
  assert_eq!(class.base, "torch.autograd.Function");
  assert!(class.methods.values().all(|m| m.is_static));
  assert_eq!(
    class.methods["backward"].decorators,
    ["torch.autograd.function.once_differentiable"]
  );
  let stub = goolang::python::emit_stub(&program).unwrap();
  assert!(
    stub.contains("  @staticmethod\n  def forward(ctx: "),
    "{stub}"
  );
  assert!(
    stub.contains(", grad: _torch.Tensor) -> _torch.Tensor: ..."),
    "{stub}"
  );
  assert!(
    stub.contains("def square(x: _torch.Tensor) -> _torch.Tensor: ..."),
    "{stub}"
  );
}

#[test]
fn initializer_fields_and_inferred_results_can_depend_on_each_other() {
  let source = r#"
use python::builtins::object;

#[python(class)]
pub type Totals: object {
  fn add(self, n: int?) { self.total + n! }

  #[protocol(init)]
  fn init(self, n: int) {
    self.start = n;
    self.base = self.start + 1n;
    self.total = self.compute(n);
  }

  fn compute(self, n: int?) { self.base + n! }
}

pub fn value() -> int { Totals(2).add(3) }
"#;
  let program = goolang::Package::single(source).check().unwrap();
  let stub = goolang::python::emit_stub(&program).unwrap();
  for field in ["base", "total"] {
    assert!(stub.contains(&format!("  {field}: int\n")));
  }
  assert!(stub.contains("  def add(self, n: int | None) -> int: ..."));
  for host in python_types::hosts() {
    python_client(
      host,
      "totals",
      source,
      "import sys\nsys.path.insert(0, '.')\nimport totals\nassert totals.value() == 8",
    );
  }
}

#[test]
fn package_scope_and_embedded_class_calls() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'app'");
  write(root, "src/zoo.goo", SOURCE);
  write(
    root,
    "src/app.goo",
    r#"
use zoo::Counter as Count;

fn main() {
  let a: zoo::Counter = Count(value: 11);
  let b = zoo::Counter();
  println(a.add(), b.add(step: 2), a.next(4));
}

#[test]
fn class_works() {
  assert(Count().add() == 1n);
  assert(Count::start(3).value == 3n);
  assert(zoo::Counter.start(4).value == 4n);
  let Count = (n: int) => n + 1n;
  assert(Count(3n) == 4n);
}
"#,
  );
  for host in python_types::hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(success(root, &["run", "-t", target]), "12 2 16\n");
    success(root, &["test", "-t", target]);
  }
  fails(root, &["check", "-t", "wasm"], "Python");
  write(root, "src/app.goo", "fn main() { Counter(3); }");
  fails(root, &["check"], "unknown function `Counter`");
  write(root, "src/app.goo", "fn main() { zoo::Counter(\"bad\"); }");
  fails(root, &["check"], "expected int, found str");
}

#[test]
fn inherited_constructor_and_self_use_the_declared_class() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'items'\n[python]\ntype_paths = ['.']",
  );
  write(
    root,
    "support.py",
    r#"
from typing import Self


class Base:
  def __init__(self, n: int):
    self.n = n

  def same(self) -> Self:
    return self

  def value(self) -> int:
    return self.n
"#,
  );
  write(
    root,
    "src/items.goo",
    r#"
use python::support::Base;

#[python(class)]
pub type Child: Base {
  fn double(self) -> int { self.value() * 2n }
}

pub fn make(n: int) -> Child { Child(n).same() }
pub fn same(child: Child) -> Child { child.same() }
"#,
  );
  let script = r#"
import sys
sys.path.insert(0, ".")
import items
from support import Base


class Wrong(items.Child):
  def same(self):
    return Base(1)


assert items.make(4).double() == 8
try:
  items.same(Wrong(3))
except TypeError:
  pass
else:
  raise AssertionError("an inherited Self must be a Child")
"#;
  for host in python_types::hosts() {
    run_python_client(root, host, "items", ".", script);
  }
  write(root, "src/bad.goo", "fn wrong() { items::Child(\"bad\"); }");
  fails(root, &["check"], "expected int, found str");
}

#[test]
fn fields_inherit_signatures_and_keep_python_objects_live() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = r#"
use python::collections::UserList;
use python::pathlib::Path;

#[pyi]
impl Path {
  name: str;
}

#[pyi]
impl UserList {
  fn count(self, value: int) -> int;
}

#[python(class)]
pub type Entries: UserList {
  fn upper(self) -> str { self.file.name.upper() }

  #[protocol(init)]
  fn init(self, source: str, values: list<int>) {
    super().__init__([1, 2, 1]);
    let path = Path(source);
    self.file = path;
    self.values = values;
  }
}

fn main() {
  let items = Entries("file.txt", [3n]);
  items.values.append(4n);
  println(items.count(1), items.upper(), items.values[1]$int);
}
"#;
  write(root, "entries.goo", source);
  for host in python_types::hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "entries.goo"]),
      "2 FILE.TXT 4\n"
    );
  }
  let program = goolang::Package::single(source).check().unwrap();
  let stub = goolang::python::emit_stub(&program).unwrap();
  assert!(stub.contains("  file: _pathlib.Path"));
  write(
    root,
    "entries.goo",
    &source.replace("items.count(1)", "items.count(false)"),
  );
  fails(root, &["check", "entries.goo"], "expected int, found bool");
}

#[test]
fn private_namesakes_have_distinct_classes_and_signatures() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'app'");
  for module in ["first", "second"] {
    write(
      root,
      &format!("src/{module}.goo"),
      &format!(
        r#"
use python::builtins::object;
#[python(class)]
type Local: object {{
  fn label(self) -> str {{ "{module}" }}
}}
fn make() -> Local {{ Local() }}
"#
      ),
    );
  }
  write(
    root,
    "src/main.goo",
    r#"
fn main() {
  println(first::make().label(), second::make().label());
}
"#,
  );
  assert_eq!(success(root, &["run"]), "first second\n");
}

#[test]
fn invalid_class_definitions_and_calls() {
  let class = "#[python(class)] pub type C: object";
  let init = "#[protocol(init)] fn init(self, n: int) { self.n = n; }";
  let declaration = format!("{class} {{ {init} fn read(self) -> int {{ self.n }} }}");
  for (source, message) in [
    (
      "#[python(class)] type C: int {}".to_owned(),
      "imported Python base",
    ),
    (format!("{class}, object {{}}"), "one imported base"),
    (
      format!("{class} {{ #[protocol(init)] fn init(n: int) {{}} }}"),
      "`self` first",
    ),
    (
      format!("{class} {{ fn read(self: int) {{}} }}"),
      "receiver as `self`",
    ),
    (
      format!("{class} {{ #[missing] fn read() {{}} }}"),
      "imported Python method decorator",
    ),
    (
      format!("{class} {{ #[trace()] fn read() {{}} }}"),
      "decorator takes no arguments",
    ),
    (
      format!("use python::builtins::property; {class} {{ #[property] fn read(self) {{}} }}"),
      "preserve method binding",
    ),
    (
      format!("{class} {{ #[protocol(init)] {init} }}"),
      "expected one `#[protocol(init)]`",
    ),
    (format!("{class} {{ fn read() {{ super(); }} }}"), "`super`"),
    (
      format!("{class} {{ fn read(n: int) {{}} }} fn f() {{ C.read(\"text\"); }}"),
      "expected int, found str",
    ),
    (
      format!("{class} {{ fn read(n: int) {{}} }} fn f() {{ C::read(); }}"),
      "missing argument `n`",
    ),
    (
      format!("{class} {{ fn read(n: int) {{}} }} fn f() {{ C().read(x: 3); }}"),
      "unknown keyword `x`",
    ),
    (
      format!("{class} {{ fn read<T>(self, n: T) {{}} }}"),
      "non-generic",
    ),
    (
      format!("{class} {{ fn __init__(self) {{}} }}"),
      "#[protocol(init)]",
    ),
    (
      format!("{class} {{ #[protocol(init)] fn init(self) -> int {{ 1n }} }}"),
      "must return `()`",
    ),
    (
      format!("{class} {{ {init} {init} }}"),
      "duplicate Python method",
    ),
    (
      format!("{class} {{ fn f(self) {{ super(1); }} }}"),
      "without arguments",
    ),
    (
      format!("struct S {{}} {class} {{ fn f(self, x: S) {{}} }}"),
      "unsupported Python method parameter",
    ),
    (
      format!("{declaration} fn f() {{ C(); }}"),
      "missing argument `n`",
    ),
    (
      format!("{declaration} fn f() {{ C(value: 1); }}"),
      "unknown keyword `value`",
    ),
    (
      format!("{declaration} fn f() {{ C(3).read(1); }}"),
      "too many positional arguments",
    ),
    (
      format!("{declaration} fn f() -> str {{ C(1).n }}"),
      "expected str, found int",
    ),
    (
      format!("{declaration} fn f() -> str {{ C(1).read() }}"),
      "expected str, found int",
    ),
    (
      format!("{class} {{}} #[python(class)] type D: object {{}} fn f() -> C {{ D() }}"),
      "expected C, found D",
    ),
  ] {
    let pkg = goolang::Package::single(format!("use python::builtins::object; {source}"));
    let error = pkg.check().unwrap_err();
    assert!(error.message.contains(message), "{source}: {error:?}");
  }
}

#[test]
#[ignore = "requires PyTorch"]
fn torch_layers_and_guide() {
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}",
    rfc_sample(GUIDE, "python")
  );
  let guide = include_str!("../../docs/python.md")
    .split_once("## Define a Python subclass")
    .unwrap()
    .1;
  for language in ["python", "rust"] {
    assert_eq!(rfc_sample(GUIDE, language), rfc_sample(guide, language));
  }
  let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/torch_layers");
  let client = format!(
    "{}\n{}",
    include_str!("../fixtures/torch_layers.py"),
    rfc_sample(
      include_str!("../../examples/torch_layers/README.md"),
      "python"
    )
  );
  for host in python_types::hosts() {
    python_client(host, "layers", rfc_sample(GUIDE, "rust"), &script);
    let dir = tempdir().unwrap();
    run_python_client(dir.path(), host, "torch_layers", example, &client);
    let target = if host == "extension" { "native" } else { host };
    let output = success(dir.path(), &["run", "-t", target, example]);
    let (before, after) = output
      .trim()
      .strip_prefix("Loss ")
      .unwrap()
      .split_once(" -> ")
      .unwrap();
    assert!(
      after.parse::<f64>().unwrap() < before.parse::<f64>().unwrap(),
      "{output}"
    );
  }
}
