use super::*;

const GUIDE: &str = include_str!("../../rfcs/0270-python-iterator-items.md");

#[test]
fn typed_iteration_guide_checks_each_item_on_demand() {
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
  write(root, "bad.goo", &program.replace("-> Numbers", "-> int"));
  fails(root, &["check", "bad.goo"], "must return `Iterator<T>`");
}

const VIEWS: &str = r#"
use python::iterator_api::{Table, Entry};
use python::typing::Iterator as Stream;

#[pyi] pub type Entries: Table {
  #[protocol(iter)] fn produce(self) -> Stream<Row>;
}
#[pyi] pub type Row: Entry { value: int; }
"#;

const CLIENT: &str = r#"
use views::{Entries as Items, Row};
use python::iterator_api::{Table, Child, Entry};
use python::{iterator_api as api, PyObject};
use python::collections::abc::Iterator;

type Stream<T> = Iterator<T>;
type Numbers = Stream<int>;

#[pyi] impl Table {
  #[protocol(iter)] fn rows(self) -> Numbers;
}
#[pyi] type Label: Child { label: str; }

// A list preserves the inferred item type for this assertion.
multi fn inferred(_: [Label]) -> int { 1n }
multi fn inferred(_: [Row]) -> int { 2n }
multi fn inferred(_: [Entry]) -> int { 3n }
multi fn inferred(_: [PyObject]) -> int { 4n }

pub fn first(make: PyObject, visit: PyObject) -> Row | None {
  for row in make()$Items {
    assert(inferred([row]) == 2n);
    visit(row);
    return row;
  }
  None
}
pub fn positive(t: Items, guard: PyObject) -> [int] {
  [row.value for row in t if bool(guard(row))]
}
pub fn total(t: Table) -> int { sum([n for n in t]) }
pub fn untyped(t: PyObject) -> [int] { [inferred([row]) for row in t] }
pub fn inherited(child: Label) -> [str] {
  [x.label.upper() for x in child if inferred([x]) == 1n]
}
pub fn generated(data: PyObject) -> [(str, Entry)] {
  [(key.upper(), value) for (key, value) in api::pairs(data) if inferred([value]) == 3n]
}
pub fn numbers() -> [int] { [n + 1n for n in api::numbers(3)] }
pub fn add_one(ns: Numbers) -> [int] { [n + 1n for n in ns] }
pub fn saved(ns: Numbers) -> [PyObject] {
  [PyObject::callback(() => n + 1n) for n in ns]
}
pub fn keep(ns: Numbers) -> Numbers { api::echo(ns) }
pub fn maybe(ns: Numbers | None) -> Numbers | None { ns }
pub fn nested(streams: Iterator<Numbers>) -> [int] {
  [n for stream in streams for n in stream if n > 0n]
}
pub fn skip(ns: Numbers, visit: PyObject) {
  for n in ns {
    if n == 0n { continue; }
    visit(n);
    break;
  }
}
pub fn optional(stream: Iterator<int | None>) -> [int | None] {
  [n for n in stream]
}
pub fn wrong() -> PyObject { api::wrong() }
pub fn dynamic(xs: PyObject) -> [int] {
  [inferred([x]) for x in api::uncertain(xs)]
}
pub fn update(row: PyObject) -> PyObject {
  for xs in api::rows(row) {
    xs[0] = 77;
    return xs;
  }
  row
}
pub fn missing(t: Items) -> PyObject { t.produce() }
pub fn through_adapter(values: Numbers) -> [int] {
  [n + 1n for n in Source { values }]
}

struct Source { values: Numbers }
impl Source {
  #[protocol(iter)] fn send(self) -> Numbers { self.values }
}
"#;

const DISCOVERED: &str = r#"
use python::iterator_api::Table;
#[pyi] impl Table {
  fn __iter__(self) -> int;
}

pub fn names(table: Table) -> [(str, int)] {
  [(name.upper(), table[name].value) for name in table]
}
"#;

#[test]
fn live_iterators_obey_views_local_declarations_and_annotations() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nviews={path='views'}",
  );
  write(root, "views/Goo.toml", "[package]\nname='views'");
  write(root, "views/src/streams.goo", VIEWS);
  write(root, "src/main.goo", CLIENT);
  write(root, "src/other.goo", DISCOVERED);
  write(
    root,
    "iterator_api.py",
    include_str!("../fixtures/iterator_api.py"),
  );
  let result = check_without_python(root);
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/python_iterators.py"),
    );
  }
}

const PARAMETERS: &str = r#"
use python::PyObject;

multi fn inferred(_: [Parameter]) -> bool { true }
multi fn inferred(_: [TransformerEncoderLayer]) -> bool { true }
multi fn inferred(_: [Tensor]) -> bool { true }
multi fn inferred(_: [PyObject]) -> bool { false }

pub fn numbered(model: Encoder) -> [(int, TransformerEncoderLayer)] {
  [(i, layer) for (i, layer) in py::enumerate(model.layers) if inferred([layer])]
}
pub fn checked(model: Encoder, gradients: Iterable<Tensor>) -> [bool] {
  [inferred([p]) && inferred([g]) for ((_, p), g) in py::zip(model.named_parameters(), gradients)]
}

pub fn first(model: Encoder) -> TransformerEncoderLayer | None {
  for block in model.layers {
    assert(inferred([block]));
    return block;
  }
  None
}

pub fn named(model: Encoder) -> [(str, Parameter)] {
  [(name, p) for (name, p) in model.named_parameters() if inferred([p])]
}

pub fn parameters(model: Encoder) -> [Parameter] {
  [p for p in model.parameters() if inferred([p])]
}
"#;

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_encoder_loop_and_named_parameters_preserve_autograd() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("### Keep Python iterator items typed")
    .unwrap();
  let encoder = rfc_sample(guide, "rust");
  let (_, pairs) = guide
    .split_once("### Pair named parameters with gradients")
    .unwrap();
  let gradients = rfc_sample(pairs, "rust");
  let installed = torch_type_path();
  for discover in [false, true] {
    let paths = if discover { vec![&installed] } else { vec![] };
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname='client'\n[python]\ntype_paths={paths:?}"),
    );
    let (source, script) = if discover {
      (format!("{encoder}{gradients}"), rfc_sample(pairs, "python"))
    } else {
      (encoder.to_owned(), "")
    };
    write(root, "src/main.goo", &source);
    for host in hosts() {
      run_python_client(
        root,
        host,
        "blocks",
        ".",
        &format!(
          "import sys\nsys.path.insert(0, '.')\n{}\n{script}",
          rfc_sample(guide, "python")
        ),
      );
    }
    let declared = if discover {
      ""
    } else {
      r#"
#[pyi] impl TransformerEncoder {
  fn named_parameters(self) -> Iterator<(str, Parameter)>;
  fn parameters(self) -> Iterator<Parameter>;
}
"#
    };
    write(
      root,
      "src/main.goo",
      &format!("{encoder}{gradients}{PARAMETERS}{declared}"),
    );
    let result = check_without_python(root);
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    for host in hosts() {
      run_python_client(
        root,
        host,
        "client",
        ".",
        include_str!("../fixtures/torch_iterators.py"),
      );
    }
  }
}

#[test]
fn reject_bad_iter_signatures_and_unsupported_items() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (decl, diagnostic) in [
    (
      "fn rows(self, _: int) -> Iterator<int>;",
      "takes only `self`",
    ),
    (
      "fn rows(self, n: int = ...) -> Iterator<int>;",
      "takes only `self`",
    ),
    ("fn rows(self) -> int;", "must return `Iterator<T>`"),
    ("fn rows(self) -> Iterator;", "must return `Iterator<T>`"),
    (
      "fn rows(self) -> Iterator<int, int>;",
      "expects 1 type arguments",
    ),
    (
      "fn rows(self) -> Iterator<[int]>;",
      "unsupported Python iterator item",
    ),
    (
      "fn rows(self) -> Iterator<(str, bytearray)>;",
      "unsupported Python iterator item",
    ),
    (
      "fn rows(self) -> Iterator<int>; #[protocol(iter)] fn more(self) -> Iterator<int>;",
      "duplicate Python signature",
    ),
  ] {
    for owner in ["impl Table", "type View: Table"] {
      write(
        root,
        "bad.goo",
        &format!(
          "use python::api::Table; use python::collections::abc::Iterator; #[pyi] {owner} {{ #[protocol(iter)] {decl} }}"
        ),
      );
      fails(root, &["check", "bad.goo"], diagnostic);
    }
  }
  for (source, diagnostic) in [
    (
      "fn bad<T>(rows: Iterator<T>) {}",
      "unsupported Python iterator item",
    ),
    (
      "type Stream<T> = Iterator<T>; fn bad(rows: Stream<[int]>) {}",
      "unsupported Python iterator item",
    ),
    (
      "type Bad = Iterator<Iterator<int> | Iterator<str>>;",
      "unsupported Python iterator item",
    ),
    (
      "fn bad(xs: Iterator<int>) { for x in xs { let name: str = x; } }",
      "expected str, found int",
    ),
    (
      "fn bad(xs: Iterator<int>) -> Iterator<str> { xs }",
      "expected collections.abc.Iterator<str>",
    ),
    (
      "fn bad(xs: Iterator<int>) { let n = len(xs); }",
      "expected a sequence",
    ),
    (
      "use python::missing::Iterator as Other; type Bad = Other<str>;",
      "expects 0 type arguments",
    ),
    (
      "use python::api::Table; #[pyi] impl Table { fn read(self) -> Iterator<int> | Iterator<str>; }",
      "unsupported Python signature result",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!("use python::typing::Iterator; {source}"),
    );
    fails(root, &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn inferred_iterator_items_use_stubs_and_leave_unknown_cases_dynamic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "streams.pyi",
    r#"
from typing import Iterator, Iterable, overload
from collections.abc import Iterator as Cursor

class Names:
  def __iter__(self) -> Cursor[str]: ...
  def __getitem__(self, key: str) -> int: ...

class Positions:
  def __getitem__(self, key: int) -> int: ...

class Missing:
  def __iter__(self) -> Iterator[DoesNotExist]: ...

class Old:
  def __iter__(self) -> Iterable[bool]: ...

class Uncertain:
  @overload
  def __iter__(self) -> Iterator[str]: ...
  @overload
  def __iter__(self) -> Iterator[bool]: ...

class Box:
  values: Iterator[int]

def numbers() -> Iterator[int]: ...
def maybe() -> Iterator[int] | None: ...
"#,
  );
  write(
    root,
    "streams.py",
    r#"
class Names(dict):
  pass

class Positions:
  def __getitem__(self, key):
    if key >= 2:
      raise IndexError
    return key + 10

class Missing(list):
  pass

class Old(list):
  pass

class Uncertain(list):
  pass

class Box:
  def __init__(self, values):
    self.values = values

def numbers() -> str:
  return iter([4, 9])

def maybe():
  return numbers()
"#,
  );
  let program = r#"
use python::{streams, PyObject};
use python::streams::{Box, Names, Positions, Missing, Old, Uncertain};
use python::collections::abc::Iterator;
#[pyi] type Numbers: Positions {
  #[protocol(iter)] fn generate(self) -> Iterator<int>;
}
multi fn inferred(_: [int]) -> int { 1n }
multi fn inferred(_: [str]) -> int { 2n }
multi fn inferred(_: [bool]) -> int { 3n }
multi fn inferred(_: [PyObject]) -> int { 4n }

pub fn probe(names: Names, a: Positions, b: Missing, c: Old, d: Uncertain, data: Box) -> [int] {
  let ns = streams::maybe();
  if ns is None { return []; };
  [inferred([x]) for x in names] + [inferred([names[x]]) for x in names] +
    [inferred([x]) for x in a] + [inferred([x]) for x in b] + [inferred([x]) for x in c] +
    [inferred([x]) for x in d] + [n + 1n for n in data.values] +
    [n + 2n for n in streams::numbers()] + [n for n in ns]
}

pub fn fallback(xs: Numbers) -> [int] {
  [x + 1n for x in xs]
}
"#;
  write(root, "client.goo", program);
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
from streams import Names, Positions, Missing, Old, Uncertain, Box

data = Box(iter([5]))
result = client.probe(Names(a=1), Positions(), Missing([0]), Old([False]), Uncertain(["a"]), data)
assert result == [2, 1, 4, 4, 4, 4, 4, 6, 6, 11, 4, 9], result
assert client.fallback(Positions()) == [11, 12]
"#,
    );
  }
}

#[test]
fn forwarding_does_not_resolve_item_classes_or_consume_items() {
  let source = r#"
use python::PyObject;
use python::collections::abc::Iterator;
use python::types as api;

// Only the module was explicitly imported. A loop would need this class.
type Hidden = api::MissingItem;

pub fn keep(xs: Iterator<Hidden>) -> Iterator<Hidden> { xs }
pub fn store(xs: Iterator<Hidden>) -> PyObject {
  PyObject::callback(() => xs)
}
pub fn first(xs: PyObject) -> int {
  for n in xs$Iterator<int> { return n + 1n; }
  -1n
}
pub fn consume() -> PyObject {
  PyObject::callback((xs: Iterator<int>) => [n + 1n for n in xs])
}
pub fn plain(xs: Iterator<int>) -> Iterator { xs }
"#;
  let client = r#"
import sys
sys.path.insert(0, ".")
import relay

source = iter([2, 4, 8])
assert relay.keep(source) is source
assert relay.store(source)() is source
assert relay.plain(source) is source
assert relay.first(source) == 3
assert relay.consume()(source) == [5, 9]
assert relay.first(source) == -1
for xs in [[1, 2], iter([False])]:
  try:
    relay.consume()(xs)
  except TypeError:
    pass
  else:
    raise AssertionError("incorrect callback argument or item")
"#;
  for host in hosts() {
    python_client(host, "relay", source, client);
  }
}
