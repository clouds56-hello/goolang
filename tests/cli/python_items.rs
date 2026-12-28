use super::*;

const GUIDE: &str = include_str!("../../rfcs/0269-python-item-reads.md");

#[test]
fn item_guide_keeps_old_and_new_layers() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let program = rfc_sample(GUIDE, "rust");
  write(root, "main.goo", program);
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
    "bad.goo",
    &program.replace("stack[-1]", "stack[\"0\"]"),
  );
  fails(root, &["check", "bad.goo"], "expected int, found str");
}

#[test]
fn bad_item_signatures_and_calls_are_rejected() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (member, message) in [
    ("fn item(self) -> str;", "exactly one required key"),
    (
      "fn item(self, _: int, _: int) -> str;",
      "exactly one required key",
    ),
    (
      "fn item(self, key: int = ...) -> str;",
      "exactly one required key",
    ),
    ("fn item(self, *, key) -> str;", "key passed positionally"),
    ("fn item(self, _: int);", "unsupported Python item type"),
    (
      "fn item(self, _: int) -> [int];",
      "unsupported Python item type",
    ),
    (
      "fn item(self, _: int) -> (str, bytearray);",
      "unsupported Python item type",
    ),
    (
      "fn item(self, _: int) -> str; #[protocol(getitem)] fn another(self, _: int) -> int;",
      "duplicate Python signature",
    ),
  ] {
    for owner in ["impl Table", "type Stack: Table"] {
      write(
        root,
        "main.goo",
        &format!("use python::missing::Table; #[pyi] {owner} {{ #[protocol(getitem)] {member} }}"),
      );
      fails(root, &["check", "main.goo"], message);
    }
  }
}

const VIEW: &str = r#"
use python::items::{Table, Entry};
#[pyi] pub type Stack: Table {
  #[protocol(getitem)] fn at(self, _: int) -> Layer;
}
#[pyi] pub type Layer: Entry {
  value: int;
  #[protocol(call)] fn apply(self, _: int) -> int;
}
"#;

const CLIENT: &str = r#"
use shapes::{Stack as Blocks, Layer};
type Stack = Blocks;
use python::items::Table;
use python::PyObject;

#[pyi] impl Table {
  #[protocol(getitem)] fn pick(self, _: int) -> str;
}
#[pyi] type Grid: Table {
  #[protocol(getitem)] fn at(self, key: (int, str)) -> Layer;
}
multi fn known(x: Layer) -> bool { true }
multi fn known(x: PyObject) -> bool { false }

pub fn live(stack: Stack, change: PyObject) -> (Layer, int, int, int) {
  let first = stack[0];
  change();
  assert(known(first));
  (first, first(1), stack[0](2), stack[-1].value)
}
pub fn order(receiver: PyObject, key: PyObject) -> Layer {
  (receiver()$Stack)[key()$int]
}
pub fn tuple_key(grid: Grid) -> int { grid[(2, "name")].value }
pub fn axes(s: Stack) -> PyObject { s[0, 1] }
pub fn sliced(s: Stack) -> PyObject { s[..] }
pub fn put(s: Stack) { s["append"] = "different setter"; }
pub fn get(s: Stack, i: int) -> Layer { s[i] }
pub fn plain(t: Table) -> str { t[0].upper() }
pub fn dot(s: Stack) -> PyObject { s.at(0) }
pub fn recover(s: Stack, later: PyObject) -> bool {
  PyObject::attempt(() => s[0](later()$int)).is_err()
}
"#;

#[test]
fn view_and_class_item_reads_preserve_python_order_and_identity() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nshapes={path='shapes'}",
  );
  write(root, "shapes/Goo.toml", "[package]\nname='shapes'");
  write(root, "shapes/src/layers.goo", VIEW);
  write(root, "src/main.goo", CLIENT);
  write(root, "items.py", include_str!("../fixtures/item_api.py"));
  write(
    root,
    "src/other.goo",
    "use python::items::Table; pub fn discovered(t: Table) -> int { t[0] + 1n }",
  );
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/python_items.py"),
    );
  }
}

#[test]
fn inferred_items_follow_overloads_and_keep_nested_updates_live() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "boxes.pyi",
    r#"
from typing import Self, overload

class Base:
  @overload
  def __getitem__(self, key: int, /) -> Self: ...
  @overload
  def __getitem__(self, key: str, /) -> str: ...

class Child(Base):
  pass

class Optional:
  def __getitem__(self, key: str, /) -> Child | None: ...

class Rows:
  def __getitem__(self, key: int) -> list[int]: ...

class Pairs:
  def __getitem__(self, key: int) -> tuple[Child, int]: ...
"#,
  );
  write(
    root,
    "boxes.py",
    r#"
class Child:
  tag = "here"

  def __getitem__(self, key):
    if isinstance(key, str):
      return key
    return self

class Optional(dict):
  pass

class Rows(list):
  pass

class Pairs(list):
  pass
"#,
  );
  let source = r#"
use python::boxes::{Child, Optional, Rows, Pairs};
use python::PyObject;
#[pyi] type Marked: Child { tag: str; }
#[pyi] impl Child {
  fn __getitem__(self, _: str) -> PyObject;
}

// A list preserves the inferred item type for this assertion.
multi fn inferred(_: [Marked]) -> int { 1n }
multi fn inferred(_: [Child]) -> int { 2n }
multi fn inferred(_: [PyObject]) -> int { 3n }

pub fn read(x: Marked, plain: Child, unknown: PyObject) -> (str, str) {
  assert(inferred([x[0]]) == 1n && inferred([plain[0]]) == 2n);
  assert(inferred([x[unknown]]) == 3n);
  assert(inferred([x.__getitem__("hello")]) == 3n);
  (x[1].tag.upper(), plain["goo"].upper())
}

pub fn update(rows: Rows, index: i32) -> PyObject {
  rows[index][0] = 42;
  rows[index]
}

pub fn maybe(box: Optional) -> Child | None { box["value"] }

pub fn pair(xs: Pairs) -> int {
  let (child, n) = xs[0];
  inferred([child]) + n
}
"#;
  write(root, "client.goo", source);
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
from pathlib import Path
import sys
sys.path.insert(0, str(Path.cwd()))
import client
from boxes import Child, Optional, Rows, Pairs
x = Child()
assert client.read(x, x, 3) == ("HERE", "GOO")
assert client.read(x, x, "name") == ("HERE", "GOO")
row = [0]
assert client.update(Rows([row]), 0) is row and row == [42]
assert client.maybe(Optional(value=x)) is x
assert client.maybe(Optional(value=None)) is None
assert client.pair(Pairs([(x, 5)])) == 7
for bad in [lambda: client.maybe(Optional(value=False)), lambda: client.pair(Pairs([(0, 5)]))]:
  try:
    bad()
  except TypeError:
    pass
  else:
    raise AssertionError("expected a bad Python item")
"#,
    );
  }
  for (expr, message) in [
    ("rows[false]", "expected int, found bool"),
    (
      "let value: str = rows[0]",
      "expected str, found PyList<int>",
    ),
    (
      "let value: str = pairs[0]",
      "expected str, found (boxes.Child, int)",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!("{source}\nfn bad(rows: Rows, pairs: Pairs) {{ {expr}; }}"),
    );
    fails(root, &["check", "bad.goo"], message);
    if expr == "rows[false]" {
      fails(root, &["check", "bad.goo"], "boxes.pyi");
    }
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_transformer_stack_preserves_replacement_and_autograd() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let installed = torch_type_path();
  for discover in [false, true] {
    let paths = if discover { vec![&installed] } else { vec![] };
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname='client'\n[python]\ntype_paths={paths:?}"),
    );
    let fields = if discover {
      let (_, guide) = include_str!("../../docs/python.md")
        .split_once("## Read Python items by key")
        .unwrap();
      write(root, "src/main.goo", rfc_sample(guide, "rust"));
      for host in hosts() {
        let target = if host == "extension" { "native" } else { host };
        assert_eq!(success(root, &["run", "-t", target, "."]), "64\n");
      }
      ""
    } else {
      r#"
#[pyi] impl TransformerEncoderLayer { self_attn: MultiheadAttention; linear1: Linear; }
#[pyi] impl MultiheadAttention { out_proj: Linear; }
#[pyi] impl Linear { weight: Tensor; }
"#
    };
    write(
      root,
      "src/main.goo",
      &format!(
        r#"
use python::torch::nn::{{TransformerEncoder, TransformerEncoderLayer, ModuleList, MultiheadAttention, Linear}};
use python::torch::Tensor;
use python::PyObject;

#[pyi] type Encoder: TransformerEncoder {{ layers: Blocks; }}
#[pyi] type Blocks: ModuleList {{
  #[protocol(getitem)]
  fn at(self, _: int) -> TransformerEncoderLayer;
}}

#[pyi] impl TransformerEncoderLayer {{
  #[protocol(call)] fn run(self, _: Tensor) -> Tensor;
}}
{fields}
multi fn inferred(_: [PyObject]) -> i32 {{ 0 }}
multi fn inferred(_: [Tensor]) -> i32 {{ 1 }}
multi fn inferred(_: [TransformerEncoderLayer]) -> i32 {{ 2 }}

pub fn probe(model: Encoder, index: int, x: Tensor) -> (Tensor, Tensor, Tensor) {{
  let block = model.layers[index];
  let attention = model.layers[index].self_attn.out_proj.weight;
  let projection = block.linear1.weight;
  let output = block(x);
  assert(inferred([block]) == 2 && inferred([attention]) == 1);
  assert(inferred([projection]) == 1 && inferred([output]) == 1);
  (attention, projection, output)
}}

pub fn replace(model: Encoder, block: TransformerEncoderLayer) -> TransformerEncoderLayer {{
  let saved = model.layers[0];
  model.layers[0] = block;
  saved
}}
"#
      ),
    );
    let check = check_without_python(root);
    assert!(
      check.status.success(),
      "{}",
      String::from_utf8_lossy(&check.stderr)
    );
    for host in hosts() {
      run_python_client(
        root,
        host,
        "client",
        ".",
        include_str!("../fixtures/torch_items.py"),
      );
    }
  }
}
