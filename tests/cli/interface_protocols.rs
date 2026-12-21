use super::*;

const PROTOCOLS: &str = include_str!("../../rfcs/0293-interface-protocols.md");

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_datasets_share_a_goo_algorithm_and_preserve_gradients() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let guide = include_str!("../../docs/python.md")
    .split_once("## Share a dataset algorithm with Goo")
    .unwrap()
    .1;
  write(root, "client.goo", rfc_sample(guide, "rust"));
  let script = format!(
    r#"
import sys
sys.path.insert(0, ".")
{}
data.items[0] = y
assert client.read(data)[0] is y
data.items[-1] = object()
try:
  client.read(data)
except TypeError:
  pass
else:
  raise AssertionError("expected the second read to check its Tensor")
assert data.reads == [0, 2] * 3
"#,
    rfc_sample(guide, "python")
  );
  for host in python_types::hosts() {
    run_python_client(root, host, "client", "client.goo", &script);
  }
}

#[test]
fn sequence_guide_uses_ordinary_library_code() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let main = rfc_sample(PROTOCOLS, "rust");
  write(root, "last.goo", main);
  portable(root, "last.goo", rfc_sample(PROTOCOLS, "text"));
  let wrapper = rfc_sample(PROTOCOLS.split_once("Python caller").unwrap().1, "rust");
  write(root, "client.goo", &format!("{main}\n{wrapper}"));
  for host in python_types::hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
import sys
sys.path.insert(0, ".")
import client
assert client.last_number([object(), 9]) == 9
"#,
    );
  }
  let library = rfc_sample(
    PROTOCOLS.split_once("standard library declares").unwrap().1,
    "rust",
  );
  assert!(include_str!("../../std/src/collections.goo").contains(library));
  write(
    root,
    "last.goo",
    &main.replace("use std::collections::Sequence;", library),
  );
  portable(root, "last.goo", rfc_sample(PROTOCOLS, "text"));
}

#[test]
fn aliases_project_between_bounds_and_collection_interfaces() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "collections.goo",
    include_str!("../fixtures/interface_collections.goo"),
  );
  portable(
    root,
    "collections.goo",
    r#"(5, 8) (2, 4) ("a", "禾")
(65, 90) (1, 7)
(99, 65) 100 (99, 100)
a b ("a", "b")
a b a b
4 2 2 2
last 90
source
key
20
"#,
  );
}

#[test]
fn live_reads_respect_python_special_method_lookup_and_identity() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "datasets.py",
    r#"
class Batch:
  def __len__(self) -> int:
    return 2

  def __getitem__(self, index: int) -> int:
    return index + 7
"#,
  );
  write(
    root,
    "client.goo",
    include_str!("../fixtures/interface_sequences.goo"),
  );
  for host in python_types::hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      include_str!("../fixtures/interface_sequences.py"),
    );
  }
}

#[test]
fn protocol_declarations_are_unambiguous() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for (members, error) in [
    (
      "#[protocol(len)] fn size(self) -> bool;",
      "interface protocol `len` requires",
    ),
    (
      "#[protocol(len)] fn length(self, n: i32) -> int;",
      "interface protocol `len` requires",
    ),
    (
      "#[protocol(getitem)] fn pick(self) -> i32;",
      "interface protocol `getitem` requires",
    ),
    (
      "#[protocol(getitem)] fn pick(self, i: i32, j: i32) -> i32;",
      "interface protocol `getitem` requires",
    ),
    (
      "#[protocol(enter)] fn begin(self);",
      "unsupported interface protocol `enter`",
    ),
    (
      "#[protocol(len)] fn size(self) -> int; #[protocol(len)] fn count(self) -> i32;",
      "duplicate interface protocol `len`",
    ),
    (
      "fn len(self); #[protocol(len)] fn size(self) -> int;",
      "conflicts with an interface method",
    ),
    (
      "#[protocol(getitem)] fn pick(self, k: str); fn getitem(self);",
      "conflicts with an interface method",
    ),
    ("#[test] fn pick(self);", "only accepts `#[protocol]`"),
    ("#[trace] fn pick(self);", "only accepts `#[protocol]`"),
    (
      "#[protocol(len)] #[protocol(len)] fn size(self) -> i32;",
      "duplicate `#[protocol]`",
    ),
  ] {
    write(root, "bad.goo", &format!("interface Read {{ {members} }}"));
    fails(root, &["check", "bad.goo"], error);
  }
}

#[test]
fn only_checked_operations_supply_indexing() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let prefix = r#"
use std::collections::Sequence;
fn need(xs: Sequence<i32>) {}
struct A {}
impl A {
  fn len(self) -> i32 { 3 }
  fn getitem(self, i: i32) -> i32 { i }
}
interface Read {
  fn len(self) -> i32;
  fn getitem(self, i: i32) -> i32;
}
fn getitem(data: A, i: i32) -> i32 { i }
"#;
  for (case, error) in [
    (
      "fn f() { need(set([3])); }",
      "set<i32> does not satisfy std::collections::Sequence<i32>: missing receiver method `getitem`",
    ),
    (
      "fn f() { let items = (3, true); need(items); }",
      "missing receiver method `getitem`",
    ),
    ("fn f() { need([true]); }", "expected i32, found bool"),
    (
      r#"fn f() { let d = {"key": 3}; need(d); }"#,
      "found (str) => i32",
    ),
    (
      "fn f() { need(A {}); }",
      "missing receiver method `getitem`",
    ),
    (
      "fn f(x: Read) { need(x); }",
      "missing receiver method `getitem`",
    ),
    (
      "fn f<X: Read>(x: X) { need(x); }",
      "missing receiver method `getitem`",
    ),
    ("fn f(x: Read) -> i32 { x[0] }", "cannot index Read"),
    (
      "fn f<T: Sequence<i32>>(x: T) -> str { x[0] }",
      "expected str, found i32",
    ),
    (
      r#"fn f(x: Sequence<i32>) -> i32 { x["a"] }"#,
      "expected i32, found str",
    ),
    (
      "fn f(x: Sequence<i32>) -> i32 { x.at(index: 0) }",
      "positional arguments only",
    ),
    ("fn f(x: Sequence<i32>) { x[0..1]; }", "cannot slice"),
  ] {
    write(root, "bad.goo", &format!("{prefix}{case}"));
    fails(root, &["check", "bad.goo"], error);
  }
}

#[test]
fn expected_item_types_guide_fresh_literals_without_rewriting_existing_values() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = r#"
use std::collections::Sequence;
interface Counts {
  #[protocol(len)] fn size(self) -> int;
  #[protocol(getitem)] fn get(self, key: str) -> int;
}
fn count(x: Sequence<int>) -> i32 { x.len() }
fn main() {
  let empty: Sequence<int> = [];
  let numbers: Sequence<int> = [4, 5];
  let tuple: Sequence<int> = (2, 4);
  let more: Sequence<int> = [1 for n in [2, 3]];
  let none: Counts = {};
  let counts: Counts = {"a": 7};
  let table: Counts = {k: 5 for k in ["b"]};
  println(empty.len(), count([]), count([2, 3]), none.size());
  println(numbers[0] + tuple[1] + more[0] + counts["a"] + table.get("b"));
}
"#;
  write(root, "main.goo", source);
  portable(root, "main.goo", "0 0 2 0\n21\n");
  write(
    root,
    "bad.goo",
    &format!("{source}\nfn bad(items: [i32]) {{ count(items); }}"),
  );
  fails(root, &["check", "bad.goo"], "found (i32) => i32");
}

#[test]
fn imported_protocols_obey_receiver_visibility() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nlib={path='lib'}",
  );
  write(root, "lib/Goo.toml", "[package]\nname='lib'");
  let source = r#"
pub struct Batch {}
impl Batch {
  #[protocol(len)]
  pub fn count(self) -> i32 { 2 }

  #[protocol(getitem)]
  pub fn row(self, index: i32) -> i32 { index + 2 }
}
"#;
  write(root, "lib/src/data.goo", source);
  write(
    root,
    "src/main.goo",
    r#"
use std::collections::Sequence;
use lib::data::Batch;
fn last<T: Sequence<i32>>(x: T) -> i32 { x[x.len() - 1] }
fn main() { println(last(Batch {})); }
"#,
  );
  portable(root, ".", "3\n");
  for method in ["count", "row"] {
    let text = source.replace(&format!("pub fn {method}"), &format!("fn {method}"));
    write(root, "lib/src/data.goo", &text);
    fails(root, &["check", "."], "is private");
  }
}

#[test]
fn invalid_goo_keys_keep_the_receiver_error() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let prefix = r#"
interface Lookup<K> {
  #[protocol(getitem)] fn read(self, key: K) -> i32;
}
"#;
  for (case, error) in [
    (
      "let x: Lookup<int> = [23]; println(x[4294967296n]);",
      "OverflowError",
    ),
    ("let x: Lookup<i32> = [23]; println(x[-1]);", "IndexError"),
    (
      r#"let x: Lookup<str> = {"a": 4}; println(x["b"]);"#,
      "KeyError",
    ),
  ] {
    write(root, "bad.goo", &format!("{prefix}fn main() {{ {case} }}"));
    success(root, &["check", "bad.goo"]);
    fails(root, &["run", "-t", "python", "bad.goo"], error);
    fails(root, &["run", "-t", "wasm", "bad.goo"], "program failed");
    if goolang::native::check_host().is_ok() {
      fails(
        root,
        &["run", "-t", "native", "bad.goo"],
        "Goo runtime error",
      );
    }
  }
}

#[test]
fn known_python_signatures_constrain_keys_lengths_and_inference() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "typed.pyi",
    r#"
from typing import overload
class WrongKey:
  def __getitem__(self, index: str) -> int: ...
class WrongValue:
  def __getitem__(self, index: int) -> str: ...
class WrongLen:
  def __len__(self) -> str: ...
class ItemField:
  __getitem__: int
class LengthField:
  __len__: int
class WrongArity:
  def __len__(self, required: int) -> int: ...
class Overloaded:
  @overload
  def __getitem__(self, index: str) -> str: ...
  @overload
  def __getitem__(self, index: int) -> int: ...
class Strings:
  @overload
  def __getitem__(self, index: str) -> str: ...
  @overload
  def __getitem__(self, index: bytes) -> int: ...
class Valid:
  def __getitem__(self, index: int) -> int: ...
  def __len__(self) -> int: ...
class Derived(Valid): ...
"#,
  );
  let prefix = r#"
use std::collections::Sequence;
use python::typed;
fn need(x: Sequence<int>) {}
fn first<T>(x: Sequence<T>) -> T { x[0] }
"#;
  for (case, error) in [
    (
      "fn f(x: typed::WrongKey) { need(x); }",
      "expected str, found i32",
    ),
    (
      "fn f(x: typed::ItemField) { need(x); }",
      "cannot call Python attribute `__getitem__`",
    ),
    (
      "fn f(x: typed::LengthField) { need(x); }",
      "cannot call Python attribute `__len__`",
    ),
    (
      "fn f(x: typed::WrongValue) { need(x); }",
      "expected method `getitem` to return int, found str",
    ),
    (
      "fn f(x: typed::WrongLen) { need(x); }",
      "expected method `len` to return i32, found str",
    ),
    (
      "fn f(x: typed::WrongArity) { need(x); }",
      "missing argument `required`",
    ),
    (
      "fn f(x: typed::Strings) { need(x); }",
      "no compatible Python overload",
    ),
    (
      "fn f(x: typed::Overloaded) -> str { first(x) }",
      "expected method `getitem` to return str, found int",
    ),
    (
      "fn f(x) { let item = first(x); }",
      "cannot infer all type arguments of `first`",
    ),
  ] {
    write(root, "bad.goo", &format!("{prefix}{case}"));
    fails(root, &["check", "bad.goo"], error);
  }
  let source = r#"
use python::typed::WrongValue;

#[pyi] impl WrongValue {
  #[protocol(getitem)] fn value(self, n: i32) -> int;
}

fn f(a: typed::Derived, b: typed::Overloaded, c: WrongValue) {
  need(a);
  need(b);
  need(c);
  let x = first(a);
  let y = first(b);
  let z = first(c);
  println(x + y + z + 1n);
}
fn dynamic(x) -> int { first(x) }
"#;
  write(root, "main.goo", &format!("{prefix}{source}"));
  success(root, &["check", "main.goo"]);
}
