use super::*;

const GUIDE: &str = include_str!("../../rfcs/0266-named-python-views.md");

#[test]
fn two_views_of_one_python_class() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

const STUB: &str = r#"
from typing import Self, overload
class Parent:
  @property
  def current(self) -> Self: ...
  def through(self) -> Self | None: ...
  @overload
  def select(self, n: int) -> Self: ...
  @overload
  def select(self, n: str) -> Self: ...
class Box(Parent):
  def base(self) -> Box: ...
  label: bool
  def run(self) -> bool: ...
def accept(box: Box) -> bool: ...
def optional(box: Box | None) -> bool: ...
@overload
def describe(box: Box) -> str: ...
@overload
def describe(box: int) -> int: ...
"#;

const TYPES: &str = r#"
use python::api::Box;
#[pyi]
pub type Text: Base {
  label: str;
  run: Child;
  next: Self | None;
  fn update(self, value: str) -> Self;
  #[protocol(call)]
  fn apply(self, value: str) -> str;
}

#[pyi]
pub type Count: Box {
  label: int;
  fn run(self) -> int;
}

type Base = Box;
#[pyi]
type Child: Box {
  label: str;
  #[protocol(call)]
  fn apply(self, _: int) -> str;
}

pub fn save(x: Text) -> Text { x }
"#;

const CLIENT: &str = r#"
use types::{Text, Count as Tally, save};
use python::{api, PyObject};
use python::api::Box;

#[pyi]
impl Box {
  label: float;
  note: str;
  fn plain(self) -> Self;
}

// A list preserves the inferred item type for this assertion.
multi fn inferred(_: [PyObject]) -> str { "dynamic" }
multi fn inferred(_: [Box]) -> str { "box" }
multi fn inferred(_: [Text]) -> str { "text" }
multi fn inferred(_: [Tally]) -> str { "count" }
multi fn base_kind(x: PyObject) -> str { "dynamic" }
multi fn base_kind(x: Box) -> str { "box" }

fn generic<T>(x: T) -> T { x }
pub fn check(t: Text, n: Tally, raw: Box, obj: PyObject) -> str {
  assert(inferred([t]) == "text" && inferred([n]) == "count");
  assert(inferred([raw]) == "box" && inferred([obj]) == "dynamic");
  assert(base_kind(t) == "box" && base_kind(n) == "box");
  let base: Box = n;
  let untyped: PyObject = t;
  assert(base is n && untyped is t);
  assert(inferred([t.plain()]) == "box" && inferred([t.base()]) == "box");
  assert(inferred([t.select(1)]) == "text" && inferred([n.select("x")]) == "count");
  assert(inferred([raw.select(1)]) == "box");
  assert(api::accept(t) && api::optional(n) && api::optional(None));
  assert(api::describe(t).upper() == "TEXT");
  assert(t.note == "ok" && n.note == "ok");
  assert(raw.label == 1.5);
  assert(t.current.label.upper() == "GOO");
  assert(n.current.label + 1n == 5n);
  let maybe = t.through();
  if maybe is None { return "-"; }
  assert(inferred([maybe]) == "text");
  let newer = t.update(value: "GOO");
  assert(newer is t && newer("!") == "GOO!");
  assert(n.run() + 1n == 9n);
  generic(save(t)).run.label.upper()
}

pub fn attach(x: PyObject) -> Text { x$Text }
pub fn read(x: Text) -> str { x.label }
pub fn maybe(x: Text | None) -> Text | None { x }
pub fn follow(x: Text) -> Text | None { x.next }
pub fn items(xs: [Text]) -> [Text] { xs }
pub fn saved(x: Text, change: PyObject) -> (str, str) {
  let first = x.run;
  change();
  (first(1n), x.run(2n))
}
pub fn callback() -> PyObject { PyObject::named_callback(read) }
pub fn indirect(x: Text, f: PyObject) -> Text {
  let call = f$((Text) => Text);
  call(x)
}
pub fn recover(x: Text) -> bool { PyObject::attempt(() => x.run(5n)).is_ok() }
"#;

#[test]
fn live_members_and_self_follow_the_static_receiver() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'client'");
  write(root, "api.pyi", STUB);
  write(root, "api.py", include_str!("../fixtures/view_api.py"));
  write(root, "src/types.goo", TYPES);
  write(root, "src/main.goo", CLIENT);
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/python_views.py"),
    );
  }
}

#[test]
fn view_identity_survives_file_names_and_dependency_reexports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nhelper={path='lib'}",
  );
  write(
    root,
    "lib/Goo.toml",
    "[package]\nname='helper'\n[python]\ntype_paths=[]",
  );
  write(
    root,
    "lib/src/main.goo",
    "pub use layers::{Model as Foreign, source};",
  );
  write(
    root,
    "lib/src/layers.goo",
    r#"
use python::types::SimpleNamespace as Box;
pub fn source(x: Model) -> Alias { x }
type Alias = Model;
#[pyi] pub type Model: Box { label: str; peer: Self; }
"#,
  );
  for (file, ty) in [("left", "int"), ("right", "bool")] {
    write(
      root,
      &format!("src/{file}.goo"),
      &format!(
        r#"
#[pyi] type Model: Namespace {{ label: {ty}; }}
use python::types::SimpleNamespace as Namespace;
"#
      ),
    );
  }
  write(
    root,
    "src/main.goo",
    r#"
use left::Model as Number;
use right::Model as Flag;
use helper::{Foreign, source};
multi fn kind(x: Number) -> int { x.label }
multi fn kind(x: Flag) -> int { if x.label { 1n } else { 0n } }
multi fn kind(x: Foreign) -> int { if x.label == "a" { 2n } else { 3n } }
pub fn run(a: Number, b: Flag, c: Foreign) -> (int, str) {
  let other = source(c).peer;
  (kind(a) + kind(b) + kind(c), other.label.upper())
}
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
from pathlib import Path
from types import SimpleNamespace as Box
sys.path.insert(0, str(Path.cwd()))
import client
assert client.run(Box(label=4), Box(label=True), Box(label="a", peer=Box(label="go"))) == (7, "GO")
"#,
    );
  }
  write(root, "src/bad.goo", "fn hidden(x: Model) {}");
  fails(root, &["check"], "unknown type `Model`");
  write(
    root,
    "src/bad.goo",
    "use left::Model; fn bad(x: Model) -> str { x.label }",
  );
  fails(root, &["check"], "expected str, found int");
}

#[test]
fn view_contracts_do_not_leak_or_guess_discriminators() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let models = r#"
use python::types::SimpleNamespace as Box;
use python::PyObject;
#[pyi] type A: Box { value: int; fn step(self, x: int) -> Self; }
#[pyi] type B: Box { value: str; }
"#;
  for (source, error) in [
    (
      "#[pyi] type C: A { value: bool; }",
      "requires an imported Python class",
    ),
    (
      "#[pyi] type C: int { value: int; }",
      "requires an imported Python class",
    ),
    (
      "#[pyi] type C: PyObject { value: int; }",
      "requires an imported Python class",
    ),
    ("#[pyi] type C: Box {}", "needs at least one signature"),
    (
      "#[pyi] type C<T>: Box { value: T; }",
      "cannot declare type parameters",
    ),
    (
      "#[pyi] type C: Box { fn new() -> Self; }",
      "cannot declare a constructor",
    ),
    (
      "#[pyi] type C: Box { value: str; fn value(self); }",
      "duplicate Python signature",
    ),
    (
      "#[pyi] type C: Box { values: [str]; }",
      "unsupported Python attribute",
    ),
    (
      "#[pyi] impl A { other: int; }",
      "requires an imported Python class",
    ),
    (
      "#[pyi] type C: Box { #[protocol(call)] fn a(self); #[protocol(call)] fn b(self); }",
      "duplicate Python signature",
    ),
    (
      "#[pyi] type C: Box { child: A | B; }",
      "unsupported Python attribute type",
    ),
    ("fn wrong(x: B) -> A { x }", "expected A, found B"),
    (
      "fn base(x: Box) -> A { x }",
      "expected A, found types.SimpleNamespace",
    ),
    (
      "fn field(x: Box) -> int { x.value }",
      "expected int, found PyObject",
    ),
    (
      "fn call(x: A) { x.step(false); }",
      "expected int, found bool",
    ),
    (
      "fn wrong(x: PyObject) { x$(A | B); }",
      "unsupported Python type check",
    ),
    (
      "fn wrong(x: PyObject) { x$(Box | A); }",
      "unsupported Python type check",
    ),
    ("fn wrong(x: B) { A(); }", "unknown function `A`"),
  ] {
    write(root, "main.goo", &format!("{models}\n{source}"));
    fails(root, &["check", "main.goo"], error);
  }
  write(
    root,
    "main.goo",
    &format!(
      r#"{models}
fn narrow(x: A | B) -> str {{
  if x is A {{ return str(x.value + 2n); }}
  x.value.upper()
}}
fn recheck(x: A) -> B {{ x$B }}
fn widen(x: A) -> Box {{ x }}
fn from_object(x: PyObject) -> A {{ x }}
"#
    ),
  );
  success(root, &["check", "main.goo"]);
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_view_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let (_, doc) = include_str!("../../docs/python.md")
    .split_once("## Give a Python object a named view")
    .unwrap();
  write(root, "main.goo", rfc_sample(doc, "rust"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(success(root, &["run", "-t", target, "main.goo"]), "8192\n");
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_views_keep_live_weights_hooks_and_gradients() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let installed = torch_type_path();
  for discover in [false, true] {
    let paths = if discover { vec![&installed] } else { vec![] };
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname='client'\n[python]\ntype_paths = {paths:?}"),
    );
    let weight = if discover { "" } else { "weight: Tensor;" };
    let read = if discover {
      "assert(kind(words.eval()) == 1 && kind(values.to(x).eval()) == 2);
  let layer = words.eval().embedding;
  assert(inferred_tensor([layer.weight]) && inferred_tensor([values.eval().embedding.weight]));"
    } else {
      "let layer = words.embedding;"
    };
    write(
      root,
      "src/main.goo",
      &format!(
        r#"
use python::torch::nn::{{Module, Embedding, Linear}};
use python::torch::Tensor;
use python::PyObject;

#[pyi] type Tokens: Module {{ embedding: Embedding; }}
#[pyi] type Features: Module {{ embedding: Linear; }}

#[pyi] impl Embedding {{
  {weight}
  #[protocol(call)] fn lookup(self, _: Tensor) -> Tensor;
}}
#[pyi] impl Linear {{
  {weight}
  #[protocol(call)] fn project(self, _: Tensor) -> Tensor;
}}

multi fn kind(x: PyObject) -> i32 {{ 0 }}
multi fn kind(x: Tokens) -> i32 {{ 1 }}
multi fn kind(x: Features) -> i32 {{ 2 }}
multi fn inferred_tensor(_: [Tensor]) -> bool {{ true }}
multi fn inferred_tensor(_: [PyObject]) -> bool {{ false }}

pub fn pair(words: Tokens, values: Features, ids: Tensor, x: Tensor) -> (Tensor, Tensor, Tensor, Tensor) {{
  {read}
  let w = words.embedding.weight;
  let v = values.embedding.weight;
  assert(inferred_tensor([w]) && inferred_tensor([v]));
  let a = layer(ids);
  let b = values.embedding(x);
  assert(inferred_tensor([a]) && inferred_tensor([b]));
  (w, v, a, b)
}}
"#
      ),
    );
    // Discovery reads Python sources without launching an interpreter.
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
        include_str!("../fixtures/torch_views.py"),
      );
    }
  }
}
