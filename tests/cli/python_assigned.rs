use super::*;

const GUIDE: &str = include_str!("../../rfcs/0289-python-assigned-methods.md");

fn build(root: &Path, file: &str, host: &str) {
  success(root, &["build", file, "-t", host, "--out-dir", "."]);
  success(root, &["build", file, "-t", "pyi", "--out-dir", "stubs"]);
}

#[test]
fn assigned_guide_and_live_dispatch() {
  for host in hosts() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "transforms.goo", rfc_sample(GUIDE, "rust"));
    write(root, "models.py", rfc_sample(GUIDE, "python"));
    let main = rfc_sample(GUIDE.split_once("A Goo caller").unwrap().1, "rust");
    write(root, "main.goo", main);
    build(root, "transforms.goo", host);
    let target = if host == "extension" { "native" } else { host };
    let output = Command::new(GOO)
      .current_dir(root)
      .env("PYTHONPATH", root)
      .args([
        "--python-version",
        support::python_version(),
        "run",
        "-t",
        target,
        "main.goo",
      ])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"27\n");
    fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
    for (args, expected) in [
      ("4, steps: 2", "unknown keyword `steps`"),
      ("", "missing argument `value`"),
      ("4, 2, 3", "too many positional arguments"),
      ("false", "expected int, found bool"),
      ("4, step: true", "expected int, found bool"),
      ("4, value: 1", "already supplied positionally"),
    ] {
      write(root, "bad.goo", &main.replace("4, step: 2", args));
      let result = command(root, &["check", "bad.goo"]);
      let message = String::from_utf8_lossy(&result.stderr);
      assert!(
        !result.status.success()
          && message.contains(expected)
          && message.contains("transforms.pyi"),
        "{message}"
      );
    }

    write(
      root,
      "client.goo",
      r#"
use python::models::Triple;
use python::PyObject;
pub fn run(model: Triple) -> int { model.apply(value: 5) }
pub fn checked(model: Triple) -> bool { PyObject::attempt(() => model.apply(3)).is_ok() }
"#,
    );
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
import sys
sys.path.insert(0, ".")
import client
from models import Triple

class Child(Triple):
  def apply(self, value):
    return super().apply(value) + 1

x = Triple()
assert client.run(x) == 16
assert client.run(Child()) == 17
assert client.checked(x)
x.apply = lambda value: client.run(Triple()) + value
assert client.run(x) == 21
x.apply = lambda value: True
assert not client.checked(x)
del x.apply
assert client.run(x) == 16
"#,
    );
  }
}

#[test]
fn assigned_source_functions_keep_their_own_namespace() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "pkg/__init__.py", "from .ops import transform as run");
  write(
    root,
    "pkg/ops.py",
    r#"
class Item:
  def value(self) -> int:
    return 3

def transform(owner, x: Item, /, *, tag: str = "") -> Item:
  owner.tag = tag
  return x
"#,
  );
  write(
    root,
    "models.py",
    r#"
from pkg import run as alias
import pkg.ops as ops

class Item:
  pass

def scale(model, factor: int = 2) -> int:
  return model.bias * factor

class Left:
  def __init__(this):
    this.bias = 4

  __call__ = scale
  apply = ops.transform

class Right:
  apply = alias

class Child(Left, Right):
  pass

class Local:
  apply = alias
"#,
  );
  write(
    root,
    "client.goo",
    r#"
use python::models::{Child, Right, Local};
use python::pkg::ops::Item;
#[pyi] impl Local { fn apply(self, x: str) -> str; }
fn local(x: Local) -> str { x.apply("x") }
pub fn run(x: Child, y: Right, item: Item) -> (int, Item, Item) {
  (x() + x(factor: 3), x.apply(item, tag: "left"), y.apply(item))
}
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
import sys
sys.path.insert(0, ".")
from models import Child, Right
from pkg.ops import Item
import client

x, y, item = Child(), Right(), Item()
number, first, second = client.run(x, y, item)
assert number == 20 and first is second is item
assert x.tag == "left" and y.tag == ""
"#,
    );
  }
  for (args, expected) in [
    ("x: item", "unknown keyword `x`"),
    ("item, \"ok\"", "too many positional arguments"),
    ("item, tag: 1", "expected str, found"),
    ("Item()", "expected pkg.ops.Item"),
  ] {
    let source = format!(
      "use python::models::{{Child, Item}}; use python::pkg::ops::Item as Value;
fn bad(x: Child, item: Value) {{ x.apply({args}); }}"
    );
    write(root, "bad.goo", &source);
    fails(root, &["check", "bad.goo"], expected);
  }
}

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_infers_forward_on_a_python_class_with_a_goo_method() {
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Move one method from a Python class")
    .unwrap();
  let (_, caller) = guide
    .split_once("### Call the assigned method from Goo")
    .unwrap();
  let (block, _) = rfc_sample(guide, "python")
    .split_once("block = Block")
    .unwrap();
  for host in hosts() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "blocks.py", block);
    write(root, "ops.goo", rfc_sample(guide, "rust"));
    build(root, "ops.goo", host);
    write(
      root,
      "Goo.toml",
      &format!(
        "[package]\nname='client'\n[python]\ntype_paths=['stubs', '.', {:?}]",
        torch_type_path()
      ),
    );
    let source = rfc_sample(caller, "rust");
    write(
      root,
      "src/main.goo",
      &source.replace("x, scale", "false, scale"),
    );
    fails(root, &["check"], "expected torch.Tensor, found bool");
    write(root, "src/main.goo", source);
    let check = check_without_python(root);
    assert!(
      check.status.success(),
      "{}",
      String::from_utf8_lossy(&check.stderr)
    );
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
from copy import deepcopy
import sys
import torch
sys.path.insert(0, ".")
from blocks import Block
import client

torch.manual_seed(12)
block = Block(4).double()
reference = deepcopy(block)
x = torch.randn(3, 4, dtype=torch.float64, requires_grad=True)
other = x.detach().clone().requires_grad_()
events = []
block.register_forward_hook(lambda *args: events.append("block"))
block.proj.register_forward_pre_hook(lambda owner, args: events.append(args[0]))
result = client.project(block, x)
assert len(events) == 1 and events[0] is x
expected = reference.proj(other).tanh() * 0.5
assert torch.equal(result, expected)
result.sum().backward()
expected.sum().backward()
assert torch.equal(x.grad, other.grad)
for p, q in zip(block.parameters(), reference.parameters(), strict=True):
  assert torch.equal(p.grad, q.grad)

block.forward = lambda x, scale: x
assert client.project(block, x) is x
block.forward = lambda x, scale: object()
try:
  client.project(block, x)
except TypeError:
  pass
else:
  raise AssertionError("the inferred Tensor result must be checked")
"#,
    );
  }
}

#[test]
fn only_adjacent_stub_markers_describe_bound_calls() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let stub = r#"
from typing import overload
#[python(method)]
def supported(me, i: int) -> int: ...
def unmarked(self, i: int) -> int: ...
#[python(method)]

def separated(self, i: int) -> int: ...
# #[python(method)]
def embedded(self, i: int) -> int: ...
#[python(method)]
def no_params() -> int: ...
#[python(method)]
def named(*, self: int) -> int: ...
#[python(method)]
def variable(*args: int) -> int: ...
#[python(method)]
def unknown(self, **kwargs: int) -> int: ...
#[python(method)]
@overload
def cases(self, i: int) -> int: ...
@overload
def cases(self, i: str) -> str: ...
"#;
  write(root, "api.pyi", &stub.replace('\n', "\r\n"));
  write(root, "Goo.toml", "[package]\nname='client'");
  let mut class = String::from(
    "import api\nclass Model:\n  def __init__(self) -> None: ...\n  run = api.supported\n",
  );
  let mut program = String::from(
    "use python::api;
use python::models::Model;
fn run(m: Model) -> int { m.run(4) }
fn full(m: Model) -> int { api::unmarked(m, 3) }
fn check(m: Model) {\n",
  );
  for name in [
    "unmarked",
    "separated",
    "embedded",
    "no_params",
    "named",
    "variable",
    "unknown",
    "cases",
  ] {
    class.push_str(&format!("  {name} = api.{name}\n"));
    program.push_str(&format!("  m.{name}(unexpected: true);\n"));
  }
  write(root, "models.pyi", &class);
  write(root, "src/main.goo", &format!("{program}}}"));
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  write(
    root,
    "src/main.goo",
    &format!("{program}}}").replace("m.run(4)", "m.run(false)"),
  );
  fails(root, &["check"], "expected int, found bool");
}

#[test]
fn shadowed_and_ambiguous_assignments_stay_dynamic() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "a.py", "from b import cycle");
  write(root, "b.py", "from a import cycle");
  write(root, "api.py", "def run(self, x: int) -> int: return x");
  write(
    root,
    "alternate.py",
    "from api import run\nif flag:\n  from other import run",
  );
  write(
    root,
    "again.py",
    "from api import run\nclass Model:\n  apply = run\nrun = replacement",
  );
  write(
    root,
    "stars.py",
    "from api import run\nfrom a import *\nclass Model:\n  apply = run",
  );
  write(
    root,
    "models.py",
    r#"
from api import run
from a import cycle
from alternate import run as replaced
from api import run as selected
if flag:
  selected = replacement

class Reexport:
  apply = replaced

class Reassigned:
  apply = selected

@wrapper
def decorated(owner, x: int) -> int: ...

class Base:
  apply = run

class Safe(Base):
  def __init__(self):
    super().__setattr__("other", 1)

class Later(Base):
  def __init__(self):
    if condition:
      self.apply = replacement

class Setter(Base):
  def __init__(me):
    setattr(me, "apply", replacement)

class Unknown(Base):
  def __init__(self, key):
    super().__setattr__(key, replacement)

class Conflicting:
  def __init__(self):
    self.apply = replacement

class Derived(Conflicting):
  apply = run

class Clash(Base):
  run = replacement
  apply = run

class Conditional(Base):
  if condition:
    apply = replacement

class Repeated(Base):
  apply = run
  apply = run

class Chained(Base):
  apply = other = run

class Wrapped(Base):
  apply = staticmethod(run)

class Decorated(Base):
  apply = decorated

class NotFunction(Base):
  apply = Safe

class Cycle(Base):
  apply = cycle

class LaterInFile:
  apply = late

def late(self, x: int) -> int: ...

raise RuntimeError("do not import while reading types")
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{models, again, stars, PyObject};
fn safe() -> int { models::Safe().apply(1) }
fn unknown() -> [PyObject] {
  [
    models::Later().apply(), models::Setter().apply(), models::Unknown("key").apply(),
    models::Derived().apply(), models::Clash().apply(), models::Conditional().apply(),
    models::Repeated().apply(), models::Chained().apply(), models::Wrapped().apply(),
    models::Decorated().apply(), models::NotFunction().apply(), models::Cycle().apply(),
    models::LaterInFile().apply(), again::Model().apply(), stars::Model().apply(),
    models::Reassigned().apply(), models::Reexport().apply()
  ]
}
"#,
  );
  success(root, &["check", "main.goo"]);
}
