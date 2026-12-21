use super::*;

const GUIDE: &str = include_str!("../../rfcs/0277-python-metaclass-stubs.md");

#[test]
fn stream_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "flags.pyi", rfc_sample(GUIDE, "pyi"));
  write(root, "io.pyi", rfc_sample(GUIDE, "python"));
  let source = rfc_sample(GUIDE, "rust");
  write(root, "main.goo", source);
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  write(
    root,
    "main.goo",
    &source.replace("stream.close();", "let status: int = stream.closed;"),
  );
  fails(root, &["check", "main.goo"], "expected int, found bool");
}

fn check_types(root: &Path, source: &str) {
  write(root, "src/main.goo", source);
  let output = check_without_python(root);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn scalar_exports_follow_annotations_only() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "data/kinds.py",
    r#"
from builtins import bool as Flag, int as Count, float as Rate
from builtins import str as Label, complex as Phase, bytes as Key, bytearray as Buf
from builtins import str as _Hidden
Shadow = int
"#,
  );
  write(root, "data/__init__.pyi", "from .kinds import *");
  write(root, "other.pyi", "from builtins import str as Flag");
  write(root, "both.pyi", "from data import *\nfrom other import *");
  write(root, "loop.pyi", "from loop import Flag");
  write(
    root,
    "reader.pyi",
    r#"
from data import Flag, Count
import data as d
import both
import loop
def read(n: Count) -> "tuple[Flag, Count, d.Rate, d.Label, d.Phase, d.Key, d.Buf]": ...
def status() -> Flag | None: ...
def conflict() -> both.Flag: ...
def cycle() -> loop.Flag: ...
def private() -> d._Hidden: ...
def assignment() -> d.Shadow: ...
"#,
  );
  check_types(
    root,
    r#"
use python::{PyObject, reader, data};
fn test() {
  let _: (bool, int, float, str, complex, bytes, bytearray) = reader::read(1);
  let _: bool | None = reader::status();
  let _: PyObject = reader::conflict();
  let _: PyObject = reader::cycle();
  let _: PyObject = reader::private();
  let _: PyObject = reader::assignment();
  let _: PyObject = data::Count("42");
}
"#,
  );
  write(
    root,
    "src/main.goo",
    "use python::reader; fn probe() { reader::read(false); }",
  );
  fails(root, &["check"], "expected int, found bool");
}

#[test]
fn keep_unknown_metaclasses_and_overrides_dynamic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "markers.pyi",
    r#"
from builtins import type as Meta
class Plain(Meta): pass
class Changed(Meta):
  def mro(cls): ...
class Other(Meta):
  value: int
class Indirect(Plain): ...
class Multiple(Meta, Base): ...
class Hidden(Meta):
  if condition:
    def mro(cls): ...
class Duplicate(Meta): ...
Duplicate = Plain
class WithOptions(Meta, flag=True): ...
@decorator
class Decorated(Meta): ...
class type: ...
class Shadowed(type): ...
"#,
  );
  write(
    root,
    "source.py",
    r#"
class Local(type): pass
class Parent:
  value: str
class Child(Parent, metaclass=Local): pass
"#,
  );
  write(
    root,
    "model.pyi",
    r#"
from markers import Plain as Marker
import markers as m
class Parent:
  value: str
class Builtin(Parent, metaclass=type): ...
class Normal(Parent, metaclass=Marker): ...
class Override(Normal):
  value = None
class Unknown(Parent, metaclass=Missing):
  flag: bool
class Computed(Parent, metaclass=choose()): ...
class Changed(Parent, metaclass=m.Changed): ...
class Other(Parent, metaclass=m.Other): ...
class Indirect(Parent, metaclass=m.Indirect): ...
class Multiple(Parent, metaclass=m.Multiple): ...
class Hidden(Parent, metaclass=m.Hidden): ...
class Duplicate(Parent, metaclass=m.Duplicate): ...
class WithOptions(Parent, metaclass=m.WithOptions): ...
class Decorated(Parent, metaclass=m.Decorated): ...
class Shadowed(Parent, metaclass=m.Shadowed): ...
class Options(Parent, metaclass=Marker, flag=True): ...
class Dynamic(Parent, **options): ...
"#,
  );
  check_types(
    root,
    r#"
use python::{model, source, PyObject};
fn test() -> [PyObject] {
  let _: str = model::Normal().value;
  let _: str = model::Builtin().value;
  let _: bool = model::Unknown().flag;
  [
    source::Child().value, model::Override().value,
    model::Unknown().value, model::Computed().value,
    model::Changed().value, model::Other().value,
    model::Indirect().value, model::Multiple().value,
    model::Hidden().value, model::Duplicate().value,
    model::WithOptions().value, model::Decorated().value,
    model::Shadowed().value, model::Options().value, model::Dynamic().value
  ]
}
"#,
  );
}

#[test]
fn inherited_properties_keep_python_dispatch_and_check_each_read() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(root, "numbers_api.pyi", "from builtins import int as Count");
  write(
    root,
    "base.pyi",
    r#"
from typing import Self
from numbers_api import Count

class Meta(type): ...
class Base(metaclass=Meta):
  @property
  def value(self) -> str: ...
  def same(self) -> Self: ...
class Left(Base): ...
class Right(Base):
  @property
  def value(self) -> Count: ...
"#,
  );
  write(
    root,
    "base.py",
    r#"
class Meta(type): pass
class Base(metaclass=Meta):
  def same(self):
    return self
class Left(Base): pass
class Right(Base): pass
"#,
  );
  write(
    root,
    "live.py",
    r#"
from base import Left, Right
class Meter(Left, Right): pass
"#,
  );
  write(
    root,
    "src/local.goo",
    r#"
use python::live::Meter;
#[pyi] impl Meter { value: str; }
fn read_text(m: Meter) -> str { m.value }
"#,
  );
  check_types(
    root,
    r#"
use python::live::Meter;
use local::read_text;
pub fn read(m: Meter) -> (Meter, int) { (m.same(), m.value) }
pub fn text(m: Meter) -> str { read_text(m) }
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
import sys
sys.path.insert(0, ".")
from live import Meter
import client

events = []
failure = RuntimeError("later read")
values = iter([2 ** 80, "local", "stale", failure])

class Current(Meter):
  @property
  def value(self):
    item = next(values)
    events.append(item)
    if item is failure:
      raise failure
    return item

m = Current()
obj, number = client.read(m)
assert obj is m and number == 2 ** 80
assert client.text(m) == "local"
try:
  client.read(m)
except TypeError as error:
  assert "value" in str(error), error
else:
  raise AssertionError("accepted a stale integer annotation")
try:
  client.read(m)
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("missing property exception")
assert events == [2 ** 80, "local", "stale", failure]
"#,
    );
  }
}

#[test]
#[ignore = "requires PyTorch with annotations for TensorBase"]
fn torch_reads_the_attached_gradient() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname='client'\n[python]\ntype_paths=[{:?}]",
      torch_type_path()
    ),
  );
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("### Read a live tensor gradient")
    .unwrap();
  let source = rfc_sample(guide, "rust");
  let script = rfc_sample(guide, "python");
  let probe = r#"
pub fn shape(p: Tensor) -> (bool, int, int, Tensor) {
  (p.is_cpu, p.dim(), p.size(0), p.contiguous())
}
"#;
  check_types(root, &format!("{source}{probe}"));
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      &format!(
        r#"
import sys
sys.path.insert(0, ".")
{script}
for dtype in (torch.float32, torch.float64):
  p = torch.nn.Parameter(torch.arange(12, dtype=dtype).reshape(4, 3))
  cpu, ndim, rows, same = client.shape(p)
  assert cpu is True and ndim == 2 and rows == 4 and same is p
  p.square().sum().backward()
  trainable, count, grad = client.gradient(p)
  assert trainable is True and count == p.numel() and grad is p.grad
  torch.testing.assert_close(grad, 2 * p, rtol=0, atol=0)
  model = torch.nn.Module()
  model.weight = model.tied = p
  model.unused = torch.nn.Parameter(torch.ones(1, dtype=dtype))
  model.frozen = torch.nn.Parameter(torch.ones(1, dtype=dtype), requires_grad=False)
  before = client.gradients(model)
  assert before[0][:2] == ("weight", True) and before[0][2] is grad
  assert before[1:] == [("unused", True, None), ("frozen", False, None)]
  replacement = torch.ones(3, 4, dtype=dtype).t()
  p.grad = replacement
  assert client.gradient(p)[2] is replacement
  assert client.gradients(model)[0][2] is replacement and before[0][2] is grad
  model.zero_grad(set_to_none=True)
  p.requires_grad_(False)
  assert client.gradient(p) == (False, 0, None)
  assert client.gradients(model)[0] == ("weight", False, None)
"#
      ),
    );
  }
  for (bad, diagnostic) in [
    (
      "let _: Tensor = p.grad;",
      "expected torch.Tensor, found None | torch.Tensor",
    ),
    ("let _: int = p.requires_grad;", "expected int, found bool"),
    ("let _: bool = p.dim();", "expected bool, found int"),
    (r#"p.requires_grad_("yes");"#, "expected bool, found str"),
  ] {
    write(
      root,
      "src/main.goo",
      &format!("{source}fn bad(p: Tensor) {{ {bad} }}"),
    );
    fails(root, &["check"], diagnostic);
  }
}
