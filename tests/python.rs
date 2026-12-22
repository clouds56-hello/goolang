use goolang::{Package, python};
#[path = "support/guides.rs"]
mod guides;
use std::{fs, process::Command};
use tempfile::tempdir;
mod support;
#[path = "support/training.rs"]
mod training;

fn compile(src: &str) -> Vec<u8> {
  let pkg = Package::single(src);
  let program = pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
  python::emit_for(&program, support::python_version().parse().unwrap()).unwrap()
}

#[test]
fn standalone_bytecode_and_sourceless_import() {
  let src = r#"
    fn main() {
      let label = "total 🌎";
      let delta = 2;
      let v = [1, 2, 3].map(x => square(x) + delta).sum();
      println(label, v, square(-3));
    }
    pub fn square(n: i32) -> i32 { n * n }
    pub fn len(n: i32) -> i32 { n - 1 }
    pub fn first(text: str) -> str { text[0] }
    fn private() -> i32 { 42 }
  "#;
  let temp = tempdir().unwrap();
  let data = compile(src);
  assert_eq!(data, compile(src), "bytecode should be reproducible");
  fs::write(temp.path().join("calc.pyc"), data).unwrap();
  let run = Command::new(python::interpreter())
    .current_dir(temp.path())
    .args(["-I", "-S", "calc.pyc"])
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  assert_eq!(String::from_utf8(run.stdout).unwrap(), "total 🌎 20 9\n");
  let import = Command::new(python::interpreter()).current_dir(temp.path()).args(["-I", "-S", "-c", r#"
import dis, importlib.util, marshal, types
data = open("calc.pyc", "rb").read()
assert data[:4] == importlib.util.MAGIC_NUMBER
assert data[4:8] == b'\x01\0\0\0'
code = marshal.loads(data[16:])
assert isinstance(code, types.CodeType)
def instructions(code):
  yield from dis.get_instructions(code)
  for nested in code.co_consts:
    if isinstance(nested, types.CodeType):
      yield from instructions(nested)
assert any(i.opname in ('BINARY_OP', 'BINARY_MULTIPLY') and i.argrepr in ('*', '') for i in instructions(code))
spec = importlib.util.spec_from_file_location('calc', 'calc.pyc')
calc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(calc)
assert not hasattr(calc, 'private')
assert calc.square(7) == 49
assert calc.square(65536) == 0
assert calc.len(10) == 9
assert calc.first('🐈!') == '🐈'
try:
  calc.square(True)
except TypeError:
  pass
else:
  raise AssertionError("expected host argument validation")
"#]).output().unwrap();
  assert!(
    import.status.success(),
    "{}",
    String::from_utf8_lossy(&import.stderr)
  );
  assert!(import.stdout.is_empty(), "import must not run main");
}

#[test]
fn direct_bytecode_runs_rfc_examples() {
  let temp = tempdir().unwrap();
  for (pkg, expected) in guides::packages() {
    let path = temp.path().join("test.pyc");
    let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    let version = support::python_version().parse().unwrap();
    fs::write(&path, python::emit_for(&program, version).unwrap()).unwrap();
    let output = Command::new(python::interpreter())
      .args(["-I", "-S"])
      .arg(path)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
  }
}

#[test]
fn binary_formats_have_versioned_magic_numbers() {
  use python::Version::*;
  let p = Package::single("pub fn answer() -> i32 { 42 }")
    .check()
    .unwrap();
  for (version, magic) in [(Py312, 3531_u16), (Py313, 3571), (Py314, 3627)] {
    let bytes = python::emit_for(&p, version).unwrap();
    assert_eq!(&bytes[..2], &magic.to_le_bytes());
    assert_eq!(&bytes[2..4], b"\r\n");
    assert_eq!(bytes, python::emit_for(&p, version).unwrap());
    if version == Py314 {
      assert_eq!(bytes, python::emit(&p).unwrap());
    }
  }
}

#[test]
fn public_constants_are_module_attributes() {
  let src = include_str!("../rfcs/0006-public-constants.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let temp = tempdir().unwrap();
  fs::write(temp.path().join("limits.pyc"), compile(src)).unwrap();
  fs::write(
    temp.path().join("constants.pyc"),
    compile("pub const abs: i32 = -42;"),
  )
  .unwrap();
  let run = Command::new(python::interpreter())
    .current_dir(temp.path())
    .args([
      "-S",
      "-c",
      r#"
import limits, constants
assert not hasattr(limits, "base")
assert limits.LIMIT == 42
assert limits.READY is True
assert limits.LABEL == "限度"
limits.LIMIT = 0
assert limits.remaining(10) == 32
assert constants.abs == -42
"#,
    ])
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  assert!(run.stdout.is_empty());
}

fn check_import(source: &str, script: &str) {
  check_bytecode_import(compile(source), script);
}

#[test]
fn optional_i32_runtime_preserves_the_python_boundary() {
  check_import(
    r#"
      pub fn add(x: i32, y: i32) -> i32 { x + y }
      pub fn flip(x: i32, y: i32) -> i32 { y + x }
      pub fn twice(x: i32, unused: i32) -> i32 { x + x }
      pub fn nested(x: i32, y: i32) -> i32 { add(x, y) + 1 }
      #[python(defaults)]
      pub fn step(x: i32, delta: i32 = 1) -> i32 { x + delta }
      pub fn dynamic(x, y) { x + y }
      pub fn wide(x: int, y: int) -> int { x + y }
      pub fn add_i32() -> i32 { 17 }
    "#,
    include_str!("fixtures/python_runtime.py"),
  );
}

#[test]
fn only_live_word_addition_links_the_optional_python_runtime() {
  let pkg = Package::single(
    r#"
      pub fn dynamic(x, y) { x + y }
      pub fn wide(x: int, y: int) -> int { x + y }
      pub fn text(x: str, y: str) -> str { x + y }
      fn dead(x: i32) -> i32 { x + 1 }
    "#,
  );
  let program = pkg.check().unwrap();
  for version in [
    python::Version::Py312,
    python::Version::Py313,
    python::Version::Py314,
  ] {
    let bytes = python::emit_for(&program, version).unwrap();
    let name = b"_goo_runtime";
    assert!(!bytes.windows(name.len()).any(|s| s == name));
  }
}

fn check_bytecode_import(data: Vec<u8>, script: &str) {
  let dir = tempdir().unwrap();
  fs::write(dir.path().join("fixture.pyc"), data).unwrap();
  let setup = r#"
import importlib.util
spec = importlib.util.spec_from_file_location("fixture", "fixture.pyc")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

def value_error_payload(fn, *args):
  try:
    fn(*args)
  except ValueError as error:
    assert type(error) is ValueError and len(error.args) == 1, error
    return error.args[0]
  raise AssertionError((fn, args, "expected ValueError"))
"#;
  let run = Command::new(python::interpreter())
    .current_dir(dir.path())
    .args(["-I", "-S", "-c", &format!("{setup}\n{script}")])
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  assert!(run.stdout.is_empty(), "import must not run main");
}

#[test]
fn byte_extrema_match_python_across_buffer_boundaries() {
  check_import(
    include_str!("fixtures/ordering.goo"),
    r#"
import random
rng = random.Random(161)
m.min = m.max = lambda value: 9000
for n in [*range(64), 255, 8191, 8192, 8193, 16384, 65537, 131077]:
  data = rng.randbytes(n)
  for start in range(4):
    window = data[start:len(data) - start]
    expected = (min(window, default=None), max(window, default=None))
    assert m.byte_bounds(window) == expected
    assert m.array_bounds(bytearray(window)) == expected
    view = memoryview(data)[start:len(data) - start]
    assert m.view_bounds(view) == expected
    assert m.view_bounds(view[::-1]) == expected
    view.release()
    try:
      m.view_bounds(view)
    except ValueError:
      pass
    else:
      raise AssertionError("released view was read")
"#,
  );
}

#[test]
fn json_documents_match_python_after_syntax_mutations() {
  check_import(
    r#"
    use std::json::{loads, dumps, JsonError};
    pub fn normalize(text: str) -> Result<str, JsonError> {
      dumps(loads(text)!)
    }
    "#,
    r#"
import json
import random
import sys
sys.set_int_max_str_digits(640)
large = "-" + "30219" * 860
assert m.normalize(large) == large
assert value_error_payload(m.normalize, large + "0").startswith("JsonError::")
rng = random.Random(160)
alphabet = ' \r\t\n{}[]:,"/\\+-.e01atnullf春🌍'
seeds = ['{"a":[-1.0e+2, null, true, "é"]}', r'"\ud83d\ude00\\end"', '0',
  '[12, 1.2, {"x": 0}, false]', 'null', '{"": {}, "b": []}']
for i in range(3000):
  original = rng.choice(seeds)
  begin = rng.randrange(len(original) + 1)
  end = rng.randrange(begin, len(original) + 1)
  extra = ''.join(rng.choice(alphabet) for _ in range(rng.randrange(4)))
  doc = original[:begin] + extra + original[end:]
  try:
    value = json.loads(doc)
    ref = json.dumps(value, ensure_ascii=False, separators=(',', ':'), allow_nan=False)
    ref.encode('utf-8')
  except ValueError:
    assert value_error_payload(m.normalize, doc).startswith("JsonError::"), doc
  else:
    normalized = m.normalize(doc)
    assert normalized == ref, (doc, normalized, ref)
"#,
  );
}

#[test]
fn files_close_on_failures_and_preserve_unrelated_python_exceptions() {
  check_import(
    r#"
    pub fn read(path: str, offset: int, count: i32) -> Result<bytes, i32> = host::read_file;
    pub fn write(path: str, data: bytes, append: bool) -> i32 = host::write_file;
    pub fn valid(data: bytes) -> bool { data.is_utf8() }
    "#,
    r#"
import os
import sys
import random
from unittest.mock import patch
path = "corpus"
assert m.write(path, b"abc", False) == 0
assert m.read(path, 1, -1) == b"bc"
assert value_error_payload(m.read, path, 1 << 200, 5) == 22
assert value_error_payload(m.read, path, 0, 1 << 28) == 22
assert value_error_payload(m.read, path + "\0x", 0, -1) == 22
assert m.write(path + "\0x", b"x", True) == 22
close = os.close
closed = []
def track(fd):
  close(fd)
  closed.append(fd)
def denied(*args):
  raise PermissionError(13, "denied")
def stop(*args):
  raise KeyboardInterrupt
def no_code(*args):
  raise OSError("missing code")
with patch.object(os, "close", track):
  try:
    raise ValueError("outer")
  except ValueError as outer:
    with patch.object(os, "read", denied):
      assert value_error_payload(m.read, path, 0, 3) == 13
    with patch.object(os, "write", no_code):
      assert m.write(path, b"x", True) == 5
    with patch.object(os, "read", lambda fd, n: b""):
      assert value_error_payload(m.read, path, 0, 3) == 5
    with patch.object(os, "write", lambda fd, data: 0):
      assert m.write(path, b"x", True) == 5
    with patch.object(os, "fstat", stop):
      try:
        m.read(path, 0, -1)
      except KeyboardInterrupt:
        pass
      else:
        raise AssertionError("interrupt was suppressed")
    assert sys.exception() is outer
  assert len(closed) == 5, closed
def fail_close(fd):
  close(fd)
  raise OSError(28, "no space")
with patch.object(os, "close", fail_close):
  assert m.write(path, b"", True) == 28
  assert value_error_payload(m.read, path, 0, 3) == 28
assert m.read(path, 0, -1) == b"abc"
rng = random.Random(27)
for i in range(8192):
  data = rng.randbytes(i % 48)
  try:
    data.decode("utf-8")
  except UnicodeDecodeError:
    assert not m.valid(data)
  else:
    assert m.valid(data)
  assert m.valid(data.decode("utf-8", "replace").encode())
"#,
  );
}

#[test]
fn process_inputs_in_an_imported_module() {
  check_import(
    r#"
    use std::env::{arg, args, var};
    fn main() { assert(false); }
    pub fn inputs() -> ([str], str) {
      assert(arg(0) == Option::None);
      (args(), var("GOO_TEST_INPUT").unwrap_or("absent"))
    }
    "#,
    r#"
import os
import sys
sys.argv = ["host", "--internal"]
spec.loader.exec_module(m)
os.environ["GOO_TEST_INPUT"] = "路径"
assert m.inputs() == ([], "路径")
os.environ["GOO_TEST_INPUT"] = ""
assert m.inputs() == ([], "")
del os.environ["GOO_TEST_INPUT"]
assert m.inputs() == ([], "absent")
"#,
  );
}

#[test]
fn lexical_paths_match_posix_components_and_edits() {
  check_import(
    r#"
    use std::path::Path;

    pub fn parse(s: str) -> (str, bool, [str], str, str, str, str, [str]) {
      let p = Path::new(s);
      (str(p), p.is_absolute(), p.parts(), str(p.parent()), p.name(),
        p.stem(), p.suffix(), p.suffixes())
    }
    fn edit(result: Option<Path>) -> str {
      if let Option::Some(path) = result { return str(path); }
      ""
    }
    pub fn combine(s: str, part: str) -> (str, str, str, str) {
      let p = Path::new(s);
      (str(p.join(part)), edit(p.relative_to(Path::new(part))),
        edit(p.with_name(part)), edit(p.with_suffix(part)))
    }
    "#,
    r#"
import sys
from itertools import product
from pathlib import PurePosixPath as Path

def edit(operation, part):
  try:
    return str(operation(part))
  except ValueError:
    return ""

anchors = ["", "/", "//", "////", "./", "../", "/data/", "//data//"]
parents = ["", "./", "a/", "a/../", "a/./b//", "语料/", r"c:\train/"]
names = ["", ".", "..", "...", "x", ".env", ".a.b", "x.jsonl.gz", "🐈", "a.", "a..", "..a"]
for anchor, parent, name in product(anchors, parents, names):
  text = anchor + parent + name
  p = Path(text)
  actual = m.parse(text)
  assert actual[:5] == (str(p), p.is_absolute(), list(p.parts), str(p.parent), p.name), text
  # The Goo rule for final dots and multiple leading dots follows 3.14.
  same_suffix = sys.version_info >= (3, 14) or not (p.name.endswith(".") or p.name.startswith(".."))
  if same_suffix:
    assert actual[5:] == (p.stem, p.suffix, p.suffixes), (text, actual)
  for part in ["", "data", "a", "..", ".pt", ".tar.gz", "a/b", "/data", "//data", "🚆"]:
    join, rel, new_name, suffix = m.combine(text, part)
    assert join == str(p / part) and rel == edit(p.relative_to, part), (text, part)
    assert new_name == edit(p.with_name, part), (text, part)
    if same_suffix:
      assert suffix == edit(p.with_suffix, part), (text, part)
"#,
  );
}

#[test]
fn primitive_exports_are_exact_native_python_values() {
  check_import(
    include_str!("fixtures/primitives.goo"),
    r#"
import math
for value, expected in (
  (m.BIG, 2**100 + 7),
  (m.NEG, -(2**100 + 7)),
  (m.PI, math.pi),
  (m.SAMPLE, 2-0.25j),
  (m.PAYLOAD, b"\xff\x00\xcf\x80"),
  (m.NOTHING, None),
  (m.square(-(2**5000)), 2**10000),
  (m.halfway(1.0, 2.0), 1.5),
  (m.scale(-2+3j, -4.5), 9-13.5j),
  (m.wrap(b"\xff\x00"), b"[\xff\x00]"),
  (m.absent(None), None),
  (m.identity(True), True),
  (m.text("世界"), "世界"),
):
  assert type(value) is type(expected)
  assert value == expected
for fn, args in (
  (m.square, [True]),
  (m.square, [3.0]),
  (m.halfway, [3, 1.0]),
  (m.scale, [3.0, 1.0]),
  (m.wrap, [bytearray(b"abc")]),
  (m.wrap, ["abc"]),
  (m.absent, [0]),
  (m.identity, [1]),
  (m.text, [b"abc"]),
):
  try:
    fn(*args)
  except TypeError:
    pass
  else:
    raise AssertionError(fn)
assert m.narrow(-2**31) == -2**31
try:
  m.narrow(m.BIG)
except OverflowError:
  pass
else:
  raise AssertionError("unchecked conversion")
"#,
  );
}

#[test]
fn native_collections_and_functional_updates() {
  check_import(
    include_str!("fixtures/collections.goo"),
    r#"
d = m.counts(23)
assert type(d) is dict and list(d) == [5, -7, 3]
assert m.select(d, 5) == "size23" and m.select(d, -7) == "minus"
original = {"a": 2**200}
updated = m.keep(original, "b", 2**100)
assert original == {"a": 2**200}
assert updated == {"a": 2**200, "b": 2**100}
s = {-1, 3, 5}
frozen = m.windows(s)
assert s == {-1, 3, 5}
assert type(frozen) is frozenset and frozen == frozenset({3, 5, 7})
assert type(m.thaw(frozen)) is set
assert m.sorted_keys({"Ω", "a", "蓝", "β"}) == ["a", "Ω", "β", "蓝"]
for fn, args in ((m.windows, [frozen]), (m.thaw, [s]), (m.lookup, [[3], 0])):
  try:
    fn(*args)
  except TypeError:
    pass
  else:
    raise AssertionError(fn)
try:
  m.lookup({1: 0}, 3)
except KeyError:
  pass
else:
  raise AssertionError("missing key")
"#,
  );
}

#[test]
fn native_ranges_byte_arrays_and_views_retain_storage() {
  check_import(
    include_str!("fixtures/sequences.goo"),
    r#"
import gc
r = m.numbers(8, -2, -2)
assert type(r) is range and r == range(8, -2, -2) and m.member(r, 6)
first = m.literal()
second = m.literal()
assert type(first) is bytearray and first == b"goo" and first is not second
first[0] = 71
assert second == m.literal() == b"goo"
label = m.label()
gc.collect()
assert type(label) is memoryview and label.tobytes() == b"bel"
assert type(label.obj) is bytearray and label.obj == b"labels"
a = bytearray(b"good")
v = m.window(a)
assert v.obj is a and not v.readonly
b = m.snapshot(v)
assert type(b) is bytes and b == b"oo"
patched = m.patch(a, 1, 65)
assert type(patched) is bytearray and patched == b"gAod" and a == b"good"
a[1] = 32
assert m.inspect(v, 0) == 32 and b == b"oo"
assert m.frozen(b).readonly
for fn, args in ((m.window, [b"abc"]), (m.snapshot, [a]), (m.member, [[1], 1])):
  try:
    fn(*args)
  except TypeError:
    pass
  else:
    raise AssertionError(fn)
"#,
  );
}

#[test]
fn native_text_and_buffer_methods_preserve_host_types_and_snapshots() {
  check_import(
    include_str!("fixtures/text.goo"),
    r#"
import gc
source = bytearray(b"ab\x00\xff\x00")
parts = m.fields(source)
assert type(parts) is list and all(type(p) is bytearray for p in parts)
assert parts == [b"ab", b"\xff", b""]
merged = m.merge(parts)
updated = m.update(source)
head = m.first(memoryview(source))
assert type(merged) is bytearray and merged == b"ab\xff\xff\xff"
assert type(updated) is bytearray and updated == "🐟".encode() + b"\x00\xff\x00"
assert type(head) is bytes and head == b"ab"
assert source == b"ab\x00\xff\x00"
parts[0][0] = 90
source[1] = 90
gc.collect()
assert source[:2] == b"aZ" and merged[:2] == b"ab" and head == b"ab"
labels = m.labels(4000)
assert type(labels) is list and labels == ["海🍐"] * 4000 + ["fin"]
assert m.concatenate(labels) == "海🍐-" * 4000 + "fin"
"#,
  );
}

#[test]
fn partition_results_remain_independent_when_host_views_are_released() {
  check_import(
    include_str!("fixtures/text.goo"),
    r#"
import gc
for raw in (b"", b"=tail", b"a=b=\xff\r\nX", b"missing", b"\x85\n\n\r", bytes(range(256))):
  for pattern in (b"=", b"\xff", b"\r\n", b"missing"):
    source, sep = bytearray(raw), bytearray(pattern)
    with m.view(source) as p, memoryview(sep) as q:
      first = m.separate(source, q)
      last = m.tail(p, sep)
      fields = m.right(source)
      lines = [m.lines(p, keep) for keep in (False, True)]
    source[:] = b"new"
    sep[:] = b"!"
    gc.collect()
    assert first == raw.partition(pattern) and last == raw.rpartition(pattern)
    assert type(first) is type(last) is tuple
    assert all(type(x) is bytearray for x in first)
    assert all(type(x) is bytes for x in last)
    assert type(fields) is list and fields == raw.rsplit(b"=", 1)
    assert all(type(x) is bytearray for x in fields)
    for keep, rows in enumerate(lines):
      assert rows == raw.splitlines(keep) and all(type(s) is bytes for s in rows)
rows = m.records(6000)
rows[0][1][0] = 42
gc.collect()
assert rows[0] == (b"name", b"*", b"pear")
assert rows[1:] == [(b"name", b"=", b"pear")] * 5999
"#,
  );
}

#[test]
fn native_line_checks_are_shared_and_only_linked_when_needed() {
  check_import(
    r#"
    fn unused(data: bytes) -> [bytes] { data.splitlines(true) }
    pub fn count_lines(s: str) -> i32 { s.splitlines().len() }
    pub fn first_line(s: str) -> str { s.splitlines(true)[0] }
    "#,
    r#"
import marshal, types
with open("fixture.pyc", "rb") as file:
  code = marshal.loads(file.read()[16:])
names = [c.co_name for c in code.co_consts if isinstance(c, types.CodeType)]
assert names.count("$check_text_lines") == 1 and "$check_binary_lines" not in names
assert m.first_line("a\r\nb") == "a\r\n"
assert m.count_lines("\r\n" * 1048575 + "end") == 1048576
for ending in "\n\r\v\f\x1c\x1d\x1e\x85\u2028\u2029":
  try:
    m.count_lines(ending * 1048576 + "end")
  except AssertionError as error:
    assert "split exceeds the field limit" in str(error)
  else:
    raise AssertionError(repr(ending))
"#,
  );
}

#[test]
fn imported_comprehensions_return_native_collections_and_stable_captures() {
  check_import(
    include_str!("fixtures/comprehensions.goo"),
    r#"
import gc
assert m.sparse(2000000) == [0, 500000, 1000000, 1500000]
labels = m.labels(16385)
assert type(labels) is list and labels == [f"slot{i}🍵" for i in range(16385)]
callbacks = m.callbacks(20000)
gc.collect()
for i in [0, 1, 7, 8191, 8192, 19999]:
  assert m.invoke(callbacks[i]) == i
grouped = m.grouped(11)
assert type(grouped) is dict and list(grouped.items()) == [(0, "9"), (1, "10"), (2, "8")]
frozen = m.residues(100)
assert type(frozen) is frozenset and frozen == frozenset(range(5))
badges = m.badges(4)
assert type(badges) is set and badges == {"badge1", "badge2", "badge3", "badge4"}
"#,
  );
}

#[test]
fn structured_helpers_preserve_public_signatures_and_layouts() {
  check_import(
    include_str!("fixtures/structured.goo"),
    r#"
ticket = m.issue(3)
assert ticket == (1, ("梨", 3))
assert m.same(ticket, m.issue(3)) is True
assert m.same(ticket, m.issue(0)) is False
assert m.same(ticket, m.issue(2)) is False
assert m.describe(ticket) == 'Reply::Ready(Ticket { title: "梨", count: 3 })'
assert m.describe(m.issue(0)) == "Reply::Missing"
assert m.left(20000, "a") == "a" and m.right("b", 20000) == "b!"
for fn, args in [(m.left, ("a", 1)), (m.right, (1, "b"))]:
  try:
    fn(*args)
  except TypeError:
    pass
  else:
    raise AssertionError(fn)
try:
  m.describe((2,))
except AssertionError:
  pass
else:
  raise AssertionError("invalid tag accepted")
"#,
  );
}

#[test]
fn imported_traversals_produce_native_lists_of_tuples() {
  check_import(
    include_str!("fixtures/traversal.goo"),
    r#"
import gc
for n in [0, 1, 100000, 200000]:
  assert m.limited(n) == n
values = m.labels(10000)
gc.collect()
assert type(values) is list
assert all(type(row) is tuple and type(row[1]) is tuple for row in values)
assert values == list(enumerate(zip("茶🌙" * 10000, range(2147483647)), 1))
for text, data in [("a🌙🍒", b"AZ"), ("海", b""), ("🍒", b"\xff\x00"), ("", b"abc")]:
  assert m.numbered(text, data) == list(enumerate(zip(text, data), -3))
"#,
  );
}

#[test]
fn imported_character_conversions_check_full_integer_and_surrogate_ranges() {
  check_import(
    include_str!("fixtures/characters.goo"),
    r#"
for n in [0, 1, 127, 128, 0xd7ff, 0xe000, 0xffff, 0x10000, 0x1f319, 0x10ffff]:
  assert m.character(n) == m.big_character(n) == chr(n)
  assert m.code_point(chr(n)) == n
for n in range(256):
  raw = bytes([n])
  assert m.octet(raw) == m.from_array(bytearray(raw)) == m.from_view(memoryview(raw)) == n
for fn, inputs in [
  (m.character, [-1, 0xd800, 0xdfff, 0x110000]),
  (m.big_character, [-10**100, 0xd800, 0xdfff, 0x110000, 10**100 + 65]),
  (m.code_point, ["\ud800", "\udfff", "", "ab"]),
  (m.octet, [b"", b"xx"]),
]:
  for bad in inputs:
    try:
      fn(bad)
    except (ValueError, TypeError, OverflowError):
      continue
    raise AssertionError((fn, ascii(bad)))
"#,
  );
}

#[test]
fn imported_case_functions_share_tables_and_preserve_native_buffer_types() {
  check_import(
    include_str!("fixtures/characters.goo"),
    r#"
import sys
native = sys.version_info[:2] == (3, 14)
assert hasattr(m, "$upper_table") != native
assert hasattr(m, "$lower_table") != native
assert m.capitals("Straße") == "STRASSE"
assert m.small("İ ΟΣ \u1c89Σ AΣ\u1c8a") == "i\u0307 ος \u1c8aς aσ\u1c8a"
raw = bytes(range(256))
data = bytearray(raw)
view = memoryview(data)[1:]
caps = m.raw_caps(raw)
small = m.array_small(data)
saved = m.view_caps(view)
assert type(caps) is bytes and caps == raw.upper()
assert type(small) is bytearray and small == data.lower()
assert type(saved) is bytes and saved == caps[1:]
assert bytes(data) == raw
data[1] = 250
assert small[1] == saved[0] == 1
"#,
  );
}

#[test]
fn imported_extrema_keep_typed_options_and_the_first_high_score() {
  check_import(
    include_str!("fixtures/ordering.goo"),
    r#"
import gc
data = [-9, 2, 4, -1, 4, 1]
assert m.first_peak([]) is None
assert m.first_peak(data) == (2, 4)
assert data == [-9, 2, 4, -1, 4, 1]
assert m.bounds(0) == (None, None)
assert m.bounds(2147483647) == (0, 2147483646)
winner = m.best_letter(100000)
gc.collect()
assert winner == (16, "🌙")
"#,
  );
}

#[test]
fn imported_sort_functions_are_stable_and_leave_host_lists_unchanged() {
  check_import(
    include_str!("fixtures/ordering.goo"),
    r#"
import math
scores = [(n * 37 + n // 97) % 41 - 20 for n in range(20000)]
before = scores.copy()
for reverse in (False, True):
  expected = sorted(enumerate(scores), key=lambda row: row[1], reverse=reverse)
  assert m.ranked(scores, reverse) == expected
  assert scores == before
  floats = [-0.0, 0.0, 1.5, -1.5, 2**65 * 1.0, -0.0, math.inf, -math.inf]
  ordered = m.sort_numbers(floats, reverse)
  assert [n.hex() for n in ordered] == [n.hex() for n in sorted(floats, reverse=reverse)]
words = ["🍉", "海", "first", "a", "e\u0301"]
assert m.by_length(words) == sorted(words, key=len)
assert m.by_length([]) == []
assert m.shared_keys(5000) == list(range(1, 5000, 2)) + list(range(0, 5000, 2))
"#,
  );
}

#[test]
fn imported_reversal_preserves_scalar_boundaries_and_reads_large_ranges_directly() {
  check_import(
    include_str!("fixtures/ordering.goo"),
    r#"
import gc
for n in (0, 1, 70000):
  assert m.from_end(n) == 2147483646 - n
for text in ("", "abc", "aé海🌙z🙂β", "🌙海" * 5000):
  for n in (-1, 0, 1, 2, 3, len(text), len(text) + 1):
    assert m.suffix(text, n) == (list(text[-n:]) if n > 0 else [])
values = m.backwards(25000)
gc.collect()
assert values == list(reversed("Aé海🌙" * 25000))
"#,
  );
}

#[test]
fn imported_direct_queries_check_the_logical_index_and_return_native_rows() {
  check_import(
    include_str!("fixtures/traversal.goo"),
    r#"
for n in [0, 1, 20, 2147483647]:
  assert m.row_count(n) == n
  assert m.found(n) == (n > 0)
  for i in [-2147483648, -1, 0, 1, n // 2, n - 1, n, 2147483647]:
    if 0 <= i < n:
      row = (i, n - i - 1)
      assert m.pair_at(n, i) == row
      assert m.try_pair(n, i) == row
    else:
      assert m.try_pair(n, i) is None
      try:
        m.pair_at(n, i)
      except IndexError:
        pass
      else:
        raise AssertionError((n, i))
assert m.multiples(250000) == [200000, 100000, 0]
"#,
  );
}

#[test]
fn reduction_exports_preserve_native_types_for_empty_and_nonempty_inputs() {
  check_import(
    include_str!("fixtures/reductions.goo"),
    r#"
for data in [b"", b"\x00", b"\xff", bytes(range(256)) * 64]:
  result = m.checks(data)
  assert result == (any(data), all(data), sum(data))
  assert tuple(map(type, result)) == (bool, bool, int)
for real, values in [([], []), ([2.5, 0.75], [1+2j, 2-3j])]:
  result = m.promote(real, values, 7)
  assert type(result[0]) is float and type(result[1]) is complex
  assert result == (sum(real, 7.0), sum(values, 7+0j))
for a, b, step, expected in [
  (0, 2147483647, 1, (True, False, 1073741825, 2305843005992468481)),
  (-2147483648, 2147483647, 3, (True, True, 1431655766, -2863311530)),
  (0, 0, 1, (False, True, 0, 0)),
  (0, -1, -1, (False, False, 0, 0)),
]:
  result = m.stats(a, b, step)
  assert result == expected
  assert tuple(map(type, result)) == (bool, bool, int, int)
assert m.wide(2147483647) == 2305843005992468482
for seed in [2**1000, -23, 0]:
  xs = [2147483647, 1, -4]
  assert m.total(xs, seed) == sum(xs, seed)
  assert xs == [2147483647, 1, -4]
"#,
  );
}

#[test]
fn imported_list_patterns_preserve_native_lists_and_retained_values() {
  check_import(
    include_str!("fixtures/list_patterns.goo"),
    r#"
import gc
for values in ([], [1], [1, 2], [1, 2, 3, -4, 5]):
  src = list(values)
  result = m.middle(src)
  assert src == values
  src.clear()
  assert result == (values[1:-1] if len(values) >= 2 else None)
for count in (0, 1, 2, 20000):
  names = m.names(count)
  gc.collect()
  assert names == [f"item{i}" for i in range(1, count - 1)]
  result = m.numbered(count)
  gc.collect()
  assert result == list(enumerate(range(count), 1))[-2:0:-1]
assert m.span(0) == m.span(1) == -1
assert m.span(2147483647) == -4
"#,
  );
}

#[test]
fn imported_range_slices_and_queries_keep_compact_values_across_windows() {
  check_import(
    include_str!("fixtures/windows.goo"),
    r#"
import gc

for a, b, step in [
  (0, 0, 1), (5, -5, 2), (5, -5, -2), (-6, 8, 3),
  (0, 20, 1), (-8, 17, 2), (17, -10, -3), (-3, 6, 1),
  (-2147483648, 2147483647, 2147483647),
  (2147483647, -2147483648, -2147483648),
  (2147483646, 2147483647, 3), (-2147483647, -2147483648, -3),
]:
  r = range(a, b, step)
  for i in range(len(r) + 1):
    for j in range(i, len(r) + 1):
      part = m.section(a, b, step, i, j)
      assert type(part) is range and part == r[i:j]
      start = r[i] if i < len(r) else b if r else a
      end = r[j] if j < len(r) else b
      assert (part.start, part.stop, part.step) == (start, end, step)
  for i in range(len(r) + 2):
    for count in range(len(r) + 2):
      xs = r[::-1][i:i+count]
      total = sum(xs)
      fixed = (total + 2**31) % 2**32 - 2**31
      ends = (xs[0], xs[-1]) if xs else (None, None)
      limits = (min(xs, default=None), max(xs, default=None))
      expected = (ends, limits, fixed, total, any(xs), all(xs))
      assert m.measure(r, i, count) == expected, (r, i, count, expected)
n = 2147483647
huge = m.section(0, n, 1, 1, n)
assert type(huge) is range and huge == range(1, n)
assert m.measure(huge, 0, n)[3:] == (2305843005992468481, True, True)
for skip in (0, 1, n - 2, n):
  page = m.page(skip, 5)
  gc.collect()
  assert page == [(n-i, n-i-1) for i in range(skip, min(skip + 5, n))]
for count in (0, 1, 20000):
  labels = m.captions(count)
  gc.collect()
  letters = ("Aé海🌙" * count)[:3*count][::-1]
  assert labels == list(enumerate(letters, 1))[1:1+2*count]
"#,
  );
}

#[test]
fn propagated_results_release_their_payload_after_destructuring() {
  check_import(
    r#"
    use python::PyObject;

    fn fetch(make: PyObject) -> Result<(PyObject, i32), str> {
      (make(), 40)
    }

    pub fn run(make: PyObject, probe: PyObject) -> Result<i32, str> {
      let (item, n) = fetch(make)!;
      item.touch();
      let total = n + 2;
      probe();
      total
    }
    "#,
    r#"
import weakref

class Item:
  def touch(self):
    assert held() is self

def make():
  global held
  item = Item()
  held = weakref.ref(item)
  return item

def probe():
  assert held() is None, "the unpacked Result kept a dead Python object alive"

assert m.run(make, probe) == 42
"#,
  );
}

#[test]
fn imported_outcomes_raise_on_return_and_keep_tags_in_arguments_and_lists() {
  check_import(
    include_str!("fixtures/outcomes.goo"),
    r#"
import gc

assert m.default_name(None, "guest") == "guest"
for name in ("", "海🌙"):
  assert m.default_name(name, "guest") == name

for value in (-2147483648, 0, 2147483647):
  result = m.convert(value, "missing")
  assert type(result) is int and result == value
  ok, err, success, failure, recovered = m.inspect((0, result))
  assert ok is True and err is False
  assert success == value and failure is None and recovered == value
for message in ("", "missing", "🌙海"):
  error = value_error_payload(m.convert, None, message)
  assert type(error) is str and error == message
  ok, err, success, failure, recovered = m.inspect((1, error))
  assert ok is False and err is True
  assert success is None and failure == message and recovered == -len(message)

n = 20000
items = m.descriptions(n)
gc.collect()
assert items == [(i % 2, ("missing" if i % 2 else "ok") + str(i)) for i in range(n)]

reports = m.reports(n)
gc.collect()
assert len(reports) == n
for i, row in enumerate(reports):
  if i % 2 or i % 3 == 0:
    assert row == (1, -len("missing"))
  elif i % 5 == 0:
    assert row == (1, -len("skip"))
  else:
    assert row == (0, f"ok{i}!")
"#,
  );
}

#[test]
fn imported_searches_keep_positions_and_return_present_rows_in_order() {
  check_import(
    include_str!("fixtures/search.goo"),
    r#"
import gc

for n in (0, 1, 5, 15):
  for skip in range(n + 2):
    for limit in range(-1, n + 1):
      matches = [(j, x) for j, x in enumerate(range(n)[::-1][skip:]) if x <= limit]
      expected = (None, None, None)
      if matches:
        j, x = matches[0]
        expected = ((x + 1, x), j, x)
      assert m.locate(n, skip, limit) == expected, (n, skip, limit)
n = 2147483647
assert m.locate(n, 2, n - 6) == ((n - 5, n - 6), 3, n - 6)
for src in ("", "ab", "🌙海aé🌙🌙", "é" * 50):
  for ch in ("a", "🌙", "é", "́", "b", "x"):
    index = src[::-1].find(ch)
    pos = None if index < 0 else index
    assert m.locations(src, ch) == (pos, [(i, c) for i, c in reversed(list(enumerate(src))) if c == ch])

rows = m.captions(60000, 3)
gc.collect()
assert type(rows) is list and rows == [(i, "row" + str(i)) for i in range(0, 60000, 3)]
"#,
  );
}

#[test]
fn named_calls_inside_exports_keep_host_parameter_order_and_captures() {
  check_import(
    include_str!("fixtures/named.goo"),
    r#"
import gc

for a in range(6):
  for b in range(6):
    for c in range(6):
      assert m.pack(a, b, c) == 100*a + 10*b + c
      assert m.rewire(a, b, c) == 100*b + 10*c + a
rows = m.labels(20000, 30)
gc.collect()
assert rows == [(i, f"{30 + i} row{i}") for i in range(20000)]
"#,
  );
}

#[test]
fn imported_defaults_keep_full_arity_and_allocate_new_values_for_every_call() {
  check_import(
    include_str!("fixtures/defaults.goo"),
    r##"
import gc

assert m.entries(2, 5, 7) == [(5, "#5/10"), (12, "#12/24")]
try:
  m.entries(2)
except TypeError:
  pass
else:
  raise AssertionError("host calls must supply every argument")
a = m.fresh()
b = m.fresh()
assert type(a) is bytearray and type(b) is bytearray and a is not b
a[1] = 65
rows = m.recent(20000)
gc.collect()
assert a == b"gAo" and b == b"goo"
assert rows == [(i, f"#{i}/{2*i}") for i in range(10, 60010, 3)]
"##,
  );
}

#[test]
fn fallible_operations_return_native_successes_and_the_first_failure() {
  check_import(
    include_str!("fixtures/fallible.goo"),
    r#"
import gc

for n in range(24):
  for stop in range(-1, n + 2):
    items = [None if i == stop else i for i in range(n)]
    if 0 <= stop < n:
      assert value_error_payload(m.labels, n, stop) == (stop, f"stop{stop}")
      assert value_error_payload(m.total, n, stop) == (stop, f"stop{n - stop - 1}")
      assert m.collect(items) is m.collect_rows(n, stop) is None
    else:
      assert m.labels(n, stop) == [(i, f"item{i}") for i in range(n)]
      assert m.total(n, stop) == n * (n - 1)
      assert m.collect(items) == m.collect_rows(n, stop) == list(range(n))

rows = m.labels(20000, -1)
error = value_error_payload(m.labels, 20001, 20000)
early = value_error_payload(m.total, 2147483647, 3)
gc.collect()
assert rows == [(i, f"item{i}") for i in range(20000)]
assert error == (20000, "stop20000")
assert early == (3, "stop2147483643")
assert value_error_payload(m.labels, 2147483647, 4) == (4, "stop4")
"#,
  );
}

#[test]
fn selected_callbacks_keep_block_and_iteration_captures_after_collection() {
  check_import(
    include_str!("fixtures/callbacks.goo"),
    r#"
import gc

assert m.steps(0, 0, False) == []
forward = m.steps(20000, 10, False)
backward = m.steps(20000, -5, True)
gc.collect()
for i in range(20000):
  assert m.compute(forward, i, 3 * i) == 11 + 4 * i
  assert m.compute(backward, i, 3 * i) == -4 - 2 * i
del forward
gc.collect()
assert m.compute(backward, 19000, 17) == 18979
projected = m.projected(12000, 9)
gc.collect()
for i in range(12000):
  assert m.compute(projected, i, i) == 5 * i + 9
steps = m.bound_steps(12000, 7)
gc.collect()
for i in range(12000):
  assert m.compute(steps, i, i) == (2 * i + 7 if i % 2 == 0 else -7)
operations = m.prelude_steps(12000)
gc.collect()
for i in range(12000):
  assert m.compute(operations, i, i) == (i.bit_count() if i % 2 == 0 else i.bit_length())
decoders = m.decoders(12000)
gc.collect()
for i in range(12000):
  assert m.unpack(decoders, i) == (65 if i % 2 == 0 else 52)
"#,
  );
}

#[test]
fn updated_records_preserve_shared_rows_and_buffer_snapshots() {
  check_import(
    include_str!("fixtures/record_updates.goo"),
    r#"
import gc

source = m.make(20000)
version = m.advance(source, 100000)
same = m.keep(source)
assert same is source
assert source[0] == 0 and version[0] == 100000
assert source[2] is version[2] and source[3] is version[3]
del source, same
gc.collect()
edited = m.edit(version)
assert version[3] == bytearray(b"abc") and edited[3] == bytearray(b"aZc")
assert edited[2] is version[2]
del version
gc.collect()
assert edited[:2] == (100000, "20000 rows")
assert edited[2] == [(i, f"row{i}") for i in range(20000)]
"#,
  );
}

#[test]
fn list_operators_create_native_lists_and_keep_shared_rows_after_collection() {
  check_import(
    include_str!("fixtures/list_ops.goo"),
    r#"
import gc

sample = m.sample(10)
assert m.repeat(sample, 0) == m.repeat(sample, -3) == []
assert sample == [(10, "item10"), (11, "item11"), (12, "item12")]
cycle = m.repeat(sample, 100001)
combined = m.combine(cycle, sample)
assert type(combined) is list and combined == sample * 100002
assert len(cycle) == 300003 and len(sample) == 3
assert all(combined[i] is sample[i % 3] for i in range(len(combined)))
assert m.combine(sample, []) is not sample and m.repeat(sample, 1) is not sample
del sample, cycle
gc.collect()
assert combined[0] == (10, "item10") and combined[-1] == (12, "item12")
"#,
  );
}

#[test]
fn private_row_calls_preserve_host_tuples_and_escaping_captures() {
  check_import(
    include_str!("fixtures/row_callbacks.goo"),
    r#"
import gc

assert m.score((17, 25)) == 42
assert m.middle(1, 2, 3, 4) == 4321
assert m.reduce(3000, 7) == 3000 * 3006
assert m.public_call(5) == [0, 2, 4, 6, 8]
assert m.partial(4) == [(0, 0), (1, 1), (2, 2), (3, 3)]
values = m.delayed(20000, 13)
gc.collect()
for i in range(20000):
  assert m.evaluate(values, i) == 3 * i + 13
"#,
  );
}

#[test]
fn bounded_search_exports_keep_their_native_semantics_and_result_types() {
  check_import(
    include_str!("fixtures/search_bounds.goo"),
    r#"
from itertools import product
s = "北🍐=a;北🍐=b"
raw = s.encode()
bounds = [-2**31, -10, -2, 0, 1, 7, 9, len(raw), 2**31 - 1]
for start, end in product(bounds, repeat=2):
  for p in ("", "北🍐", "=", "x", "🍐"):
    assert m.locate(s, p, start, end) == s.find(p, start, end)
    pat = p.encode()
    assert m.prefix(bytearray(raw), pat, start, end) is raw.startswith(pat, start, end)
    try:
      expected = raw.rindex(pat, start, end)
    except ValueError:
      try:
        m.last(raw, pat, start, end)
      except ValueError:
        continue
      raise AssertionError((p, start, end))
    assert m.last(raw, pat, start, end) == expected
for limit in bounds:
  for p in (b"", b"=", b"miss"):
    source = bytearray(raw)
    out = m.edit(source, p, b"\xff\x00", limit)
    assert type(out) is bytearray and out == raw.replace(p, b"\xff\x00", limit)
    assert source == raw
    out.clear()
    assert source == raw
"#,
  );
}

#[test]
fn search_patterns_accept_native_integers_and_mixed_tuples() {
  check_import(
    include_str!("fixtures/search_patterns.goo"),
    r#"
from itertools import product
s = "A茶🍐.goo"
data = b"\x00\xff\x80" + s.encode() + b"\x00\xff"
view = memoryview(b"!" + data)[1:]
choices = (bytearray(b"missing"), view[-2:], b"\x80")
bounds = [-2147483648, -5, -1, 0, 1, 2, 7, 9, len(data), 2147483647]
for a, b in product(bounds, repeat=2):
  for candidates in [("", "x"), ("?", "茶🍐"), ("A", ".goo")]:
    assert m.starts(s, candidates, a, b) is s.startswith(candidates, a, b)
  assert m.tail(data, choices, a, b) is data.endswith(choices, a, b)
  for x in [0, 128, 255, 65, 46]:
    assert m.locate(data, x, a, b) == data.find(x, a, b)
    assert m.last(bytearray(data), x, a, b) == data.rfind(x, a, b)
assert m.none(data, None) is False
for x in range(256):
  assert m.frequency(view, x) == data.count(x)
for x in [-1, 256, 2**128 + 255, -(2**200)]:
  try:
    m.last(bytearray(), x, 3, 0)
  except ValueError:
    continue
  raise AssertionError(x)
assert choices[0] == b"missing" and view.tobytes() == data
for offset in range(4):
  for count in range(5):
    pattern = view[offset:offset+count]
    for a, b in product(bounds, repeat=2):
      assert m.within(view, pattern, a, b) == data.find(pattern, a, b)
    assert m.repeat_count(view, pattern) == data.count(pattern)
    args = (pattern, b".goo", view[:2])
    assert m.choices(view, args) is data.endswith(args)
    assert m.another(view, pattern) is data.startswith((b"none", pattern))
assert view.tobytes() == data
"#,
  );
}

#[test]
fn exported_character_tests_match_unicode_16_and_native_byte_predicates() {
  check_import(
    include_str!("fixtures/character_tests.goo"),
    r#"
import hashlib, sys, tracemalloc
assert hasattr(m, "$match_str_isalpha") == (sys.version_info[:2] < (3, 14))
assert not hasattr(m, "$match_str_isspace")
assert hasattr(m, "$match_view_isalpha")
assert m.text_flags("") == 129
assert m.letter("𠀀\u1c89") is True
assert m.printable("\U0010ffff") is False

# One byte per code point, with zeroes for surrogates. The reference
# digest uses CPython 3.14's eight native methods in fixture bit order.
flags = bytearray(0x110000)
for cp in range(0x110000):
  if not 0xd800 <= cp <= 0xdfff:
    flags[cp] = m.text_flags(chr(cp))
assert hashlib.sha256(flags).hexdigest() == "9e3d8851208e2033d455d4081c30e82011482056d783098498b62e20b90ec138"

for s in [bytes([n]) for n in range(256)] + [b"", b"42", b"A7", b"\r\v ", b"\x00\x7f"]:
  expected = s.isascii() + 2*s.isspace() + 4*s.isalpha() + 8*s.isalnum() + 32*s.isdigit()
  data = bytearray(b"\xff" + s + b"\xff")
  view = memoryview(data)[1:-1]
  assert m.bytes_flags(s) == m.array_flags(bytearray(s)) == m.view_flags(view) == expected
  assert m.digits(view) is s.isdigit()
  assert bytes(view) == s
owner = bytearray(b"!" + b"3" * 2000000 + b"!")
view = memoryview(owner)[1:-1]
tracemalloc.start()
assert m.digits(view) is True
owner[-2] = 255
assert m.digits(view) is False
assert tracemalloc.get_traced_memory()[1] < 65536
tracemalloc.stop()
"#,
  );
}

#[test]
fn case_methods_share_one_unicode_version_and_read_contiguous_views() {
  check_import(
    include_str!("fixtures/case_methods.goo"),
    r#"
import hashlib, sys, tracemalloc
native = sys.version_info[:2] == (3, 14)
for name in ("$fold_table", "$swap_table", "$title_table", "$title_text", "$match_str_istitle"):
  assert hasattr(m, name) != native, name
assert m.text_case("A") == 6
assert m.text_case("AA") == 2
assert m.text_case("ǅb") == 4
assert m.text_case("") == 0

# CPython 3.14 reference digests. NUL separators keep the mappings
# apart even for sequences of several consecutive expanding letters.
scalars = "".join(map(chr, range(0xd800))) + "".join(map(chr, range(0xe000, 0x110000)))
flags = bytes(map(m.text_case, scalars))
assert hashlib.sha256(flags).hexdigest() == "8c6bca8d5be64c23a8fda8ae6d8db578823b6637ee284d46d6156c39833746b2"
separated = "\0".join(scalars)
for fn, expected in [
  (m.text_title, "0c66bf04824e3944f1e3b020fddad74290483d8167591f964efc7cad221a0969"),
  (m.text_capitalize, "f6c773b85c818214521d7a901cbe38a0f94032d17be04b159e013445c9a93fe0"),
  (m.text_swapcase, "b1203497e61154f13a15c92a01bba06d86dec8546e9f3f54a021334e1c18d1f3"),
  (m.text_casefold, "292b566fa603ba5f8d671d551e47349b6d1acac56223fd7ce54c25a820c3d21b"),
]:
  assert hashlib.sha256(fn(separated).encode()).hexdigest() == expected, fn
for i in range(65536):
  raw = i.to_bytes(2, "big")
  array = bytearray(raw)
  view = memoryview(b"A" + raw + b"a")[1:-1]
  flags = raw.islower() + 2*raw.isupper() + 4*raw.istitle()
  assert m.bytes_case(raw) == m.array_case(array) == m.view_case(view) == flags
  for kind, value, result in [("bytes", raw, bytes), ("array", array, bytearray), ("view", view, bytes)]:
    for name in ("title", "capitalize", "swapcase"):
      actual = getattr(m, kind + "_" + name)(value)
      assert type(actual) is result and actual == getattr(raw, name)()
      assert actual is not array
  assert array == raw

# Thousands of short words should retain only a block of individual
# substitutions at a time. The view test should never copy the input.
if not native:
  words = "ǅ " * 100000
  tracemalloc.start()
  assert m.text_title(words) == words
  assert tracemalloc.get_traced_memory()[1] < 4000000
  tracemalloc.stop()
view = memoryview(b"!" + b"Aa " * 500000 + b"!")[1:-1]
tracemalloc.start()
assert m.view_case(view) == 4
assert tracemalloc.get_traced_memory()[1] < 65536
tracemalloc.stop()
"#,
  );
}

#[test]
fn associated_functions_only_reach_the_host_through_package_exports() {
  check_import(
    include_str!("fixtures/associated.goo"),
    r#"
import gc
for name in ("new", "main", "memory", "adder", "Offset::new", "Offset::main", "Offset::memory", "Offset::adder"):
  assert not hasattr(m, name)
f = m.offset(8)
gc.collect()
assert m.apply(f, 17) == 42
"#,
  );
}

#[test]
fn hexadecimal_conversions_preserve_native_types_views_and_size_limits() {
  check_import(
    include_str!("fixtures/hex.goo"),
    r#"
import tracemalloc
for i in range(65536):
  raw = i.to_bytes(2, "big")
  text = raw.hex(" ")
  assert m.ungrouped(raw) == raw.hex()
  assert m.parse(text) == raw
  assert m.parse_binary(text.upper().encode()) == raw
view = memoryview(b"!6!7!6!f!6!F")[1::2]
assert m.dump(view, "-", -2) == b"676f6F".hex("-", -2)
data = m.parse_view(view)
assert type(data) is bytearray and data == b"goo"
data[0] = 71
assert m.parse_view(view) == b"goo"
assert type(m.parse("99")) is bytes and type(m.parse_binary(b"a0")) is bytes
assert type(m.parse_array(bytearray(b"ff"))) is bytearray
large = 16 * 1024 * 1024
raw = b"AF" * large + b"\t\r\n\v\f "
assert m.parse_binary(raw) == b"\xaf" * large
assert len(m.parse(raw.decode("ascii"))) == large
huge = b"00" * (large + 1)
view = memoryview(huge)
for fn, args in [
  (m.parse_binary, (huge,)),
  (m.parse, (huge.decode("ascii"),)),
  (m.ungrouped, (huge,)),
  (m.dump, (view[:large].cast("I", shape=[1, large // 4]), ":", 0)),
  (m.dump, (view[:5592406], ".", -1)),
]:
  tracemalloc.start()
  try:
    fn(*args)
    raise AssertionError("expected the scalar limit")
  except OverflowError:
    assert tracemalloc.get_traced_memory()[1] < 65536
  tracemalloc.stop()
"#,
  );
}

#[test]
fn integer_bytes_match_host_byte_order_sign_and_magnitude() {
  check_import(
    include_str!("fixtures/integer_bytes.goo"),
    r#"
import tracemalloc
for n in [-2**31, -1, 0, 1, 2**30 - 1, 2**31 - 1]:
  assert m.fixed_length(n) == n.bit_length()
  assert m.fixed_population(n) == n.bit_count()
for order in ["big", "little"]:
  for width in [1, 2, 3, 7, 8, 9, 65, 512, 4097]:
    for signed in [False, True]:
      limit = 1 << (8 * width - signed)
      lo = -limit if signed else 0
      for n in [lo, lo + 1, 0, limit // 2, limit - 1]:
        b = m.pack(n, width, order, signed)
        assert type(b) is bytes and b == n.to_bytes(width, order, signed=signed)
        view = memoryview(b[::-1])[::-1]
        value = m.unpack(view, order, signed)
        assert type(value) is int and value == n
        assert m.length(value) == n.bit_length()
        assert m.population(value) == n.bit_count()
      for n in [lo - 1, limit]:
        try:
          m.pack(n, width, order, signed)
          raise AssertionError("expected width error")
        except OverflowError:
          pass

size = 16 * 1024 * 1024
assert m.unpack(memoryview(b"\xff" * (size + 2)), "big", True) == -1
assert m.unpack(memoryview(b"\x01" + bytes(size + 2)), "little", False) == 1
try:
  m.unpack(memoryview(b"\x01" + bytes(size)), "big", False)
  raise AssertionError("expected magnitude limit")
except OverflowError:
  pass
tracemalloc.start()
for n, width in [(-1, 0), (1, 0), (0, size + 1), (0, 2**31 - 1)]:
  try:
    m.pack(n, width, "little", True)
    raise AssertionError("expected width error")
  except OverflowError:
    assert tracemalloc.get_traced_memory()[1] < 65536
tracemalloc.stop()
"#,
  );
}

#[test]
fn numeric_ratios_match_all_binary64_exponents_and_both_signs() {
  check_import(
    include_str!("fixtures/ratios.goo"),
    r#"
import gc, math, struct
for exponent in range(2048):
  for fraction in [0, 1, (1 << 51) - 1, 1 << 51, (1 << 52) - 1]:
    for sign in [0, 1]:
      bits = ((sign << 63) | (exponent << 52) | fraction).to_bytes(8, "big")
      x, = struct.unpack(">d", bits)
      assert m.whole(x) is x.is_integer()
      real, imag, conjugate = m.components(x)
      assert struct.pack(">d", real) == struct.pack(">d", conjugate) == bits
      assert struct.pack(">d", imag) == bytes(8)
      if not math.isfinite(x):
        try:
          m.ratio(x)
          raise AssertionError("expected invalid ratio")
        except (ValueError, OverflowError):
          pass
        continue
      pair = m.ratio(x)
      assert type(pair) is tuple and all(type(n) is int for n in pair)
      assert pair == x.as_integer_ratio() and m.check_pair(pair) == x
huge = -(1 << 9000) + 1
pair = m.integer_pair(huge)
gc.collect()
assert pair == (huge, 1)
"#,
  );
}

#[test]
fn hexadecimal_floats_preserve_signed_zero_and_round_trip_finite_values() {
  check_import(
    include_str!("fixtures/hex_floats.goo"),
    r#"
import struct
for exponent in range(2047):
  for fraction in [0, 1, (1 << 51) - 1, 1 << 51, (1 << 52) - 1]:
    for sign in [0, 1]:
      bits = ((sign << 63) | (exponent << 52) | fraction).to_bytes(8, "big")
      x, = struct.unpack(">d", bits)
      text = m.show(x)
      assert type(text) is str and text == x.hex()
      y = m.read(text)
      assert type(y) is float and struct.pack(">d", y) == bits
zeros = "0" * (16 * 1024 * 1024 + 1)
assert m.normalize("-0x1" + zeros + "p-" + str(4 * len(zeros))) == (-1.).hex()
for text in ["  0xa", "1.00000000000008", "1.fffffffffffff7p1023", "+NaN", "-Inf"]:
  assert m.normalize(text) == float.fromhex(text).hex()
for text, exc in [(" １２", ValueError), ("1p1024", OverflowError), ("1_0", ValueError)]:
  try:
    m.read(text)
    raise AssertionError("expected parse error")
  except exc:
    pass
"#,
  );
}

#[test]
fn integer_bases_keep_native_limits_and_check_format_sizes_before_allocating() {
  check_import(
    include_str!("fixtures/integer_bases.goo"),
    r#"
import sys, tracemalloc
digits = "0123456789abcdefghijklmnopqrstuvwxyz"
limit = sys.get_int_max_str_digits()
for base in range(2, 37):
  for sign in ["", "+", "-"]:
    text = sign + "_".join(digits[1:base].upper() * 2)
    n = int(text, base)
    value = m.parse(text, base)
    assert type(value) is int and value == n
    assert m.scan(memoryview(text.encode()[::-1])[::-1], base) == n
    assert m.binary(n) == bin(n)
    assert m.octal(n) == oct(n)
    assert m.hexadecimal(n) == m.normalize(text, base) == hex(n)
assert m.parse("0x_" + "f" * 10000, 0) == (1 << 40000) - 1
assert m.narrow("0" * (16 * 1024 * 1024 + 1) + "7", 8) == 7
if limit and limit < 100000:
  try:
    m.parse("1" * (limit + 1), 10)
    raise AssertionError("expected host digit limit")
  except ValueError:
    pass
assert sys.get_int_max_str_digits() == limit

for fn, bits in [(m.binary, 1), (m.octal, 3), (m.hexadecimal, 4)]:
  for sign in [1, -1]:
    value = sign * (1 << (bits * (16 * 1024 * 1024 - 2 - (sign < 0))))
    tracemalloc.start()
    try:
      fn(value)
      raise AssertionError("expected oversized string")
    except OverflowError:
      assert tracemalloc.get_traced_memory()[1] < 65536
    tracemalloc.stop()
"#,
  );
}

#[test]
fn loop_results_survive_collection_with_captured_iteration_data() {
  check_import(
    include_str!("fixtures/loop_expressions.goo"),
    r#"
import gc
assert callable(m.spin)
cases = [(n, fn(n)) for n in (0, 7, 8, 100000, 59000) for fn in (m.snapshot, m.nested_snapshot)]
gc.collect()
for n, saved in cases:
  label = f"row {n} · 梅"
  assert saved[:2] == (label, label.encode())
  assert m.evaluate(saved) == n + len(label)
"#,
  );
}

#[test]
fn divmod_returns_native_pairs_and_checks_both_integer_fields() {
  check_import(
    include_str!("fixtures/divmod.goo"),
    r#"
import math, struct
big = (1 << 3000) - 37
for fn, a, b in [
  (m.fixed, -(1 << 31), -1),
  (m.integers, -big**2, big + 1),
  (m.narrow_divisor, big, -3),
  (m.narrow_dividend, -1, big),
]:
  pair = fn(a, b)
  assert type(pair) is tuple and all(type(n) is int for n in pair)
  assert pair == divmod(a, b)
for fn, a, b in [
  (m.reals, -0.0, 2.0),
  (m.reals, 0.0, -2.0),
  (m.reals, 1.0, 0.1),
  (m.reals, math.nextafter(1.0, 2.0), 0.1),
  (m.reals, 5e-324, -1.0),
  (m.mixed, 2**63 + 9, -0.25),
  (m.reverse, -1.0, 3),
]:
  pair = fn(a, b)
  assert type(pair) is tuple and all(type(n) is float for n in pair)
  assert struct.pack(">dd", *pair) == struct.pack(">dd", *divmod(a, b))
limit = 8 * 16 * 1024 * 1024
edge = 1 << limit
assert m.narrow_divisor(edge, 2) == (edge >> 1, 0)
assert m.narrow_dividend(-1, edge) == (-1, edge - 1)
for fn, a, b, error in [
  (m.fixed, 1, 0, ZeroDivisionError),
  (m.reals, 1.0, -0.0, ZeroDivisionError),
  (m.mixed, big, 0.5, OverflowError),
  (m.reverse, 0.5, big, OverflowError),
  (m.narrow_divisor, edge, 1, OverflowError),
  (m.narrow_dividend, -1, edge + 1, OverflowError),
]:
  try:
    fn(a, b)
    raise AssertionError("expected " + error.__name__)
  except error:
    pass
"#,
  );
}

#[test]
fn modular_powers_match_python_and_check_the_reduced_integer() {
  check_import(
    include_str!("fixtures/modular_powers.goo"),
    r#"
import itertools
for kinds in itertools.product((0, 1), repeat=3):
  func = getattr(m, "power_" + "".join(map(str, kinds)))
  for a, b, c in itertools.product([-9, -1, 0, 2, 7], [-7, -1, 0, 2, 9], range(-9, 10)):
    try:
      expected = pow(a, b, c)
    except ValueError:
      try:
        func(a, b, c)
        raise AssertionError((kinds, a, b, c))
      except ValueError:
        continue
    answer = func(a, b, c)
    assert type(answer) is int and answer == expected, (kinds, a, b, c)
huge = 1 << 4096
for d in [huge, huge + 1, 1 - huge, -huge]:
  if d % 3:
    assert m.power_111(3, -657, d) == pow(3, -657, d)
  assert m.power_110(-d, huge - 1, -97) == pow(-d, huge - 1, -97)
edge = 1 << (8 * 16 * 1024 * 1024)
assert m.power_001(2, 3, edge + 1) == 8
assert m.power_001(-1, 1, edge) == edge - 1
assert m.power_001(2, 3, -edge - 1) == 7 - edge
for a, b, c in [(-1, 1, edge + 1), (2, 0, -edge - 1)]:
  try:
    m.power_001(a, b, c)
    raise AssertionError("expected the result size limit")
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn padding_host_results_use_native_types_and_validate_every_fill() {
  check_import(
    include_str!("fixtures/padding.goo"),
    r#"
def view(data):
  return memoryview(bytearray(b"x" + data + b"y"))[1:-1]

for tag, make, result in [
  ("text", str, str), ("raw", bytes, bytes), ("array", bytearray, bytearray), ("view", view, bytes)
]:
  text = tag == "text"
  for s in ["", "+", "-", "-12", " 1", "é🦀", "á", "−9", "\x00"]:
    raw = s if text else s.encode()
    x = make(raw)
    for n in [-(1 << 31), *range(-2, 14)]:
      for name in ["center", "ljust", "rjust", "zfill"]:
        func = getattr(m, tag + "_" + name)
        for fill in ([".", "π", "🍵", "\x00"] if text else [b"\x00", b"\xff", b"."]):
          args = () if name == "zfill" else (make(fill),)
          out = func(x, n, *args)
          expected = getattr(raw, name)(n, *(() if not args else (fill,)))
          assert out == expected and type(out) is result
          if tag == "array":
            assert out is not x
            out.clear()
            assert x == raw
          if not args:
            break
  for invalid in (["", "xy", "é"] if text else [b"", b"00"]):
    try:
      getattr(m, tag + "_ljust")(x, -2, make(invalid))
      raise AssertionError("expected invalid fill length")
    except TypeError:
      pass
limit = 16 * 1024 * 1024
assert len(m.text_center("", limit // 4, "🦀").encode()) == limit
for fn, args in [
  (m.raw_zfill, (b"", (1 << 31) - 1)),
  (m.text_center, ("", 1 + limit // 4, "🦀")),
  (m.text_rjust, ("π", limit, ".")),
  (m.array_ljust, (bytearray(limit + 1), 0, bytearray(b"x"))),
]:
  try:
    fn(*args)
    raise AssertionError("expected the encoded size limit")
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn expandtabs_matches_native_types_offsets_and_size_checks() {
  check_import(
    include_str!("fixtures/expandtabs.goo"),
    r#"
import gc

def view(data):
  return memoryview(bytearray(b"\tX\t" + data + b"\tY\t"))[3:-3]

for tag, make, result in [
  ("text", str, str), ("raw", bytes, bytes), ("array", bytearray, bytearray), ("view", view, bytes)
]:
  text = tag == "text"
  call = getattr(m, tag)
  default = getattr(m, tag + "_default")
  for s in ["", "\t", "\r\t\t", "abc", "x\t\n\tz", "é\t🦀\t", "á\t", "\x00\t\u2028\t", *([] if text else [bytes(range(256))])]:
    raw = s.encode() if not text and isinstance(s, str) else s
    x = make(raw)
    assert default(x) == raw.expandtabs()
    for n in [-(1 << 31), *range(-2, 16), 65536]:
      out = call(x, n)
      assert out == raw.expandtabs(n) and type(out) is result
      if tag == "array":
        assert out is not x
        out.clear()
        assert x == raw
saved = m.view(view(b"a\t\xff"), 3)
gc.collect()
assert saved == b"a  \xff"
limit = 16 * 1024 * 1024
long = "\t" * 8191 + "🦀" + "\t" * limit
assert m.text(long, 0) == "🦀"
assert m.view(view(long.encode()), -1) == "🦀".encode()
assert len(m.raw(b"a\tb\t", limit // 2)) == limit
assert m.text("no tabs", (1 << 31) - 1) == "no tabs"
for fn, args in [
  (m.text, ("\t", (1 << 31) - 1)),
  (m.text, ("🦀\t", limit - 2)),
  (m.text, ("X\nY\rZ\t", limit - 3)),
  (m.raw, (b"a\tb\t", limit // 2 + 1)),
  (m.array, (bytearray(limit + 2), -1)),
  (m.view, (view(b"abc\t"), (1 << 31) - 1)),
]:
  try:
    fn(*args)
    raise AssertionError("expected the encoded size limit")
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn condition_chains_leave_only_successful_captures_alive() {
  check_import(
    include_str!("fixtures/condition_chains.goo"),
    r#"
import gc

def oracle(x, y, z):
  seen = 0
  if x >= -4:
    seen = 1
    if x % 3:
      seen = 3
      if x <= 10:
        seen = 7
        n = x + y
        if n % 3:
          seen = 15
          if n >= z:
            return seen * 256 + 128 + n
  seen += 16
  if z % 3:
    seen += 32
    if z > 0:
      return seen * 256 + 128 - z
  return seen * 256 + 128

for x in range(-6, 13):
  for y in range(-9, 10):
    for z in range(-7, 10):
      assert m.trace(x, y, z) == oracle(x, y, z)
held = [(n, m.keep(n)) for n in range(-10, 1024)]
gc.collect()
for n, f in held:
  expected = n if n < 0 or n % 3 == 2 else 3 * n + n % 3 + 1
  assert m.read(f) == expected
"#,
  );
}

#[test]
fn match_guards_short_circuit_once_and_preserve_persistent_captures() {
  check_import(
    include_str!("fixtures/match_guards.goo"),
    r#"
import gc

def oracle(x, y, z):
  seen = 1
  if y == 1 or x == 2:
    n = x if y == 1 else y
    seen += 2
    if n % 3:
      seen += 4
      if n > z:
        return seen * 256 + 128 + n
  seen += 8
  if x > y:
    seen += 16
    if (x + y) % 3:
      seen += 32
      return seen * 256 + 128 + x + y + z
  seen += 64
  value = x - z if z % 3 else 0
  return seen * 256 + 128 + value

for x in range(-6, 13):
  for y in range(-9, 10):
    for z in range(-7, 10):
      assert m.trace(x, y, z) == oracle(x, y, z)
held = [(n, m.keep(n)) for n in range(-10, 1024)]
gc.collect()
for n, f in held:
  expected = n if n < 0 or n % 3 == 2 else 3 * n + n % 3 + 1
  assert m.read(f) == expected
"#,
  );
}

#[test]
fn whole_patterns_keep_the_chosen_projection_and_preserve_captures() {
  check_import(
    include_str!("fixtures/at_bindings.goo"),
    r#"
import gc

def oracle(x, y, z):
  if y == 1:
    if x > 0:
      return 3072 + 13 * x + 3
    visits = 3
  elif z == 2:
    return 3072 + 7 * x + 5 * y + 8
  else:
    visits = 1
  return visits * 1024 + (3 * x + 5 * z - y if x < z else y)

for x in range(-6, 13):
  for y in range(-9, 10):
    for z in range(-7, 10):
      assert m.trace(x, y, z) == oracle(x, y, z)
held = [(n, m.keep(n)) for n in range(-10, 1024)]
gc.collect()
for n, f in held:
  expected = 2 * n + (1 if n < 0 else 3)
  assert m.read(f) == expected
"#,
  );
}

#[test]
fn range_patterns_agree_with_comparisons_and_retain_large_integers() {
  check_import(
    include_str!("fixtures/range_patterns.goo"),
    r#"
import gc

def region(x, y):
  seen = 1
  selected = x if -8 <= x <= 8 else y if -4 <= y < 4 else None
  if selected is not None:
    seen += 2
    if selected < 0:
      seen += 4
      if y >= 0:
        return 10 * seen + 1
  if x in (-2147483648, 2147483647):
    code = 2
  elif (x < -128 and y < 0) or (x >= 128 and y >= 0):
    code = 3
  elif -128 <= x < 128 and 0 <= y <= 255:
    code = 4
  else:
    code = 5 if y < 0 else 6
  return 10 * seen + code

values = [-2147483648, -2147483647, 2147483646, 2147483647, -129, -128, 127, 128, 255, 256]
values.extend(range(-16, 17))
for x in values:
  for y in values:
    assert m.region(x, y) == region(x, y)
unit = 1 << 128
held = []
for k in range(-4, 5):
  for b in range(-64, 65):
    x = k * unit + b
    expected = 1 + sum(x >= edge for edge in [-2 * unit, 0, 1, unit])
    held.append((m.save(k, b), expected))
gc.collect()
for f, expected in held:
  assert m.read(f) == expected
"#,
  );
}

#[test]
fn rounded_floats_and_large_integers_agree_at_decimal_boundaries() {
  check_import(
    include_str!("fixtures/round.goo"),
    r#"
import math
import struct
import sys

def check(x, digits):
  expected = round(x, digits)
  value = m.places(x, digits)
  assert type(value) is float
  assert struct.pack("<d", value) == struct.pack("<d", expected)

for e in range(2047):
  for f in (0, (1 << 51) - 1, (1 << 52) - 1):
    x, = struct.unpack("<d", struct.pack("<Q", (e << 52) + f))
    for sign in (1, -1):
      y = x * sign
      assert m.whole(y) == m.nearest(y) == round(y)
      assert type(m.whole(y)) is int
      check(y, 323 - e % 630)
      assert m.huge(y, True) == y
      assert math.copysign(1, m.huge(y, False)) == sign
for i in range(-1024, 1025):
  assert m.whole(i + 0.5) == round(i + 0.5)
for x in (2147483647, -2147483648):
  assert m.tens(x) == round(x, -1)
for k in range(1, 301):
  unit = 10 ** k
  for d in (-1, 0, 1):
    x = (k * k + 3) * unit + unit // 2 + d
    for sign in (-1, 1):
      assert m.coarse(sign * x, -k) == round(sign * x, -k)
      assert m.distant(sign * x) == 0
for x in (math.inf, -math.inf, math.nan):
  check(x, 2)
  for f in (m.whole, m.nearest):
    try:
      f(x)
    except (ValueError, OverflowError):
      pass
    else:
      raise AssertionError(x)
try:
  m.places(sys.float_info.max, -308)
except OverflowError:
  pass
else:
  raise AssertionError("expected rounding overflow")
limit = 1 << (16 * 1024 * 1024 * 8)
assert m.coarse(limit - 1, 1) == limit - 1
try:
  m.coarse(limit - 1, -1)
except OverflowError:
  pass
else:
  raise AssertionError("rounding up exceeds the integer size limit")
"#,
  );
}

#[test]
fn identifier_spelling_matches_both_unicode_positions_and_saved_calls() {
  check_import(
    include_str!("fixtures/identifiers.goo"),
    r#"
import gc, hashlib, sys
assert hasattr(m, "$match_str_isidentifier") == (sys.version_info[:2] < (3, 14))
for text in ("_", "a_2", "class", "e\u0301", "名", "\u1c899", "𠀀2"):
  assert m.valid(text) is True
for text in ("", "2nd", "\u0301e", "a\n", "a\0", "\ud800"):
  assert m.valid(text) is False
for n in (8189, 8190, 8191, 8192, 8193, 16384, 2000000):
  assert m.valid("x" * n + "\u0301𠀀2")
  assert not m.valid("x" * n + "𠀀" + "2" * 8192 + "-")
flags = bytearray(0x110000)
for cp in range(len(flags)):
  if not 0xd800 <= cp <= 0xdfff:
    flags[cp] = m.positions(cp)
assert hashlib.sha256(flags).hexdigest() == "969d3787c4678e3508f74fbe8c5872fe5416d4be2c96f0927e9957c2e19d5172"
held = [(i, m.saved(i)) for i in range(-12, 1024)]
gc.collect()
for i, f in held:
  assert m.read(f) is (i >= 0)
"#,
  );
}

#[test]
fn sampled_ranges_and_unicode_cursors_keep_only_retained_items() {
  check_import(
    include_str!("fixtures/sampling.goo"),
    r#"
import gc

def stats(rows):
  n = len(rows)
  first, last = (rows[0], rows[-1]) if n else (None, None)
  lo, hi = sorted((first, last)) if n else (None, None)
  total = 7 + (n * (first + last) // 2 if n else 0)
  fixed = (total + 2**31) % 2**32 - 2**31
  return (n, first, last, lo, hi,
    fixed, total, n > 1 or bool(first), 0 not in rows)

limit = 2**31 - 1
for r in [
  range(0), range(1), range(23), range(-18, 20, 2), range(23, -13, -3),
  range(-2**31, 1, 2), range(2**31 - 1, -2**31, -2**31),
  range(-2**31, limit, limit), range(limit, -2**31, -limit),
  range(limit), range(-1073741823, 1073741824),
]:
  for a in (1, 2, 3, 46341, limit):
    for b in (1, 2, 5, 46341, limit):
      for skip in (0, 1, 4, limit):
        for count in (0, 1, 5, limit):
          rows = r[::-a][skip:skip+count][::-b]
          assert m.stats(r, a, skip, count, b) == stats(rows), (r, a, skip, count, b)

s = "Aé海🌙e\u0301"
for step in (1, 2, 3, limit):
  for n in range(len(s) + 2):
    for every in (1, 2, 4, limit):
      for skip in (0, 1, 3, n):
        pairs = list(enumerate(zip(s[::step][::-1], range(n)), 1))
        expected = pairs[::-1][skip::every]
        assert m.paired(s, n, step, every, skip) == expected
s *= 1024
held = m.saved(s, 3)
gc.collect()
assert [m.read(f) for f in held] == list(s[::-3])
assert m.count(120000, 4) == 120000
assert m.count(120000, limit) == 1
"#,
  );
}

#[test]
fn formatted_fields_keep_unicode_width_captures_and_checked_output_limits() {
  check_formatted_fields(include_str!("fixtures/field_formats.goo"));
}

#[test]
fn format_calls_keep_unicode_width_captures_and_checked_output_limits() {
  check_formatted_fields(include_str!("fixtures/format_calls.goo"));
}

fn check_formatted_fields(source: &str) {
  check_import(
    source,
    r#"
import gc

for n in [0, 1, -1, -2**31, 2**31-1, 10**80, -10**80]:
  assert m.radices(n) == [format(n, s) for s in ('+013,d', '#019_b', '#_o', '0=+#15_X', '海>12x')]
for cp in [0, 32, 255, 0x8336, 0x1f319, 0x10ffff]:
  assert m.character(cp) == format(cp, "*^7c")
for cp in [-1, 0xd800, 0xdfff, 0x110000]:
  try:
    m.character(cp)
    assert False
  except (ValueError, OverflowError):
    pass
s = "e\u0301月🌙!"
assert m.clipped(s) == s[:3]
assert m.clipped(s + "x" * (1 << 24)) == s[:3]
crossing = "a" * 8191 + "🌙茶"
assert m.block(crossing) == crossing[:8192]
held = [m.saved(n, s) for n in range(-64, 64)]
gc.collect()
for n, f in enumerate(held, -64):
  expected = format(n, "+#010x") + " " + format(s, ".<9.4s")
  assert m.read(f) == "[" + expected.center(24) + "]"
assert m.exact("") == 4194304
assert m.wide("abc") == 4194305
for f, arg in [(m.wide, ""), (m.grouped, 1), (m.digits, 1 << 13421772)]:
  try:
    f(arg)
    assert False
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn real_fields_preserve_digits_and_bound_actual_output() {
  check_import(
    include_str!("fixtures/real_formats.goo"),
    r#"
import gc
import math
import sys

specs = ("0=+z14,.2f", ".3g", '#.0E', ".2%", '#.3', ".17G", "☀^10", ".1074f")
values = [0.0, -0.0, -0.05, 1.25, 1.35, 2.675, 9.995, 999.5, sys.float_info.max]
values += [5e-324, -5e-324, sys.float_info.min, math.nan, math.inf, -math.inf]
for exponent in (-308, -100, -5, -4, 0, 1, 2, 3, 5, 15, 16, 80, 308):
  x = float("1e" + str(exponent))
  values.extend([math.nextafter(x, 0.0), x, math.nextafter(x, math.inf)])
saved = []
for x in values:
  assert m.formats(x) == [format(x, spec) for spec in specs]
  assert m.compact(x) == format(x, ".1075g")
  saved.append((m.saved(x), format(x, "+z.1f")))
gc.collect()
for f, expected in saved:
  assert m.read(f) == expected
for n in [1, 2**53 + 1, 2**53 + 3, -(2**127), 2**1023]:
  assert m.amount(n) == format(n, ",.2f")
assert m.precise(1.0) == 1 << 24
assert m.too_many(math.inf) == 3
assert m.scaled(sys.float_info.max) == 4
assert m.padded(1.0) == 4194307
for f, arg in [
  (m.amount, 2**1024), (m.precise, -0.0), (m.too_many, 1.0),
  (m.scaled, 0.0), (m.padded, 0.0),
]:
  try:
    f(arg)
    assert False
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn complex_formats_bound_both_components_and_preserve_captures() {
  check_import(
    include_str!("fixtures/complex_formats.goo"),
    r#"
import gc
import math
import sys

values = [0.0, -0.0, 5e-324, -0.001, 1.25, 99.99, 1000.5, 1e-6]
values.extend([sys.float_info.max, -math.inf, math.inf, math.nan])
specs = (">12", "+z#", " .3", "🌙^15.2f", "+z14,.2f", "_.3G", '#.0e', " .17g")
held = []
for re in values:
  for im in values:
    z = complex(re, im)
    assert m.forms(z) == [format(z, spec) for spec in specs]
    assert m.short(z) == format(z, ".1075g")
    held.append((m.saved(re, im), format(z, "+z.1f")))
gc.collect()
for f, expected in held:
  assert m.read(f) == expected
assert m.long(1+2j) == 1 << 24
assert m.compact(2j) == 1 << 24
assert m.wide(1+2j) == 4194307
assert m.precise(complex(math.inf, -math.inf)) == "INF-INFj"
for f, arg in [
  (m.long, -1+2j), (m.wide, 2j), (m.compact, complex(-0.0, 2.0)),
  (m.precise, 2j), (m.precise, complex(math.inf, 0.0)),
]:
  try:
    f(arg)
    assert False
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn host_inputs_and_retained_snapshots_survive_indexed_updates() {
  check_import(
    include_str!("fixtures/indexed_updates.goo"),
    r#"
import gc

xs = [2**31-1, 5]
d = {2: 20, 1: 10}
data = bytearray(b"goo")
assert m.bump(xs, 0, 1) == [-2**31, 5]
assert list(m.add(d, 2, -4).items()) == [(2, 16), (1, 10)]
assert list(m.put(d, 3, 0).items()) == [(2, 20), (1, 10), (3, 0)]
assert m.patch(data, 0, 32) == b"Goo"
assert xs == [2**31-1, 5] and d == {2: 20, 1: 10} and data == b"goo"
held = [m.saved(n) for n in range(128)]
assert m.bins(120000) == [1875] * 64
gc.collect()
for n, f in enumerate(held):
  assert m.read(f) == ([f"input {n}", f"item {n}"], [f"input {n}!", f"done {n}"])
for f, args, error in [
  (m.bump, (xs, -1, 1), IndexError), (m.bump, ([], 0, 1), IndexError),
  (m.patch, (data, 0, 0xffff), ValueError), (m.add, (d, 7, 1), KeyError),
]:
  try:
    f(*args)
    assert False
  except error:
    pass
assert data == b"goo" and xs == [2**31-1, 5] and d == {2: 20, 1: 10}
"#,
  );
}

#[test]
fn integer_shift_and_power_assignments_match_native_arithmetic() {
  check_import(
    include_str!("fixtures/shift_assignments.goo"),
    r#"
for x in [-2**31, -31, -1, 0, 1, 31, 2**31-1]:
  for n in [-2**31, -33, -1, 0, 1, 31, 32, 33, 2**31-1]:
    assert m.left(x, n) == ((x << (n & 31)) + 2**31) % 2**32 - 2**31
    assert m.right(x, n) == x >> (n & 31)
huge = 1 << 140
for x in [-huge-1, -3, -1, 0, 1, 3, huge+1]:
  for n in [0, 1, 2, 7, 64, 199]:
    assert m.scale(x, n) == x << n
    assert m.reduce(x, n) == x >> n
    assert m.raise_to(x, n) == x ** n
  assert m.reduce(x, huge) == (-1 if x < 0 else 0)
assert m.scale(0, huge) == 0
assert m.raise_to(-1, huge+1) == -1
original = bytearray([255, 10])
assert m.high_bits(original, 4) == bytearray([15, 10])
assert original == bytearray([255, 10])
for operation in [m.scale, m.reduce, m.raise_to]:
  try:
    operation(1, -1)
    assert False
  except ValueError:
    pass
"#,
  );
}

#[test]
fn slice_assignment_matches_native_slices_and_preserves_host_inputs() {
  check_import(
    include_str!("fixtures/slice_assignment.goo"),
    r#"
import gc

base = bytearray(b"abcdefgh")
items = list(base)
for start in range(len(base) + 1):
  for end in range(start, len(base) + 1):
    for size in [0, 1, 3, 4, 5, len(base)]:
      replacement = bytes(range(size))
      raw = base.copy()
      raw[start:end] = replacement
      actual = m.patch(base, start, end, replacement)
      assert type(actual) is bytearray and actual == raw and actual is not base
      data = items.copy()
      data[start:end] = items[:size]
      value = m.edit(items, start, end, items[:size])
      assert type(value) is list and value == data and value is not items
view = m.clip(base, 1, 7)
assert isinstance(view, memoryview)
assert m.paste(base, 2, 5, view) == b"abbcdefgfgh"
assert m.edit(items, 2, 5, items) == list(b"ababcdefghfgh")
assert base == b"abcdefgh" and items == list(base) and view.tobytes() == b"bcdefg"
for start, end in [(-1, 0), (1, 0), (0, 9), (9, 9), (-2**31, 2**31-1)]:
  for f, args in [(m.edit, (items, start, end, [])), (m.paste, (base, start, end, view))]:
    try:
      f(*args)
      assert False
    except AssertionError as error:
      assert "invalid slice bounds" in str(error)
held = [m.saved(i) for i in range(64)]
assert m.churn(12000) == (list(range(11992, 12000)), b"ABCDEFGH")
gc.collect()
for i, f in enumerate(held):
  assert m.read(f) == ([f"item {i}", "old", "end"], [f"item {i}", f"copy {i}", f"new {i}", "end"])
"#,
  );
}

#[test]
fn value_search_matches_native_positions_and_uses_language_equality() {
  check_import(
    include_str!("fixtures/value_search.goo"),
    r#"
import gc

limits = [-2**31, -12, -6, -4, -1, 0, 1, 2, 3, 6, 7, 12, 2**31 - 1]
for xs in [[], [2], [2, 3, 0, 2, 1, 2]]:
  before = xs.copy()
  for key in [-1, 0, 1, 2, 3]:
    for start in limits:
      for end in limits:
        hits = m.occurrences(xs, key, start, end)
        assert type(hits) is int and hits == xs[start:end].count(key)
        if hits:
          pos = m.required(xs, key, start, end)
          assert type(pos) is int and pos == xs.index(key, start, end)
        else:
          try:
            m.required(xs, key, start, end)
          except ValueError:
            pass
          else:
            raise AssertionError((xs, key, start, end))
  assert xs == before
r = m.progression(-(2**31), 2**31 - 2, 2)
assert type(r) is range
for x in [r[0], r[2], r[-1]]:
  assert m.locate(r, x) == r.index(x)
try:
  m.locate(r, 1)
except ValueError:
  pass
else:
  raise AssertionError("a range miss must fail")
later = m.later(r, 2, r[0])
for x in [float("-inf"), float("nan"), 2.5, 2.0, -0.0, float(r[-1]), 1e100]:
  assert m.sampled(r, 2, x) == int(x.is_integer() and int(x) in r[::-2])
del r
gc.collect()
assert m.rows(30000) == 1 and m.read(later) == 1073741823
nan = float("nan")
assert m.equal_floats([nan, nan], nan) == 0
assert m.equal_floats([0.0, -0.0], 0.0) == 2
"#,
  );
}

#[test]
fn translation_uses_native_tables_snapshots_and_checked_output_sizes() {
  check_import(
    include_str!("fixtures/translation.goo"),
    r#"
import gc

def view(data):
  return memoryview(bytearray(b"*" + data + b"!"))[1:-1]

alphabet = "".join(chr(i) for i in range(6000)) + "🦀π"
target = alphabet[::-1]
mapping = m.text_map(alphabet, target, "π@")
native = str.maketrans(alphabet, target, "π@")
expected = [(k, "" if v is None else chr(v)) for k, v in native.items()]
assert type(mapping) is dict and list(mapping.items()) == expected
saved = m.save(alphabet, target)
mapping[0] = "new"
gc.collect()
assert m.read(saved, alphabet) == alphabet.translate(str.maketrans(alphabet, target))
assert m.lookup(mapping, 0) == "new"
names = {"🦀": "🦀🦀", "a": "", "\x00": "海"}
table = m.named(names)
names.clear()
assert list(table.items()) == [(129408, "🦀🦀"), (97, ""), (0, "海")]
for data in ["", "\x00a🦀", "a" * 8191 + "🦀" + "π" * 4096]:
  for changes in [mapping, table, {}, {-1: "x", 0xd800: "y", 1 << 25: "z"}]:
    assert m.apply(data, changes) == data.translate(changes)

ramp = bytes(range(256))
reverse = m.binary_map(ramp, ramp[::-1])
assert type(reverse) is bytes and reverse == ramp[::-1]
for data in [b"", b"\x00\xffab", ramp, ramp[::-1] * 32]:
  for delete in [b"", b"\x00\xff\x00", ramp]:
    expected = data.translate(reverse, delete)
    a = bytearray(data)
    out = m.array(a, reverse, bytearray(delete))
    assert type(out) is bytearray and out is not a and out == expected
    out.clear()
    assert a == data
    assert m.raw(data, reverse, delete) == expected
    copy = m.visible(view(data), view(reverse), view(delete))
    assert type(copy) is bytes and copy == expected
    assert m.strip(view(data), delete) == data.translate(None, delete)

limit = 16 * 1024 * 1024
chunk = "🦀" * 1024
source = "xy" * 4096
unused = "z" * (limit + 1)
for padding in [{}, {i: "a" for i in range(9)}]:
  rules = {120: chunk, 121: "", 122: unused, **padding}
  assert m.apply(source, rules) == chunk * 4096
  for text in [source + "!", source + "x", "z"]:
    try:
      m.apply(text, rules)
      raise AssertionError("expected output limit")
    except OverflowError:
      pass
assert m.apply(unused, {122: ""}) == ""
long = view(unused.encode())
assert m.strip(long, b"z") == b""
assert len(m.strip(long[:-1], b"")) == limit
for fn, args, error in [
  (m.strip, (long, b""), OverflowError),
  (m.raw, (b"", b"", b""), ValueError),
  (m.binary_map, (b"a", b""), ValueError),
  (m.text_map, ("ab", "x", "b"), ValueError),
  (m.text_map, ("\ud800", "a", ""), ValueError),
  (m.text_map, ("a", "\udfff", ""), ValueError),
  (m.named, ({"\ud800": ""},), ValueError),
]:
  try:
    fn(*args)
    raise AssertionError("expected invalid translation")
  except error:
    pass
"#,
  );
}

#[test]
fn get_default_matches_host_keys_indices_and_saved_branches() {
  check_import(
    include_str!("fixtures/get_default.goo"),
    r#"
import gc

lo = -(1 << 31)
hi = (1 << 31) - 1
data = [0, 11, lo, 27]
codes = {0: 0, 1: hi, hi: lo, lo: 11}
letters = "a🌙山\u0301"
view = memoryview(bytearray(b"x\x00\xff!y"))[1:-1]
for i in [lo, -1, *range(6), hi]:
  assert m.code(codes, i, -7) == codes.get(i, -7)
  for value, fn, other in [(data, m.item, 7), (letters, m.letter, "end"), (view, m.octet, -1)]:
    expected = value[i] if 0 <= i < len(value) else other
    assert fn(value, i, other) == expected
for step in [1, 2, 19, hi - 1, hi]:
  rows = range(hi)[::step]
  for i in [lo, -1, 0, 1, len(rows) - 1, len(rows), hi]:
    pair = (rows[i], hi - 1 - rows[i]) if 0 <= i < len(rows) else (-1, -1)
    assert m.pair(hi, step, i) == pair
    for skip in [0, 1, 11, hi - 1, hi]:
      values = range(hi)[skip::step][::-1]
      assert m.sample(hi, skip, step, i, -47) == (values[i] if 0 <= i < len(values) else -47)
callbacks = [m.save(17, k) for k in range(3)]
gc.collect()
values = [m.read(f) for f in callbacks]
del callbacks
gc.collect()
assert values == [[17, 18], [], [16]]
"#,
  );
}

#[test]
fn from_keys_exports_native_dictionaries_with_one_initializer() {
  check_import(
    include_str!("fixtures/from_keys.goo"),
    r#"
import gc
import math

xs = [(i * 41) % 257 - 128 for i in range(16000)]
counts = m.counts(xs, -7)
assert type(counts) is dict
assert list(counts.items()) == list(dict.fromkeys(xs, -7).items())
assert list(m.by_name(counts, "tag").items()) == list(dict.fromkeys(xs, "tag").items())
assert list(m.ranks(xs, -1)) == sorted(set(xs))
text = "茶🌕a🌕a\u0301"
flags = m.flags(text)
assert type(flags) is dict
assert list(flags.items()) == list(dict.fromkeys(text).items())
data = memoryview(bytearray(b"?\xffab\x00ba!"))[1:-1]
assert list(m.codes(data, "字").items()) == list(dict.fromkeys(reversed(data), "字").items())
n = (1 << 31) - 1
assert list(m.every(n, n - 5, 3).items()) == [(n - 2, n), (3, n)]
saved = m.save(xs, 90)
gc.collect()
assert list(saved) == list(counts)
assert all(f is saved[0] for f in saved.values())
rows = [m.apply(saved, k, k) for k in counts]
del saved
gc.collect()
assert rows == [[90, 91, k] for k in counts]
floats = [-0.0, 1.25, 0.0, math.inf, -math.inf, 1.25]
weights = m.weights(floats)
assert list(weights.items()) == list(dict.fromkeys(floats, 7).items())
assert math.copysign(1.0, next(iter(weights))) < 0
try:
  m.weights([math.nan])
except AssertionError as error:
  assert "NaN collection key" in str(error)
else:
  raise AssertionError("accepted NaN as a key")
"#,
  );
}

#[test]
fn dictionary_projections_are_stable_lists_and_length_needs_no_snapshot() {
  check_import(
    include_str!("fixtures/dictionary_projections.goo"),
    r#"
import gc
import tracemalloc

n = 16000
keys = [(i * 97) % n for i in range(n)]
values = [i % 7 - 2 for i in range(n)]
d = m.build(keys, values)
assert list(d.items()) == list(zip(keys, values))
tracemalloc.start()
for f in (m.key_length, m.value_length, m.entry_length):
  assert f(d) == n
assert m.slice_length(d, 4, 7) == len(keys[4::7])
peak = tracemalloc.get_traced_memory()[1]
tracemalloc.stop()
assert peak < 65536, peak
assert m.key_at(d, n - 1) == keys[-1]
assert m.total(d) == sum(values)
assert m.tagged(d, keys[-1]) is True
assert m.recorded(d, values[3], 3, 7) is True
assert m.recorded(d, values[2], 3, 7) is False
assert m.together(d, keys[-1], values[-1]) is True
assert m.together(d, keys[-1], values[-2]) is False
assert m.first_two(d) == sum(values[:2])
assert m.first_two({1: 8}) == 8
assert m.first_two({}) == -1
for count, step in [(0, 1), (3, 37), (n, 7), (n + 1, 1 << 30)]:
  wanted = values[count:][::-step]
  for i in [-1, 0, 1, len(wanted) - 1, len(wanted)]:
    assert m.sample(d, count, step, i, 42) == (wanted[i] if 0 <= i < len(wanted) else 42)
  assert m.select(d, count, step) == values[:count][::-step]
  assert m.pair(d, count, step) == list(zip(keys[::-1][count:], values[::step]))[::-1]
assert m.scan(d, 0, 2, keys[20]) == sum(max(0, v) for v in values[:20:2])
assert m.scan(d, 1, 3, -1) == sum(max(0, v) for v in values[1::3])

size, pairs = m.retain(d)
f = m.save(d)
d.clear()
gc.collect()
assert size == n and type(pairs) is list and pairs == list(zip(keys, values))
found, seen = m.recall(f)
del f
gc.collect()
assert type(found) is type(seen) is list
assert found == keys and seen == values
"#,
  );
}

#[test]
fn set_relations_check_native_inputs_without_expanding_a_range() {
  check_import(
    include_str!("fixtures/set_relations.goo"),
    r#"
import gc
import tracemalloc

def flags(s, data):
  return (s.issubset(data), s.issuperset(data), s.isdisjoint(data))

def coverage(s, r):
  common = sum(k in r for k in s)
  return (common == len(s), common == len(r), common == 0)

high = (1 << 31) - 1
low = -(1 << 31)
s = {0, 2, high - 1}
tracemalloc.start()
for r in (range(high), range(low, high, 3), range(high, low, low), range(0)):
  hits = m.wide(s, r.start, r.stop, r.step)
  assert hits == coverage(s, r) and all(type(v) is bool for v in hits)
  for n, k in [(0, 2), (1, 3), (high, 1), (0, high)]:
    assert m.sample(frozenset(s), r, n, k) == coverage(s, r[n:][::-k])
peak = tracemalloc.get_traced_memory()[1]
tracemalloc.stop()
assert peak < 65536, peak

data = memoryview(bytearray(b"~\x00a\xffa!"))[1:-1]
assert m.codes(frozenset(data), data) == (True, True, False)
assert m.letters({"", "エ", "🌜"}, "🌜エエ") == (False, True, False)
assert m.letters({"a🌜"}, "a🌜") == (False, False, True)
d = {0: 11, 2: 4, high - 1: 3}
assert m.mapping(frozenset(s), d) == flags(s, d)
assert m.column(s, d, 2) == flags(s, list(d.values())[::2])

keys = [(i * 29) % 509 for i in range(16000)]
other = set(keys)
check = m.save(keys)
gc.collect()
for values in ([], keys, keys + [-1], [-3, -3, -4], [1] * 2000):
  wanted = flags(other, values)
  assert m.lists(other, values) == wanted
  assert m.sets(other, frozenset(values)) == wanted
  assert m.read(check, values) == wanted
del check
gc.collect()
assert other == set(keys)
"#,
  );
}

#[test]
fn keyed_operators_keep_native_kinds_and_snapshot_inputs_for_callbacks() {
  check_import(
    include_str!("fixtures/keyed_operators.goo"),
    r#"
import gc

n = 12000
xs = list(range(-n // 2, n // 2))
ys = list(range(n))
a, b = set(xs), frozenset(ys)
parts = m.parts(a, b)
assert tuple(map(type, parts)) == (set, frozenset, set, frozenset)
assert parts == (a | b, b & a, a - b, b ^ a)
assert a == set(xs) and b == frozenset(ys)
assert m.compare(a, frozenset(parts[0])) == (False, True, True, False, False, True)
try:
  m.compare(a, parts[0])
  raise AssertionError("expected a frozenset")
except TypeError:
  pass
assert m.wide([-(2**31), 0, 2**31-1, 7, 7], [0, 7, 9]) == [-(2**31), -1, 0, 0, 9, 2**31-1]

left, right = m.table(xs, ys), m.table(ys, xs)
first, last, same = m.merge(left, right, -1, 42)
prior = left | {-1: 42}
assert list(first.items()) == list(prior.items())
assert list(last.items()) == list((prior | right).items()) and same is False
assert left == dict(zip(xs, ys)) and right == dict(zip(ys, xs))
saved = m.save(left, right, 0)
left.clear()
right.clear()
gc.collect()
before, after = m.recall(saved)
del saved
gc.collect()
base = {x: [y] for x, y in zip(xs, ys)} | {0: []}
new = base | {y: [x] for x, y in zip(xs, ys)}
assert list(before.items()) == list(base.items())
assert list(after.items()) == list(new.items())
assert before[-1] is after[-1]
assert before[0] is not after[0] and before[0] == []
    "#,
  );
}

#[test]
fn binary_operators_preserve_native_buffer_kinds_and_live_views() {
  check_import(
    include_str!("fixtures/binary_operators.goo"),
    r#"
import gc

raw = b"\x00\xffprefix"
data = bytearray(b"*data*")
wide = bytes(range(256)) * 513
for src in (b"", wide, bytearray(wide), data):
  with memoryview(src)[1:-1] as tail:
    a, b = m.append(raw, data, tail)
    assert type(a) is bytes and a == raw + tail
    assert type(b) is bytearray and b == data + tail and b is not data
    start, end = len(tail) // 3, len(tail) // 2
    label, line = m.decorate(tail, start, end, 3)
    assert type(label) is bytes and label == b">" + tail[start:end]
    assert type(line) is bytearray and line == b".../" + tail[start:end]
    b[0] = 0
    assert data == b"*data*" and tail == src[1:-1]

view, longer = m.duplicate(data, 1, 5)
assert view.obj is data and not view.readonly and view == b"*data*"
assert type(longer) is bytearray and longer == b"*data*data"
with memoryview(longer)[6:] as suffix:
  cb = m.save(data, suffix)
data[0] = 33
longer[6] = 33
view.release()
gc.collect()
a, b = m.recall(cb)
assert type(a) is bytes and a == b"=data"
assert type(b) is bytearray and b == b"*data*datadata"
try:
  m.append(raw, data, raw)
  raise AssertionError("expected a memoryview")
except TypeError:
  pass
"#,
  );
}

#[test]
fn nominal_union_tags_survive_structs_enums_and_widening_in_host_calls() {
  let pkg = Package::load("tests/fixtures/union_tags").unwrap();
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let data = python::emit_for(&program, support::python_version().parse().unwrap()).unwrap();
  check_bytecode_import(
    data,
    r#"
for tag, first in enumerate((True, False)):
  pair = m.tagged(first)
  assert pair == (tag, (tag + 1,))
  wide = m.widened(pair)
  assert wide == (tag + 1, (tag + 1,))
  assert m.read(wide) == 101 * (tag + 1)
  assert m.foreign(first) == (tag, (tag + 3,))
  assert m.nested(first) == (tag, ((tag + 5,),))
  assert m.event(first) == (tag, (1 - tag, tag + 7))
  seat = m.seats(first)
  assert seat == (tag, (tag + 9,))
  assert m.total(seat) == (19, 30)[tag]
assert m.read((0, -7)) == -7
for tag in (1, 2, 3):
  assert m.read((tag, (5,))) == 100 * tag + 5
assert m.total((0, (7,))) == 17
assert m.total((1, (7,))) == 27
"#,
  );
}

#[test]
fn append_context_exports_native_lists_and_distinct_byte_arrays() {
  check_import(
    include_str!("fixtures/append_context.goo"),
    r#"
import gc

for x in [0, 1, 32, 100, 127, 128, 255]:
  rows, old = m.packet(x, 255 - x)
  assert type(rows) is list and all(type(v) is bytearray for v in rows)
  assert type(old) is memoryview and old.obj is rows[0] and not old.readonly
  assert old == b"goo" + bytes([255 - x])
  assert rows[1] == bytes([x]) + old[1:]
  assert rows[1] is not rows[0]
  rows[1][0] = 42
  assert old[0] == 103
  next_rows = m.revise(rows[0], 2, x)
  assert next_rows == [old.tobytes() + bytes([x]), b"go" + bytes([x, 255 - x, x])]
  assert old[2] == 111
  old.release()

prefix = [0, -2147483648, 5]
read = m.save(prefix, 6, 2147483647)
prefix[2] = 77
gc.collect()
a, b = m.recall(read), m.recall(read)
assert a == b == [[], [0, -2147483648, 5, 6], [6, 2147483647]]
assert a is not b and a[1] is b[1] and a[2] is b[2]
"#,
  );
}

#[test]
fn extend_exports_native_snapshots_of_views_rows_and_escaped_values() {
  check_import(
    include_str!("fixtures/extend.goo"),
    r#"
import gc

huge = range(-2147483648, -1)
assert m.steps([-8], range(6, 0, -2)) == [-8, 6, 4, 2]
assert m.take_both(huge, range(3), 2) == [-2, -3, 2, 1]
assert m.letters(["g"], "éa茶🍐") == ["g", "🍐", "茶", "a", "é"]
point = (4, 5)
pairs = m.points([point], [2, 7], [6])
assert pairs == [point, (2, 6)] and pairs[0] is point
prefix = bytearray(b"<go>")
with memoryview(prefix)[1:3] as section:
  a = m.view_in(prefix, section)
  b = m.view_in(prefix, section[1:1])
  assert all(type(x) is bytearray for x in (a, b))
  assert a == b"<go>go" and b == prefix and b is not prefix
  assert m.byte_out([0], section) == [0, 103, 111]
  c = m.wide_in(prefix, [0, 128, 255])
  assert c == prefix + bytes([0, 128, 255])
  saved = m.remember(prefix, [0, 255])
  prefix[1] = 32
  assert a[1] == b[1] == c[1] == 103
gc.collect()
(one, two), view = m.recall(saved)
assert type(view) is memoryview and view.obj is one and not view.readonly
assert view == b"<go>" + bytes([0, 255])
assert type(two) is bytearray and two == one + one
two[0] = 42
assert one[0] == 60
for bad in [-1, 256, 2**80]:
  try:
    m.wide_in(prefix, [1, bad])
  except (OverflowError, ValueError, AssertionError):
    pass
  else:
    raise AssertionError(bad)
assert prefix == b"< o>"
"#,
  );
}

#[test]
fn checked_octets_return_native_python_types_and_keep_inputs_independent() {
  check_import(
    include_str!("fixtures/checked_octets.goo"),
    r#"
import gc

raw = [0, 65, 128, 255]
a, b = m.pack(raw), m.edit(raw)
assert type(a) is bytes and type(b) is bytearray and a == b == bytes(raw)
c, d = m.wide(raw), m.swap(raw)
assert type(c) is bytes and type(d) is bytearray and c == a == d[::-1]
saved = m.save(raw, 71)
raw[1] = 42
gc.collect()
array, view, text = m.load(saved)
assert type(array) is bytearray and type(text) is bytes
assert type(view) is memoryview and not view.readonly
assert array == bytes([71, 65, 128, 255]) and text == array[::-1]
assert view == bytes([0, 65, 128, 255]) == a == b == c
assert view.obj is not array
edit = m.change(array, 1, 90)
copy, original, more = m.duplicate(array), m.fixed(array), m.add_one(array, 0)
assert type(original) is bytes and type(copy) is bytearray and copy is not array
array[0] = 9
assert original == copy and edit == bytes([71, 90, 128, 255])
assert more == original + b"\0" and original == text[::-1]
assert m.window(view[1:], 2) == bytes([255, 65])
assert m.compact(range(256)) == bytes(range(255, -1, -1))
assert m.end(range(2147483647), 3) == b"\x02\x01\x00"
items = {1: 65, 0: 66, 255: 67}
assert m.signs(items) == int.from_bytes(bytes(items), "little", signed=True)
assert m.labels(items) == bytes(items)
assert m.row(items) == b"CBA"
assert m.labels({}) == b"" and m.signs({}) == 0
for bad in [-1, 256, -2**100, 2**100 + 42]:
  for call in [
    lambda: m.add_one(array, bad),
    lambda: m.change(array, 0, bad),
    lambda: m.wide([0, bad]),
    lambda: m.swap([bad]),
    lambda: m.signs({bad: 1}),
  ]:
    try:
      call()
    except (OverflowError, ValueError, AssertionError):
      pass
    else:
      raise AssertionError(bad)
assert array[0] == 9 and original[0] == 71
"#,
  );
}

#[test]
fn argument_context_keeps_distinct_captures_after_python_collection() {
  check_import(
    include_str!("fixtures/argument_context.goo"),
    r#"
import gc

samples = [(9, 0, 0), (-6, 17, 1), (17, -9, 11), (-2147483648, 3, 4096)]
saved = [m.series(*args) for args in samples]
gc.collect()
for first, step, count in reversed(samples):
  callback = saved.pop()
  a = m.recall(callback, 2)
  gc.collect()
  b = m.recall(callback, 3)
  del callback
  gc.collect()
  assert type(a) is list and type(b) is list and a is not b
  assert a == [first + k * step + 2 for k in range(count)]
  assert b == [first + k * step + 3 for k in range(count)]
"#,
  );
}

#[test]
fn iterable_join_returns_independent_python_buffers_and_unicode_text() {
  check_import(
    include_str!("fixtures/join.goo"),
    r#"
import gc

text = "A🌿é\0中"
sep = "·"
assert m.chars(text, sep) == sep.join(text)
assert m.stripe(text, 2, sep) == sep.join(text[::-2])
assert m.plain(["", text, ""], sep) == sep + text + sep
assert m.from_keys({"x": 1, "a": 2}, sep) == "x·a"
assert m.from_values({4: "x", 2: "a", 8: "b"}, sep) == "a·x"
mark = b"\xff"
data = bytearray(b"x\0Az")
view = memoryview(data)[1:][0:2]
empty = view[1:1]
divider = bytearray(b":")
parts = [(0, mark), (1, data), (2, view)]
fixed = m.views([empty, view, view[1:]], memoryview(divider))
direct = m.chunks(mark, data, view)
mixed = m.mixed(parts, divider)
result = m.window(parts, b"-", 2)
saved = m.save(text, parts, divider)
assert type(fixed) is type(result) is bytes
assert type(mixed) is type(direct) is bytearray
assert type(m.mixed([], divider)) is bytearray
assert m.mixed([(1, data)], divider) is not data
data[1] = divider[0] = 88
parts.clear()
gc.collect()
label, retained = m.load(saved)
assert type(retained) is bytearray and type(label) is str
assert label == sep.join(text)
assert mixed == direct == retained == b"\xff:x\0Az:\0A"
assert fixed == b":\0A:A" and result == b"\0A-x\0Az"
direct[0] = 42
assert mixed[0] == retained[0] == 255
assert view == b"XA"
"#,
  );
}

#[test]
fn byte_literal_transformations_return_editable_python_values() {
  check_import(
    include_str!("fixtures/binary_context.goo"),
    r#"
import gc

owner = bytearray(b"[ ab,c ]")
raw = memoryview(owner)[1:-1]
clean = m.clean(raw)
fields = m.fields(raw)
header = m.header(raw)
name, field = m.key(raw), m.field(raw)
saved = m.save(raw)
assert type(fields) is list and type(header) is tuple
assert all(type(v) is bytearray for v in [clean, *fields, *header, name, field])
assert owner == b"[ ab,c ]"
owner[2] = 90
gc.collect()
assert clean == b"AB,C" and name == b"Id" and field == b" ab,c "
assert fields == [b"id", b" ab", b"c "]
assert header == (b"name", b"=", b" ab,c ")
label, before, parts = m.load(saved)
assert type(label) is bytearray and type(before) is memoryview and not before.readonly
assert all(type(part) is bytearray for part in parts)
assert label == b"- ab,c ." and before == b"+ ab,c ."
assert before.obj is not label
assert parts == [b"id", b" ab,c "]
field[0] = parts[1][1] = label[2] = 88
assert header[2] == b" ab,c " and raw == b" Zb,c " and before == b"+ ab,c ."
for which in [b"", b"\0\xff", bytes(range(256))]:
  view = memoryview(which)
  assert m.clean(view) == which.strip().upper()
  assert m.fields(view) == (b"id," + which).rsplit(b",", 2)
  assert m.header(view) == (b"name=" + which).partition(b"=")
  assert m.field(view) == which
"#,
  );
}

#[test]
fn dictionary_lookup_callbacks_and_buffers_survive_collection() {
  check_import(
    include_str!("fixtures/dictionary_lookups.goo"),
    r#"
import gc

hit = m.choose(16000, 12345)
miss = m.choose(16000, -1)
shared = m.share(16000, 17)
gc.collect()
assert [m.recall(f, 0) for f in (hit, miss, shared)] == [12345 + 65, 121, 16000 + 65]
assert m.recall(hit, 1) == 12345 + 66
for i, expected in [(0, b"Tag"), (1, b"Box")]:
  a = m.tag(i)
  assert type(a) is bytearray and a == expected
  a[0] = 33
  gc.collect()
  assert m.tag(i) == expected
"#,
  );
}

#[test]
fn ascii_escapes_every_scalar_and_checks_expansion_before_precision() {
  check_import(
    include_str!("fixtures/ascii_display.goo"),
    r#"
import gc

def escaped(c):
  n = ord(c)
  if n < 128:
    return c
  if n <= 255:
    return "\\x%02x" % n
  if n <= 65535:
    return "\\u%04x" % n
  return "\\U%08x" % n

for start in range(0, 0x110000, 8192):
  text = "".join(chr(n) for n in range(start, start + 8192) if not 0xd800 <= n < 0xe000)
  expected = "".join(map(escaped, m.quoted(text)))
  assert m.escape(text) == expected

held = [m.saved("雪🌙" + str(i)) for i in range(512)]
gc.collect()
for i, fn in enumerate(held):
  assert m.read(fn) == '"\\u96ea\\U0001f319' + str(i) + '"'
edge = "🌙" * 1677721 + "ABCD"
assert m.size(edge) == 1 << 24
assert m.clipped(edge) == '"\\U0'
for fn in (m.size, m.clipped):
  try:
    fn(edge + "x")
    assert False
  except OverflowError:
    pass
"#,
  );
}

#[test]
fn inclusive_slice_windows_match_native_positions_and_preserve_the_last_stop() {
  check_import(
    include_str!("fixtures/inclusive_slices.goo"),
    r#"
import gc

text = "A月🌙éΣZ"
source = bytearray(b"012345")
for first in range(len(text)):
  for last in range(first, len(text)):
    end = last + 1
    s, raw, data, view, nums, rows = m.window(first, last)
    assert s == text[first:end]
    assert type(raw) is bytes and type(data) is bytearray
    assert view.readonly and raw == data == view.tobytes() == source[first:end]
    assert list(nums) == list(range(18, 1, -3))[first:end]
    assert nums.start == 18 - first * 3 and nums.step == -3
    assert nums.stop == (1 if end == 6 else 18 - end * 3)
    assert rows == list(range(11, 0, -2))[first:end]
    for items in [b"", b"a", b"longer text"]:
      expected = source.copy()
      expected[first:end] = items
      assert m.replace(source, first, last, items) == expected
      assert source == b"012345"

for first, last in [(-1, 0), (0, -1), (2, 1), (0, 6), (6, 6), (0, 2**31 - 1), (-2**31, 0)]:
  for fn, args in [(m.window, (first, last)), (m.replace, (source, first, last, b""))]:
    try:
      fn(*args)
      assert False
    except AssertionError as err:
      assert "invalid slice bounds" in str(err)
held = [m.saved(i) for i in range(256)]
gc.collect()
for i, f in enumerate(held):
  view, rows = m.read(f)
  assert not view.readonly and view.tobytes() == str(i).encode()
  assert rows == ["first", str(i), f"new {i}", "last"]
"#,
  );
}

#[test]
fn bounded_ranges_cross_the_host_boundary_as_native_ranges() {
  check_import(
    include_str!("fixtures/range_expressions.goo"),
    r#"
import gc

low = -(2**31)
high = 2**31 - 1
for a in (low, low+1, -5, -1, 0, 3, high-1, high):
  for b in (low, -1, 0, 1, high-2, high-1, high):
    for make, stop in ((m.open_end, b), (m.closed_end, b+1)):
      if stop > high or stop-a > high:
        try:
          make(a, b)
        except (OverflowError, AssertionError) as error:
          assert "range" in str(error)
        else:
          raise AssertionError((a, b, stop))
        continue
      r = make(a, b)
      assert type(r) is range and (r.start, r.stop, r.step) == (a, stop, 1)
      n = max(0, stop-a)
      exact = n * (a + stop - 1) // 2
      assert len(r) == n and m.total(r) == (exact + 2**31) % 2**32 - 2**31

items = m.intervals(12000)
gc.collect()
assert len(items) == 12000
for i, r in enumerate(items):
  assert type(r) is range and r == range(i, i+4)
"#,
  );
}

#[test]
fn tuple_sequences_keep_native_tuples_and_produce_list_slices() {
  check_import(
    include_str!("fixtures/tuple_sequences.goo"),
    r#"
import gc

values = (-(2**31), 2**31-1, 4, 5)
data = m.make(*values)
assert type(data) is tuple and data == values
assert m.size(data) == 4 and m.sum_tail(data) == -2147483640
for i, value in enumerate(data):
  assert m.at(data, i) == value and m.safe(data, i) == value
for i in (-2**31, -1, 4, 2**31-1):
  assert m.safe(data, i) == -1
  try:
    m.at(data, i)
  except IndexError:
    pass
  else:
    raise AssertionError(i)
part = m.cut(data)
assert type(part) is list and part == list(data[1:3])
saved = m.backwards(data)
assert type(saved) is list and saved == list(data[::-1])
rows = m.split_rows(12000)
gc.collect()
assert len(rows) == 12000
for i, row in enumerate(rows):
  assert type(row) is tuple and row == (f"a{i}", "=", f"b{i}")
field = m.select(rows, 7777, 2)
del rows
gc.collect()
assert field == "b7777"
"#,
  );
}

#[test]
fn sequence_insert_agrees_with_native_positions_and_retains_the_saved_snapshots() {
  check_import(
    include_str!("fixtures/insert.goo"),
    r#"
import gc

for pos in [-2147483648, -4, -2, -1, 0, 1, 3, 4, 2147483647]:
  items = [-2147483648, 0, 2147483647]
  data = bytearray([0, 127, 255])
  xs, raw = items.copy(), data.copy()
  with memoryview(raw) as prior:
    saved = m.remember(xs, raw, pos, 17, 128)
    assert xs == items and prior == data
  xs.clear()
  raw.clear()
  gc.collect()
  first, buf, view, last, revised = m.revise(saved, -1, -9, 3)
  assert type(first) is type(last) is list and first is not last
  assert type(buf) is type(revised) is bytearray and buf is not revised
  assert type(view) is memoryview and view.obj is buf and not view.readonly
  items.insert(pos, 17)
  data.insert(pos, 128)
  assert first == items and buf == data and view == data
  items.insert(-1, -9)
  data.insert(-1, 3)
  assert last == items and revised == data
  revised[0] ^= 255
  assert view[0] != revised[0]
  view.release()
"#,
  );
}

#[test]
fn tuple_concatenation_keeps_native_fields_and_their_references() {
  check_import(
    include_str!("fixtures/tuple_add.goo"),
    r#"
import gc

for n in [0, 1, 127, 255]:
  start = m.prefix(n)
  end = m.suffix(start[1], 5)
  joined = m.join(start, end)
  assert type(joined) is tuple and len(joined) == 4
  assert all(x is y for x, y in zip(joined, start + end))
  del start, end
  gc.collect()
  assert joined[0] == [n, n + 1]
  assert joined[1] == bytearray([n, 66, 67])
  assert joined[2].obj is joined[1] and bytes(joined[2]) == b"BC"
  assert m.read(joined) == 2 * n + 5 + 66
  joined[2].release()
  pair = (n, -n)
  assert m.duplicate(pair) == pair + pair
"#,
  );
}

#[test]
fn inferred_keyed_updates_keep_native_types_and_snapshots() {
  check_import(
    include_str!("fixtures/keyed_updates.goo"),
    r#"
import gc

for a, b, c, skip in [[1, 2, 3, 0], [2, 2, 3, 2], [1, 2, 1, 2], [-2147483648, 2147483647, 0, 5]]:
  read = m.remember(a, b, c, skip)
  gc.collect()
  first, second, active, frozen = m.recall(read)
  del read
  gc.collect()
  before = {a: [a, b], b: [b, c]}
  after = before.copy()
  after[a] = [c, a]
  after[c] = [c, b]
  after.pop(skip, None)
  assert type(first) is type(second) is dict and first is not second
  assert list(first.items()) == list(before.items())
  assert list(second.items()) == list(after.items())
  if b not in (a, c, skip):
    assert first[b] is second[b]
  assert type(active) is set and active == {a, b, c} - {skip}
  assert type(frozen) is frozenset and frozen == frozenset((c, a)) - {skip}
  original, view, latest = m.packets(a, b)
  expected = {a: b"go", b: b"hi"}
  assert list(original.items()) == list(expected.items())
  assert type(original[a]) is bytearray and view.obj is original[a]
  assert type(view) is memoryview and not view.readonly
  expected[a] = b"ok"
  assert list(latest.items()) == list(expected.items())
  latest[a][0] = 33
  assert bytes(view) == (b"hi" if a == b else b"go")
  view.release()
"#,
  );
}

#[test]
fn sequence_removal_preserves_host_inputs_and_their_nested_references() {
  check_import(
    include_str!("fixtures/sequence_remove.goo"),
    r#"
import gc

inner = [[1], [2], [1]]
out = m.nested(inner, [1])
assert out[0] is inner[1] and out[1] is inner[2]
assert inner == [[1], [2], [1]]
for key in [1, 2, 3, 255]:
  read = m.save(1, 2, 3, key)
  gc.collect()
  first, second = m.recall(read)
  del read
  gc.collect()
  expected = [1, 2, 3, 1]
  if key in expected:
    expected.remove(key)
  assert type(first) is type(second) is list and first is not second
  assert first == [1, 2, 3, 1] and second == expected
  assert m.subtract(first, key) == expected
  original, view, result = m.packet(1, 2, key)
  assert type(original) is type(result) is bytearray and original is not result
  assert view.obj is original and not view.readonly
  expected = bytearray([1, 2, 1])
  if key in expected:
    expected.remove(key)
  assert result == expected and m.drop_first(original, key) == expected
  result[0] ^= 1
  assert bytes(view) == original == bytearray([1, 2, 1])
  view.release()

limit = 16777216
data = bytearray(limit + 1)
data[-1] = 1
assert len(m.drop_first(data, 1)) == limit
try:
  m.drop_first(data, 2)
except AssertionError as error:
  assert "after removal" in str(error)
else:
  raise AssertionError("accepted an oversized result without a match")
"#,
  );
}

#[test]
fn tuple_repeat_keeps_native_references_to_all_source_fields() {
  check_import(
    include_str!("fixtures/tuple_repeat.goo"),
    r#"
import gc

for n in [0, 1, 127, 255]:
  pair = (n, -n)
  assert m.once(pair) is pair
  assert m.double(pair) == pair * 2
  part = m.phrase(n, 5)
  repeated = m.play(part)
  assert type(repeated) is tuple and len(repeated) == 12
  assert all(a is b for a, b in zip(repeated, part * 3))
  del part
  gc.collect()
  assert repeated[0] == [n, n + 1]
  assert repeated[1] == bytearray([n, 66, 67])
  assert repeated[10].obj is repeated[5] and bytes(repeated[6]) == b"BC"
  assert m.read(repeated) == 2 * n + 5 + 66
  repeated[2].release()
"#,
  );
}

#[test]
fn tuple_rest_returns_a_native_tuple_with_shared_fields() {
  check_import(
    include_str!("fixtures/tuple_rest.goo"),
    r#"
import gc

for n in [0, 1, 127, 255]:
  ticket = m.ticket(n, 5)
  assert m.whole(ticket) is ticket
  label = m.label(ticket)
  body = m.contents(ticket)
  assert type(body) is tuple and len(body) == 4
  assert all(a is b for a, b in zip(body, ticket[1:-1]))
  del ticket
  gc.collect()
  assert label == ("end",)
  assert body[0] == [n, n + 1]
  assert body[1] == bytearray([n, 66, 67])
  assert body[2].obj is body[1] and bytes(body[2]) == b"BC"
  assert m.read(body) == 2 * n + 5 + 66
  body[2].release()
assert m.choose((0, 0, 2, 3)) == (0, 2)
assert m.choose((1, 0, 2, 3)) == (2, 3)
assert m.choose((1, 1, 2, 3)) == (1, 1)
"#,
  );
}

#[test]
fn reduce_returns_one_option_and_keeps_the_selected_entry_alive() {
  check_import(
    include_str!("fixtures/reduce.goo"),
    r#"
import gc

assert m.subtract([]) is None
assert m.subtract([0]) == 0
assert m.subtract([8, 3, 2]) == 3
assert m.digest([3, 1, 5, 8, 1], 0, 2, 3) == (1, 1119)
assert m.total(100000) == 704982704
assert m.choose([]) is None
for n in [1, 5, 10000]:
  rows = m.entries(n, 100)
  chosen = m.choose(rows)
  winner = min(n - 1, 6)
  assert chosen is rows[winner]
  del rows
  gc.collect()
  assert bytes(chosen[1]) == bytes([winner, 65])
  assert m.read(chosen) == 165 + 2 * winner
  chosen[1].release()
"#,
  );
}

#[test]
fn scan_retains_every_entry_in_a_native_list() {
  check_import(
    include_str!("fixtures/scan.goo"),
    r#"
import gc

assert m.totals([], 7) == [7]
xs = [3, 1, 5, 8, 1]
assert m.totals(xs, 4) == [4, 7, 8, 13, 21, 22]
assert m.trail(xs, 0, 2, 3) == [(0, 1), (-5, 32), (-8, 997), (-9, 30910)]
assert xs == [3, 1, 5, 8, 1]
for n in [0, 1, 10000]:
  rows = m.log_entries(n, 70)
  assert type(rows) is list and len(rows) == n + 1
  gc.collect()
  for j, entry in enumerate(rows):
    assert entry[0] == j
    assert bytes(entry[1]) == bytes([j % 256, 65])
    assert m.read(entry) == j + 135 + j % 256
    entry[1].release()
"#,
  );
}

#[test]
fn predicate_windows_return_native_lists_with_original_entries() {
  check_import(
    include_str!("fixtures/predicate_windows.goo"),
    r#"
import gc

assert m.split([1, 2, 7, 3], 4) == ([1, 2], [7, 3])
assert m.picked([5, 6, 0, 7, 8, 9, 3], 0, 2, 4, 6) == [(5, 8)]
assert m.head("A🌍雪x") == "A🌍"
assert m.tail("a😀雪éb", 2) == "雪a"
assert m.page(2147483647) == [4, 5, 6]
for n, cut in [(0, 1), (1, 0), (2, 2), (10000, 7999)]:
  rows = m.entries(n, 70)
  a = m.before(rows, cut)
  b = m.after(rows, cut)
  assert type(a) is list and type(b) is list
  assert len(a) == min(cut, n) and len(a) + len(b) == n
  assert all(x is y for x, y in zip(a + b, rows))
  del rows
  gc.collect()
  for j, row in enumerate(a + b):
    assert m.read(row) == j + 135 + j % 256
    row[1].release()
"#,
  );
}

#[test]
fn tuple_arguments_preserve_views_and_closures_in_new_results() {
  check_import(
    include_str!("fixtures/tuple_arguments.goo"),
    r#"
import gc

assert m.snapshots(12, 7) == (12, 7, 19, 7, 12)
assert m.running([1, 5, 3], 10) == [10, 11, 16, 19]
for i in (0, 17, 255, 256, 9000):
  row = m.entry(i, 20)
  moved = m.move_by(row, 10)
  assert moved[0] == i + 10
  assert moved[1] is row[1] and moved[2] is row[2]
  del row
  gc.collect()
  assert bytes(moved[1]) == bytes([i % 256, 65])
  assert m.read(moved) == i + 95 + i % 256
  moved[1].release()
"#,
  );
}

#[test]
fn pairwise_shares_neighboring_entries_and_retains_their_fields() {
  check_import(
    include_str!("fixtures/pairwise.goo"),
    r#"
import gc

assert m.count(2147483647) == 2147483646
assert m.final_pairs(4) == [(2, 3), (1, 2), (0, 1)]
assert m.gaps([9, 1, 2, 3, 4, 5], 1, 2, 3) == [(3, 1), (5, 3)]
assert m.letters("a0雪1🌍", 2) == [("雪", "a"), ("🌍", "雪")]
for n in (0, 1, 2, 10000):
  rows = m.entries(n, 17)
  pairs = m.neighbors(rows)
  assert len(pairs) == max(0, n - 1)
  assert all(a is rows[i] and b is rows[i + 1] for i, (a, b) in enumerate(pairs))
  del rows
  gc.collect()
  for i, (a, b) in enumerate(pairs):
    assert m.read(a) == 82 + i + i % 256
    assert m.read(b) == 83 + i + (i + 1) % 256
    if i:
      assert pairs[i - 1][1] is a
"#,
  );
}
#[test]
fn tuple_truth_returns_native_booleans_and_preserves_filtered_entries() {
  check_import(
    include_str!("fixtures/tuple_truth.goo"),
    r#"
import gc

assert m.fields(0, 0) == (True, False, False)
assert m.fields(0, 4) == (True, True, False)
assert all(type(v) is bool for v in m.fields(3, 4))
for n in (0, 1, 2, 2147483647):
  assert m.has_pair(n) is (n > 1)
  assert m.every_pair(n) is True
  assert m.has_rows(n) is (n > 1)
rows = m.visits(10000)
kept = m.keep(rows)
assert kept is not rows and len(kept) == len(rows)
assert all(a is b for a, b in zip(kept, rows))
del rows
gc.collect()
for j, row in enumerate(kept):
  assert m.matches_visit(row, j) is True
  assert m.matches_visit(row, j + 1) is False
"#,
  );
}

#[test]
fn unzip_returns_native_lists_and_keeps_stored_objects_after_collection() {
  check_import(
    include_str!("fixtures/unzip.goo"),
    r#"
import gc

source = [4, 5, 6]
columns = m.sample(source, "水a🌍", 2, 3)
assert columns == ([4, 6], ["水", "🌍"])
assert source == [4, 5, 6]
empty = m.indices(0)
assert empty == ([], []) and empty[0] is not empty[1]
assert m.edges(2147483647) == ([2147483645, 2147483644], [2147483646, 2147483645])
rows = m.records(10000, 5)
columns = m.separate(rows)
assert type(columns) is tuple and len(columns) == 3
for j, column in enumerate(columns):
  assert type(column) is list and len(column) == len(rows)
  assert all(x is row[j] for x, row in zip(column, rows))
del rows
gc.collect()
for i in range(10000):
  assert m.score(columns, i) == 2 * i + 5
try:
  m.indices(2097153)
except AssertionError as error:
  assert "unzipped columns exceed the list element limit" in str(error)
else:
  raise AssertionError("accepted more than 4194304 output elements")
"#,
  );
}

#[test]
fn flatten_collects_native_objects_and_rejects_oversized_groups() {
  check_import(
    include_str!("fixtures/flatten.goo"),
    r#"
import gc

assert m.columns([5, 4, 7, 1], 2, 2) == [7, 1, 5, 4]
assert m.combine(3, 2) == [0, 1, 2, 0, 1]
assert m.adjacent(0) == []
groups = m.batches(10000, 31, 5)
entries = m.collect(groups)
assert type(entries) is list and len(entries) == 10000
assert all(a is b for a, b in zip(entries, (row for group in groups for row in group)))
del groups
gc.collect()
for i, entry in enumerate(entries):
  assert m.score(entry) == 2 * i + 5
for fn, args in ((m.adjacent, (2097154,)), (m.combine, (1, 2147483647))):
  try:
    fn(*args)
  except AssertionError as error:
    assert "flattened list exceeds the element limit" in str(error)
  else:
    raise AssertionError("accepted too many flattened elements")
"#,
  );
}

#[test]
fn user_defined_sources_retain_loop_captures_and_allow_early_exit() {
  check_import(
    include_str!("fixtures/iterable.goo"),
    r#"
import gc

xs = [4, 1, 7, 2]
out = m.select(xs, 3)
assert out == [4, 7] and xs == [4, 1, 7, 2]
assert m.first_after(2147483647, 2) == 3
assert m.first_after(3, 2) == -1
handlers = m.handlers(10000, 4)
gc.collect()
assert len(handlers) == 10000
for i, handler in enumerate(handlers):
  assert m.apply(handler, i) == i * 2 + 4
"#,
  );
}

#[test]
fn declared_patterns_unpack_host_slots_and_retain_callback_inputs() {
  check_import(
    include_str!("fixtures/fn_patterns.goo"),
    r#"
import gc

point = (3, 5)
assert m.shift(point, 7, (-1, 2), 9) == (2, 7)
items = [4, 3, 2]
saved = m.save(point, items, "tea🌿")
del point, items
gc.collect()
assert m.apply(saved, 2) == 17
"#,
  );
}

#[test]
fn typed_lambdas_retain_their_captures_and_return_to_the_caller() {
  check_import(
    include_str!("fixtures/lambda_results.goo"),
    r#"
import gc

items = [4, -9, 10]
read = m.reader(items, 2)
items.clear()
steps = m.steps(7, 10000)
gc.collect()
assert [m.read(read, i, -1) for i in range(-1, 4)] == [-1, 6, -1, 12, -1]
for i, f in enumerate(steps):
  assert m.apply(f, i) == 7 + 2 * i
  assert m.apply(f, -1) == 7
"#,
  );
}

#[test]
fn contextual_callbacks_keep_full_host_arity_and_capture_their_environment() {
  check_import(
    include_str!("fixtures/using.goo"),
    r#"
import gc

assert m.evaluate.__code__.co_argcount == 2
price = m.price(7)
handlers = m.handlers(8, 10000)
gc.collect()
assert m.evaluate(6, price) == 42
assert len(handlers) == 10000
for i, f in enumerate(handlers):
  assert m.evaluate(i, f) == 8 + i * 2
"#,
  );
}

#[test]
fn contextual_results_can_be_retained_function_values() {
  check_contextual_handlers(include_str!("fixtures/using_result.goo"));
}

#[test]
fn inferred_lambda_inputs_keep_captured_values_after_collection() {
  check_contextual_handlers(include_str!("fixtures/context_inputs.goo"));
}

#[test]
fn placeholders_preserve_the_types_and_captures_of_stored_callbacks() {
  check_contextual_handlers(include_str!("fixtures/type_holes.goo"));
}

#[test]
fn exhaustive_bindings_retain_values_across_collection() {
  check_contextual_handlers(include_str!("fixtures/exhaustive_bindings.goo"));
}

#[test]
fn default_types_preserve_stored_callbacks_and_their_environments() {
  check_contextual_handlers(include_str!("fixtures/type_defaults.goo"));
}

fn check_contextual_handlers(source: &str) {
  check_import(
    source,
    r#"
import gc

items = [1, -2, 9]
assert m.labels(items) == ['#1', '#-2', '#9']
steps = m.handlers(items, 7)
items.clear()
gc.collect()
assert [m.apply(f, 2) for f in steps] == [10, 7, 18]
"#,
  );
}

#[test]
fn python_objects_keep_identity_attributes_and_call_order() {
  check_import(
    r#"
    use python::PyObject as Object;
    use python::math::{sqrt as root, pi};
    use python::builtins as py;
    use python::collections::Counter;

    pub fn identity(obj: Object) -> Object { obj }
    pub fn last(obj: Object) -> Object { obj[-1] }
    pub fn same(obj: Object) -> Object {
      let alias = identity(obj);
      alias.append(42);
      alias
    }
    pub fn apply(obj: Object) -> Object {
      obj.make(obj.mark("first"), y: obj.mark("second"), x: obj.mark("third"))
    }
    pub fn saved(obj: Object) -> Object {
      let method = obj.mark;
      method("saved")
    }
    pub fn factory(f: Object) -> Object { f()(order: 3) }
    pub fn count(obj: Object) -> int {
      let counts = Counter(obj);
      counts.update(["red"]);
      int(counts["red"])
    }
    pub fn sum_tensor(obj: Object) -> Object { obj.sum(dim: 1) }
    pub fn update(obj: Object) -> Object { obj.get("absent", true) }
    pub fn wrapped(obj: Object) -> i32 { i32(obj) }
    pub fn converted(obj: Object) -> (int, str, bool, complex) {
      (int(obj), str(obj), bool(obj), complex(obj))
    }
    pub fn constants() -> (float, float) { (float(root(9)), float(pi)) }
    pub fn load() -> Object { py::dict(x: 1, y: [2, 3]) }
    pub fn failure() -> Object { root(-1.0) }
    pub fn capture(obj: Object) -> [Object] { [1, 2].map(n => obj(n)) }
    pub fn repr(x: i32) -> i32 { x }
    pub fn show(obj: Object) -> str { str([obj]) }
    "#,
    r#"
import math
events = []

class Trace:
  @property
  def make(self):
    events.append("lookup")
    return lambda arg, **kwargs: (arg, list(kwargs.items()))

  def mark(self, name):
    events.append(name)
    return name

  def sum(self, dim):
    return self, dim

obj = Trace()
data = [obj]
assert m.identity(obj) is obj
assert m.last(data) is obj
assert m.same(data) is data and data[-1] == 42
assert m.apply(obj) == ("first", [("y", "second"), ("x", "third")])
assert events == ["lookup", "first", "second", "third"]
assert m.saved(obj) == "saved" and events[-1] == "saved"
assert m.factory(lambda: dict) == {"order": 3}
assert m.count(["red", "red", "blue"]) == 3
assert m.sum_tensor(obj) == (obj, 1)
assert m.update({}) is True
assert m.wrapped(4294967297) == 1
assert m.converted(42) == (42, "42", True, 42 + 0j)
assert m.constants() == (3.0, math.pi)
assert m.load() == {"x": 1, "y": [2, 3]}
assert m.capture(lambda x: obj) == [obj, obj]
assert m.show("x") == "['x']"
try:
  m.failure()
except ValueError:
  pass
else:
  raise AssertionError("lost the original Python exception")
"#,
  );
}

#[test]
#[ignore = "requires CPU PyTorch in the selected CPython environment"]
fn causal_epoch_client() {
  let temp = tempdir().unwrap();
  let native = cfg!(all(target_os = "linux", target_endian = "little"))
    && std::env::var_os("GOO_TEST_NATIVE").is_some();
  training::module(temp.path(), "causal_epoch", native);
  training::module(temp.path(), "byte_predictor", native);
  let check = |root: &std::path::Path| {
    for client in ["tests/causal_epoch.py", "tests/byte_predictor.py"] {
      let status = Command::new(python::interpreter())
        .env("CUDA_VISIBLE_DEVICES", "")
        .args(["-I", client])
        .arg(root)
        .status()
        .unwrap();
      assert!(status.success(), "{client}");
    }
  };
  check(temp.path());
  if native {
    check(&temp.path().join("ext"));
  }
}

#[test]
#[ignore = "requires CPU PyTorch with Gloo and local loopback sockets"]
fn causal_epoch_data_parallel() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let native = cfg!(all(target_os = "linux", target_endian = "little"))
    && std::env::var_os("GOO_TEST_NATIVE").is_some();
  training::module(root, "rotary_lm", native);
  training::module(root, "causal_epoch", native);
  let mut cmd = Command::new(python::interpreter());
  cmd.args(["-I", "-u", "tests/parallel_epoch.py"]).arg(root);
  if native {
    cmd.arg(root.join("ext"));
  }
  assert!(cmd.status().unwrap().success());
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_training() {
  run_byte_lm(false);
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_streaming() {
  run_data_pipeline("streaming");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_resume() {
  run_data_pipeline("resume");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_deterministic() {
  run_data_pipeline("deterministic");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_evaluation() {
  run_data_pipeline("evaluation");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_shards() {
  run_data_pipeline("shards");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_token_ids() {
  run_data_pipeline("token_ids");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_loss_layout() {
  run_data_pipeline("loss_layout");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_dimensions() {
  run_data_pipeline("transformer");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_windows() {
  run_data_pipeline("windows");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_accumulation() {
  run_data_pipeline("accumulation");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_learning_rate() {
  run_data_pipeline("learning_rate");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_generation() {
  run_data_pipeline("generation");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_saved_vocabulary() {
  run_data_pipeline("saved_vocabulary");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_gradient_norm() {
  run_data_pipeline("gradient_norm");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_best_validation() {
  run_data_pipeline("best_validation");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_collation() {
  run_data_pipeline("collation");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_recomputation() {
  run_data_pipeline("recompute");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_causal_attention() {
  run_data_pipeline("causal_attention");
}

#[test]
#[ignore = "requires CPU PyTorch with Gloo and permission to use local loopback"]
fn byte_lm_data_parallel() {
  run_data_pipeline("data_parallel");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_standalone_model() {
  run_data_pipeline("standalone_model");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_fine_tune() {
  run_data_pipeline("fine_tune");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_record_score() {
  run_data_pipeline("record_score");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_epoch_selection() {
  run_data_pipeline("epoch_selection");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_low_rank() {
  run_data_pipeline("low_rank");
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn byte_lm_adapter_files() {
  run_data_pipeline("adapter_files");
}

fn default_dimensions(cmd: &mut Command) -> &mut Command {
  cmd
    .env_remove("GOO_LEARNING_RATE")
    .env_remove("GOO_WARMUP_STEPS")
    .env_remove("GOO_DECAY_END")
    .env_remove("GOO_MIN_LEARNING_RATE")
    .env_remove("GOO_CONTEXT")
    .env_remove("GOO_BATCH_SIZE")
    .env_remove("GOO_MICRO_BATCH_SIZE")
    .env_remove("GOO_BPE_VOCAB")
    .env_remove("GOO_MAX_GRAD_NORM")
    .env_remove("GOO_BEST_STATE")
    .env_remove("GOO_ACTIVATION_CHECKPOINTING")
    .env_remove("GOO_DETERMINISTIC")
    .env_remove("GOO_ATTENTION")
    .env_remove("GOO_TIE_EMBEDDINGS")
    .env_remove("GOO_WIDTH")
    .env_remove("GOO_HEADS")
    .env_remove("GOO_LAYERS")
    .env_remove("GOO_FF_WIDTH")
}

fn run_data_pipeline(suite: &str) {
  let pkg = Package::load("workloads/byte_lm").unwrap();
  let program = pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
  let temp = tempdir().unwrap();
  let path = temp.path().join("byte_lm.pyc");
  fs::write(
    &path,
    python::emit_for(&program, support::python_version().parse().unwrap()).unwrap(),
  )
  .unwrap();
  let mut reference = Command::new(python::interpreter());
  default_dimensions(&mut reference)
    .arg("-I")
    .arg(format!("tests/{suite}.py"))
    .arg(&path);
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  let executable = if std::env::var_os("GOO_TEST_NATIVE").is_some() {
    let extension_client = matches!(
      suite,
      "evaluation"
        | "deterministic"
        | "token_ids"
        | "loss_layout"
        | "transformer"
        | "windows"
        | "accumulation"
        | "learning_rate"
        | "generation"
        | "saved_vocabulary"
        | "gradient_norm"
        | "best_validation"
        | "collation"
        | "recompute"
        | "causal_attention"
        | "data_parallel"
        | "standalone_model"
        | "fine_tune"
        | "record_score"
        | "adapter_files"
    );
    if matches!(suite, "resume" | "epoch_selection" | "low_rank") || extension_client {
      let ops = Package::load("workloads/train_ops")
        .unwrap()
        .check()
        .unwrap();
      let extension = goolang::native::emit_extension(&ops, "train_ops").unwrap();
      fs::write(temp.path().join("train_ops.so"), extension).unwrap();
    }
    if extension_client {
      let extension = goolang::native::emit_extension(&program, "byte_lm").unwrap();
      fs::create_dir(temp.path().join("ext")).unwrap();
      fs::write(temp.path().join("ext/byte_lm.so"), extension).unwrap();
    }
    Some(goolang::native::compile(&program).unwrap())
  } else {
    None
  };
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  if let Some(path) = &executable {
    reference.arg(path);
  }
  assert!(reference.status().unwrap().success());
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
#[ignore = "requires PyTorch, CPython development files and Clang"]
fn byte_lm_training_with_kernels() {
  run_byte_lm(true);
}

fn run_byte_lm(kernels: bool) {
  let pkg = Package::load("workloads/byte_lm").unwrap();
  let program = pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
  let temp = tempdir().unwrap();
  let path = temp.path().join("byte_lm.pyc");
  let input = temp.path().join("corpus.txt");
  let checkpoint = temp.path().join("weights.pt");
  fs::write(
    &input,
    "Bright stars shine across the sky. 星星\n".repeat(4),
  )
  .unwrap();
  fs::write(
    &path,
    python::emit_for(&program, support::python_version().parse().unwrap()).unwrap(),
  )
  .unwrap();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".to_owned());
  let mut bytecode = Command::new(python::interpreter());
  bytecode.arg("-P").arg(&path);
  let mut reference = Command::new(python::interpreter());
  reference
    .args(["-P", "tests/byte_lm.py"])
    .arg(&path)
    .arg(&device)
    .arg(&checkpoint);
  if kernels {
    let ops = Package::load("workloads/train_ops")
      .unwrap()
      .check()
      .unwrap();
    let extension = if device == "cuda" || device.starts_with("cuda:") {
      goolang::native::emit_cuda_extension(&ops, "train_ops")
    } else {
      goolang::native::emit_extension(&ops, "train_ops")
    };
    fs::write(temp.path().join("train_ops.so"), extension.unwrap()).unwrap();
    reference.env("PYTHONPATH", temp.path());
  }
  let train = |cmd: &mut Command, output: &std::path::Path| {
    if kernels {
      cmd.env("PYTHONPATH", temp.path());
    }
    default_dimensions(cmd)
      .env("GOO_MODEL", if kernels { "kernel" } else { "default" })
      .env("GOO_CUDA_GRAPH", "0")
      .env("GOO_TIMING", "0")
      .env("GOO_OPTIMIZER", "adamw")
      .env_remove("GOO_SAMPLER")
      .env_remove("GOO_SEED")
      .env_remove("GOO_CORPUS_FORMAT")
      .env_remove("GOO_RESUME")
      .env_remove("GOO_SAVE_STATE")
      .env_remove("GOO_SAVE_EVERY")
      .env_remove("GOO_VOCAB_SIZE")
      .env_remove("GOO_LOSS_LAYOUT")
      .env_remove("GOO_EVAL_CORPUS")
      .env_remove("GOO_EVAL_EVERY")
      .env("GOO_CORPUS", &input)
      .env("GOO_CHECKPOINT", output)
      .env("GOO_STEPS", "16")
      .env("GOO_DEVICE", &device)
      .output()
      .unwrap()
  };
  let run = train(&mut bytecode, &checkpoint);
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  let report = String::from_utf8_lossy(&run.stdout);
  let (_, probe) = report.split_once("fixed batch loss ").expect("loss report");
  let (first, last) = probe.trim().split_once(" -> ").unwrap();
  assert!(
    last.parse::<f64>().unwrap() < first.parse::<f64>().unwrap(),
    "{report}"
  );
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  if std::env::var_os("GOO_TEST_NATIVE").is_some() {
    let executable = goolang::native::compile(&program).unwrap();
    let native_checkpoint = temp.path().join("native.pt");
    let native = train(&mut Command::new(&executable), &native_checkpoint);
    assert!(
      native.status.success(),
      "{}",
      String::from_utf8_lossy(&native.stderr)
    );
    assert_eq!(native.stdout, run.stdout);
    reference.arg(native_checkpoint);
  }
  if kernels {
    reference.arg("--kernels");
  }
  let status = reference.status().unwrap();
  assert!(status.success());
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
#[ignore = "requires Clang with NVPTX, CPython development files and PyTorch with CUDA"]
fn cuda_graph_training() {
  let temp = tempdir().unwrap();
  let dir = temp.path();
  let model = Package::load("workloads/byte_lm").unwrap().check().unwrap();
  let ops = Package::load("workloads/train_ops")
    .unwrap()
    .check()
    .unwrap();
  let native = goolang::native::compile(&model).unwrap();
  fs::write(
    dir.join("byte_lm.pyc"),
    python::emit_for(&model, support::python_version().parse().unwrap()).unwrap(),
  )
  .unwrap();
  fs::write(
    dir.join("train_ops.so"),
    goolang::native::emit_cuda_extension(&ops, "train_ops").unwrap(),
  )
  .unwrap();
  let status = default_dimensions(&mut Command::new(python::interpreter()))
    .args(["-I", "-Werror::UserWarning", "tests/replay.py"])
    .arg(dir)
    .arg(&native)
    .status()
    .unwrap();
  assert!(status.success());
}
