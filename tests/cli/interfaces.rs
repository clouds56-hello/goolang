use super::*;

#[path = "interface_protocols.rs"]
mod protocols;

const GUIDE: &str = include_str!("../../rfcs/0291-structural-interfaces.md");

fn portable(root: &Path, input: &str, expected: &str) {
  both(root, input, expected);
  if goolang::native::check_host().is_ok() {
    assert_eq!(success(root, &["run", "-t", "native", input]), expected);
  }
}

#[test]
fn interface_guide() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let example = rfc_sample(GUIDE, "rust");
  write(root, "model.goo", example);
  portable(root, "model.goo", rfc_sample(GUIDE, "text"));
  let wrong = rfc_sample(GUIDE.split_once("This model fails").unwrap().1, "rust");
  write(
    root,
    "bad.goo",
    &format!("{example}\n{wrong}\nfn bad() {{ twice(Wrong {{}}, 3); }}"),
  );
  fails(
    root,
    &["check", "bad.goo"],
    "Wrong does not satisfy Model<i32>",
  );
  let entry = rfc_sample(
    GUIDE.split_once("Use the same algorithm").unwrap().1,
    "rust",
  );
  write(root, "model.goo", &format!("{example}\n{entry}"));
  for target in python_types::hosts() {
    run_python_client(
      root,
      target,
      "model",
      "model.goo",
      r#"
import sys
sys.path.insert(0, ".")
import model

class Shift:
  def forward(self, n):
    return n + 2

assert model.run(Shift(), 3) == 7
"#,
    );
  }
}

#[test]
fn interface_values_keep_receivers_and_infer_arguments() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "main.goo", include_str!("../fixtures/interfaces.goo"));
  portable(
    root,
    "main.goo",
    "make 2\nmake 5\nshift 3 3 15\n9 7\n11\n6\nok\n14 true\n9 11\n",
  );
}

#[test]
fn structural_methods_cross_modules_and_preserve_visibility() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nlib={path='lib'}",
  );
  write(root, "lib/Goo.toml", "[package]\nname='lib'");
  write(
    root,
    "lib/src/read.goo",
    r#"
pub fn read<T>(source: Source<T>) -> T { source.read() }
pub use contract::Source;
"#,
  );
  write(
    root,
    "lib/src/contract.goo",
    "pub interface Source<T> { fn read(self) -> T; }",
  );
  let data = r#"
impl Encoder {
  pub fn read(self) -> str { "hello" }
}
pub struct Encoder {}
"#;
  write(root, "lib/src/data.goo", data);
  let main = r#"
fn main() {
  let value: Data<str> = Encoder {};
  println(value.read(), consume(Encoder {}), consume(value));
}
use lib::read::{Source as Data, read as consume};
use lib::data::Encoder;
"#;
  write(root, "src/main.goo", main);
  portable(root, ".", "hello hello hello\n");
  write(root, "lib/src/data.goo", &data.replace("pub fn", "fn"));
  fails(root, &["check", "."], "method `read` is private");
  write(root, "lib/src/data.goo", data);
  write(root, "src/main.goo", &main.replace("Source as Data, ", ""));
  fails(root, &["check", "."], "unknown type `Data`");
}

#[test]
fn structural_contracts_reject_unsupported_declarations_and_missing_operations() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for (source, error) in [
    ("interface Empty {}", "at least one method"),
    ("interface A { fn a(); }", "begin with `self`"),
    ("interface A { fn a(self: i32); }", "begin with `self`"),
    ("interface A { fn a(self, x); }", "expected `:`"),
    ("interface A { fn a(self, x: i32 = 0); }", "defaults"),
    ("interface A { fn a(self) {} }", "expected `;`"),
    (
      "interface A { fn a(self); fn a(self); }",
      "duplicate interface method",
    ),
    (
      "interface A { fn a(self, x: str, x: str); }",
      "duplicate parameter",
    ),
    (
      "interface A { fn a(self) -> Absent; }",
      "unknown type `Absent`",
    ),
    (
      "interface A<T> { fn a(self) -> T; } type Bad = A;",
      "expects 1 type arguments",
    ),
    (
      "interface A { fn a(self); } struct A {}",
      "duplicate package name",
    ),
    (
      "impl Reader { fn other(self) {} }",
      "must be a struct or enum",
    ),
    ("fn bad() { Reader {}; }", "unknown struct"),
    ("fn bad(v: Reader) { v.name; }", "no field `name`"),
    ("fn bad(v: Reader) { v.write(); }", "no field `write`"),
    ("fn bad(v: Reader) { v.read(0); }", "expected 0 arguments"),
    (
      "fn bad(v: Reader) { v.read::<i32>(); }",
      "positional arguments",
    ),
    (
      "fn bad(v: Reader) -> str { v.read() }",
      "expected str, found i32",
    ),
    (
      "fn bad(v: Reader) -> Item { v }",
      "expected Item, found Reader",
    ),
    (
      "struct Copy { n: i32 } fn bad(v: Copy) -> Item { v }",
      "expected Item, found Copy",
    ),
    (
      "fn read(i: Item) -> i32 { i.n } fn bad(v: Item) -> Reader { v }",
      "missing receiver method `read`",
    ),
    (
      "struct Box { read: () => i32 } fn bad(v: Box) -> Reader { v }",
      "missing receiver method `read`",
    ),
    (
      "impl Item { fn read() -> i32 { 1 } } fn bad(v: Item) -> Reader { v }",
      "missing receiver method `read`",
    ),
    (
      "impl Item { fn read(self, x: str) -> i32 { 0 } } fn bad(v: Item) -> Reader { v }",
      "expected method `read`",
    ),
    (
      "interface Both { fn read(self) -> i32; fn write(self); } fn bad(v: Reader) -> Both { v }",
      "missing receiver method `write`",
    ),
    (
      "fn bad(values: [Item]) -> [Reader] { values }",
      "expected [Reader], found [Item]",
    ),
    ("fn bad(v) { v$Reader; }", "unsupported Python type check"),
  ] {
    write(
      root,
      "bad.goo",
      &format!("interface Reader {{ fn read(self) -> i32; }} struct Item {{ n: i32 }}\n{source}"),
    );
    fails(root, &["check", "bad.goo"], error);
  }
}

#[test]
fn python_models_use_live_dispatch_and_keep_identity() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "models.py",
    r#"
class Known:
  def forward(self, n: int) -> int:
    return n + 1

class Inherited(Known):
  pass
"#,
  );
  write(
    root,
    "client.goo",
    include_str!("../fixtures/interface_models.goo"),
  );
  for host in python_types::hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      include_str!("../fixtures/interface_models.py"),
    );
  }
  success(
    root,
    &["build", "-t", "pyi", "client.goo", "-o", "client.pyi"],
  );
  let stub = fs::read_to_string(root.join("client.pyi")).unwrap();
  assert!(
    stub.contains("def run(") && !stub.contains("def twice("),
    "{stub}"
  );
  fails(
    root,
    &["check", "-t", "wasm", "client.goo"],
    "Python import",
  );
}

#[test]
fn known_python_signatures_constrain_structural_calls_before_execution() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "models.pyi",
    r#"
from typing import overload
class Good:
  def forward(self, value: int, n: int = ...) -> int: ...
class Child(Good): ...
class BadInput:
  def forward(self, value: str) -> int: ...
class BadOutput:
  def forward(self, value: int) -> str: ...
class Field:
  forward: int
class Named:
  def forward(self, *, value: int) -> int: ...
class Pair:
  def forward(self, a: int, b: int) -> int: ...
class NoInt:
  @overload
  def forward(self, a: str) -> int: ...
  @overload
  def forward(self, a: bytes) -> int: ...
class Either:
  @overload
  def forward(self, a: str) -> str: ...
  @overload
  def forward(self, a: int) -> int: ...
"#,
  );
  let prefix = r#"
use python::models;
interface Model<T> { fn forward(self, n: T) -> T; }
fn need(x: Model<int>) {}
"#;
  for (class, error) in [
    ("BadInput", "expected str, found int"),
    (
      "BadOutput",
      "expected method `forward` to return int, found str",
    ),
    ("Field", "cannot call Python attribute `forward`"),
    ("Named", "too many positional arguments"),
    ("Pair", "missing argument"),
    ("NoInt", "no compatible Python overload"),
  ] {
    write(
      root,
      "main.goo",
      &format!("{prefix}fn test(x: models::{class}) {{ need(x); }}"),
    );
    fails(root, &["check", "main.goo"], error);
  }
  write(
    root,
    "main.goo",
    &format!(
      r#"{prefix}
use python::models::BadOutput;
#[pyi] impl BadOutput {{ fn forward(self, value: int) -> int; }}
fn test(x: BadOutput, g: models::Good, child: models::Child, either: models::Either) {{
  need(x);
  need(g);
  need(child);
  need(either);
}}
fn inferred<T>(x: Model<T>) -> (T) => T {{ x.forward }}
fn take(g: models::Good) {{ let f = inferred(g); println(f(3n) + 1n); }}
"#
    ),
  );
  success(root, &["check", "main.goo"]);
  write(
    root,
    "main.goo",
    &format!(
      r#"{prefix}
fn read<T>(x: Model<T>) -> (T) => T {{ x.forward }}
fn test(x) -> () {{ let f = read(x); }}
"#
    ),
  );
  fails(
    root,
    &["check", "main.goo"],
    "cannot infer all type arguments of `read`",
  );
  write(
    root,
    "main.goo",
    &format!(
      r#"{prefix}
fn require<T>(x: Model<T>) {{}}
fn test(x) -> () {{ require(x); }}
"#
    ),
  );
  fails(
    root,
    &["check", "main.goo"],
    "cannot infer the interface arguments",
  );
}

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_models_keep_tensors_gradients_and_live_results() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let guide = include_str!("../../docs/python.md")
    .split_once("## Call a model through an interface")
    .unwrap()
    .1;
  write(root, "client.goo", rfc_sample(guide, "rust"));
  for host in python_types::hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      &format!(
        r#"
import sys
sys.path.insert(0, ".")
{}
net = torch.nn.Linear(2, 1, bias=False)
with torch.no_grad():
  net.weight.copy_(torch.tensor([[5., 7.]]))
out = client.run(net, x)
assert out.item() == 31
out.sum().backward()
assert x.grad.tolist() == [[5., 7.]]
assert net.weight.grad.tolist() == [[2., 3.]]
net.forward = lambda value: object()
try:
  client.run(net, x)
except TypeError as e:
  assert "Tensor" in str(e), e
else:
  raise AssertionError("wrong model output went unchecked")
"#,
        rfc_sample(guide, "python")
      ),
    );
  }
}

#[test]
fn public_interfaces_are_source_only_even_inside_recursive_records() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "views.goo",
    r#"
pub fn first(x: Graph) -> Graph { x }
pub fn second(x: Node) -> Node { x }
pub fn third(x: [Graph]) -> [Graph] { x }
pub fn read(x: Source) -> i32 { x.read() }
pub fn visible(x: i32) -> i32 { read(Item { x }) }

struct Item { x: i32 }
impl Item { fn read(self) -> i32 { self.x } }
struct Node { next: Graph, value: Source }
enum Graph { End, More(Node) }
interface Source { fn read(self) -> i32; }
"#,
  );
  success(
    root,
    &["build", "-t", "pyi", "views.goo", "-o", "views.pyi"],
  );
  let stub = fs::read_to_string(root.join("views.pyi")).unwrap();
  assert_eq!(stub.matches("def ").count(), 1, "{stub}");
  assert!(stub.contains("def visible("));
  success(root, &["build", "-t", "wasm", "views.goo"]);
}

#[test]
fn generic_bounds_preserve_the_selected_types_and_operations() {
  let root = tempdir().unwrap();
  let guide = include_str!("../../rfcs/0292-interface-bounds.md");
  write(root.path(), "evaluate.goo", rfc_sample(guide, "rust"));
  portable(root.path(), "evaluate.goo", rfc_sample(guide, "text"));
  write(
    root.path(),
    "callbacks.goo",
    include_str!("../fixtures/interface_bounds.goo"),
  );
  portable(
    root.path(),
    "callbacks.goo",
    concat!(
      "note=A tag=B A\nA B AAA\nB B A\n17 18\nA B B\nB [\"A\", \"B\"]\n",
      "(\"L\", \"A\") (\"L\", \"B\") (\"L\", \"B\")\n"
    ),
  );
}

#[test]
fn bounds_check_every_requirement_in_calls_and_references() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let prefix = r#"
interface Reader { fn read(self) -> i32; }
interface Named { fn read(self) -> i32; fn name(self) -> str; }
struct Item { value: i32 }
impl Item { fn read(self) -> i32 { self.value } }
fn require<T: Reader>(x: T) -> T { x }
"#;
  for (source, error) in [
    ("fn f<X: i32>(x: X) {}", "bound must be an interface"),
    ("fn f<X: Item>(x: X) {}", "bound must be an interface"),
    ("fn f<X: Missing>(x: X) {}", "unknown type `Missing`"),
    (
      "fn f<X: Reader>(x: X) { x.value; }",
      "no field `value` on X (bound by Reader)",
    ),
    ("fn f<X: Reader>(x: X) { x.write(); }", "no field `write`"),
    (
      "fn f<X: Reader>(x: X) -> X { Item { value: 3 } }",
      "found Item",
    ),
    (
      "fn f<X>(x: X) { require(x); }",
      "missing receiver method `read`",
    ),
    ("fn f() { require(3); }", "i32 does not satisfy Reader"),
    (
      "fn f() { let op = require::<str>; }",
      "str does not satisfy Reader",
    ),
    (
      "fn f() { let op: (bool) => bool = require; }",
      "bool does not satisfy Reader",
    ),
    (
      "fn f() { [1, 2].map(require); }",
      "i32 does not satisfy Reader",
    ),
    (
      "fn both<X: Reader>(a: X, b: X) {} fn f(x: Item) { both(x, 2); }",
      "expected Item, found i32",
    ),
    (
      "fn name(i: Item) -> str { \"no\" } fn named<T: Named>(v: T) {} fn f(x: Item) { named(x); }",
      "missing receiver method `name`",
    ),
    (
      "fn named<T: Named>(v: T) {} fn f<X: Reader>(x: X) { named(x); }",
      "missing receiver method `name`",
    ),
    (
      "multi fn f<T: Reader>(v: T) {} multi fn f<U: Named>(v: U) {}",
      "duplicate overload",
    ),
    (
      "interface A { fn run(self, a: B); } struct B {} impl B { fn run<X: A>(self, a: X) {} } fn f(b: B) { let _: A = b; }",
      "cyclic interface requirement",
    ),
    (
      "interface R<T> { fn run(self, x: T); } struct Cell<T> { x: T }
      impl<T> Cell<T> { fn run<U: R<Cell<U>>>(self, x: U) {} }
      fn use_it<T: R<Cell<T>>>(x: T) {} fn main() { use_it(Cell { x: 1 }); }",
      "interface requirements are nested too deeply",
    ),
  ] {
    write(root, "bad.goo", &format!("{prefix}\n{source}"));
    fails(root, &["check", "bad.goo"], error);
  }
}

#[test]
fn nested_generic_methods_share_each_distinct_requirement_at_a_call() {
  use goolang::ir::{Inst, Op};
  let mut source = String::from(
    r#"
interface Step<T> {
  fn left(self, other: T) -> i32;
  fn right(self, other: T) -> i32;
}
struct Level0 {}
impl Level0 {
  fn left(self, other: i32) -> i32 { other }
  fn right(self, other: i32) -> i32 { other }
}
"#,
  );
  let mut previous = String::from("i32");
  for n in 1..=10 {
    source.push_str(&format!(
      r#"
struct Level{n} {{}}
impl Level{n} {{
  fn left<T: Step<{previous}>>(self, other: T) -> i32 {{ {n} }}
  fn right<T: Step<{previous}>>(self, other: T) -> i32 {{ -{n} }}
}}
"#
    ));
    previous = format!("Level{}", n - 1);
  }
  source.push_str(
    r#"
fn run<S: Step<Level9>>(s: S) -> i32 { s.left(Level9 {}) }
fn main() { println(run(Level10 {})); }
"#,
  );
  let package = goolang::Package::single(&source);
  let program = package
    .check()
    .unwrap_or_else(|e| panic!("{}", package.render(&e)));
  let body = &program.functions[program.entry.unwrap()].body;
  let tables = body
    .iter()
    .filter(|i| matches!(i, Inst::Set(_, Op::Pack(fields)) if fields.len() == 2))
    .count();
  assert_eq!(tables, 11);
}

#[test]
fn bounds_follow_aliases_and_receiver_visibility_across_packages() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nlib={path='lib'}",
  );
  write(root, "lib/Goo.toml", "[package]\nname='lib'");
  write(
    root,
    "lib/src/contract.goo",
    r#"
pub fn keep<T: Named>(v: T) -> T { println(v.name()); v }
pub interface Named { fn name(self) -> str; }
"#,
  );
  let info = r#"
pub struct Info { n: i32 }
impl Info { pub fn name(self) -> str { "info" } }
"#;
  write(root, "lib/src/data.goo", info);
  write(
    root,
    "src/main.goo",
    r#"
fn main() { println(save(Record { n: 5 }).n); }
fn save<T: Display>(x: T) -> T { keep(x) }
type Display = Named;
use lib::contract::{Named, keep};
use lib::data::Info as Record;
"#,
  );
  portable(root, ".", "info\n5\n");
  write(root, "lib/src/data.goo", &info.replace("pub fn", "fn"));
  fails(root, &["check", "."], "method `name` is private");
}
