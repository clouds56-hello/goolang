use super::*;

const GUIDE: &str = include_str!("../../rfcs/0310-native-bindings.md");

fn archive(dir: &Path, source: &str) {
  write(dir, "stats.cpp", source);
  for (tool, args) in [
    (
      "clang++",
      &["-std=c++17", "-O2", "-fPIC", "-c", "stats.cpp"][..],
    ),
    ("ar", &["rcs", "libstats.a", "stats.o"][..]),
  ] {
    let output = Command::new(tool)
      .args(args)
      .current_dir(dir)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{tool}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
}

#[test]
fn guide_checks_without_loading_the_library_and_links_on_demand() {
  let tmp = tempdir().unwrap();
  let root = tmp.path().join("package with spaces");
  write(&root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  write(&root, "src/main.goo", rfc_sample(GUIDE, "rust"));
  fails(&root, &["check"], "cannot link native binding");
  success(&root, &["check", "-t", "native"]);
  let ir = success(&root, &["ir"]);
  assert!(ir.contains("\"Native\"") && ir.contains("I32Slice"));
  assert!(!ir.contains("libstats.a") && !ir.contains(&*root.to_string_lossy()));
  assert!(success(&root, &["mir"]).contains("float = native.stats::total_i32"));
  for target in ["wasm", "python", "both"] {
    for verb in ["check", "build"] {
      fails(&root, &[verb, "-t", target], "cannot link native binding");
    }
  }
  write(&root, "prior", "keep");
  fails(
    &root,
    &["build", "-t", "native", "-o", "prior"],
    "missing native archive",
  );
  assert_eq!(fs::read_to_string(root.join("prior")).unwrap(), "keep");
  archive(&root, rfc_sample(GUIDE, "cpp"));
  assert_eq!(
    success(&root, &["run", "-t", "native"]),
    rfc_sample(GUIDE, "text")
  );
  write(
    &root,
    "src/main.goo",
    r#"
fn total(values: [i32]) -> float = native::stats::total_i32;
#[target(native)]
fn sum_rows(values: [i32]) -> float { total(values) }
fn main() { println(sum_rows([3, 4, 5])); }
"#,
  );
  assert_eq!(
    success(&root, &["run", "-t", "python"]),
    rfc_sample(GUIDE, "text")
  );
  write(
    &root,
    "src/main.goo",
    r#"
fn dead() -> i32 = native::stats::unavailable;
fn main() { println(8); }
"#,
  );
  for target in ["native", "python", "wasm"] {
    assert_eq!(success(&root, &["run", "-t", target]), "8\n");
  }
}

#[test]
fn declarations_and_call_sites_are_checked_before_linking() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  for (source, reason) in [
    (
      "fn f(x: int) -> i32 = native::stats::f;",
      "unsupported native parameter type `int`",
    ),
    (
      "fn f() -> [i32] = native::stats::f;",
      "unsupported native result type",
    ),
    (
      "fn f(x: [bool]) = native::stats::f;",
      "unsupported native parameter type",
    ),
    (
      "fn f() -> Result<float, str> = native::stats::f;",
      "a native Result requires",
    ),
    ("fn f(x) = native::stats::f;", "explicit parameter types"),
    (
      "fn f<T>(x: T) = native::stats::f;",
      "a native binding requires",
    ),
    (
      "fn f(x: i32 = 2) = native::stats::f;",
      "a native binding requires",
    ),
    ("fn f() = native::missing::f;", "unknown native library"),
    ("fn f() = native::stats::长度;", "ASCII identifier"),
    (
      "fn f(x: i32) = native::stats::f; fn main() { f(true); }",
      "expected i32, found bool",
    ),
    (
      "pub fn a() -> bool = native::stats::f; pub fn b() -> i32 = native::stats::f;",
      "conflicting native bindings",
    ),
    (
      "pub fn a() -> bool = native::stats::f; pub fn b() -> Result<bool, i32> = native::stats::f;",
      "conflicting native bindings",
    ),
  ] {
    write(root, "src/main.goo", source);
    fails(root, &["check", "-t", "native"], reason);
  }
  for path in ["", "lib.so", "/tmp/stats.a", "-lm"] {
    let manifest = rfc_sample(GUIDE, "toml").replace("libstats.a", path);
    write(root, "Goo.toml", &manifest);
    fails(root, &["check"], "requires a relative .a archive path");
  }
  write(
    root,
    "Goo.toml",
    &rfc_sample(GUIDE, "toml").replace("stats =", "fn ="),
  );
  fails(root, &["check"], "invalid native library name");
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  write(
    root,
    "src/main.goo",
    "use python::math as native; fn root(x: float) -> float = native::sqrt; fn main() { println(root(4.0)); }",
  );
  assert_eq!(success(root, &["run", "-t", "python"]), "2.0\n");
}

#[test]
fn archive_symbols_are_scoped_to_the_declaring_package() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let lib = root.join("lib");
  write(
    root,
    "Goo.toml",
    &format!(
      "{}\n[dependencies]\nother = {{ path = 'lib' }}\n",
      rfc_sample(GUIDE, "toml")
    ),
  );
  write(&lib, "Goo.toml", rfc_sample(GUIDE, "toml"));
  write(
    &lib,
    "src/inner.goo",
    "pub fn value(x: i32) -> i32 = native::stats::compute;",
  );
  write(
    root,
    "src/main.goo",
    r#"
use other::value;
fn main() { println(value(-4), local(1.25), same(2.0)); }
fn local(x: float) -> float = native::stats::compute;
fn same(x: float) -> float = native::stats::compute;
"#,
  );
  archive(
    root,
    r#"extern "C" double compute(double x) { return 2 * x; }"#,
  );
  fails(root, &["build", "-t", "native"], "missing native archive");
  archive(&lib, r#"extern "C" int compute(int x) { return x - 1; }"#);
  assert_eq!(success(root, &["run", "-t", "native"]), "-5 2.5 4.0\n");
  write(
    root,
    "src/main.goo",
    r#"
use other::value;
fn local(x: float) -> float = native::stats::compute;
pub fn combine(x: i32) -> float { local(float(value(x))) }
"#,
  );
  success(root, &["build", "-t", "native", "-o", "libcombined.so"]);
  let names = Command::new("nm")
    .current_dir(root)
    .args(["-D", "--defined-only", "-P", "libcombined.so"])
    .output()
    .unwrap();
  assert!(names.status.success());
  let exported = String::from_utf8(names.stdout).unwrap();
  assert!(exported.contains("goo_fn_combine "));
  for name in exported
    .lines()
    .filter_map(|line| line.split_ascii_whitespace().next())
  {
    assert!(
      matches!(
        name,
        "goo_fn_combine"
          | "goo_live"
          | "goo_size"
          | "goo_alloc"
          | "goo_data"
          | "goo_collect"
          | "goo_release"
          | "goo_reset"
      ),
      "unexpected export {name}"
    );
  }
  write(&lib, "Goo.toml", "[package]\nname='other'\n");
  fails(root, &["check"], "unknown native library `stats`");
}

#[test]
fn missing_symbols_and_data_cannot_resolve_as_functions() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  archive(root, r#"extern "C" { int count = 8; }"#);
  for (symbol, message) in [
    ("exit", "exit"),
    ("count", "does not define function `count`"),
  ] {
    write(
      root,
      "src/lib.goo",
      &format!("pub fn f() -> i32 = native::stats::{symbol};"),
    );
    for host in ["native", "extension"] {
      fails(root, &["build", "-t", host], message);
    }
  }
}

#[test]
fn calls_preserve_arguments_side_effects_and_result_status() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  archive(
    root,
    r#"
#include <cstdint>
#include <cstddef>
#include <vector>
static int32_t count = 0;
static std::vector<int32_t> initial = {3, 5, -42};
extern "C" {
  void reset() { count = 0; }
  int32_t next() { return ++count; }
  bool ordered(int32_t a, int32_t b) { return a < b; }
  int32_t first(const uint8_t *p, size_t n) { return n ? p[0] : -1; }
  int32_t sum(const int32_t *p, size_t n, double scale, bool enabled, double *out) {
    if (!enabled) return -19;
    *out = 0;
    for (size_t i = 0; i < n; ++i) *out += scale * p[i];
    return 0;
  }
  int32_t accept(bool valid) { return valid ? 0 : 42; }
  int32_t present(int32_t n, bool *out) { *out = n != 0; return 0; }
  int32_t answer(int32_t *out) { *out = initial.empty() ? 0 : initial.back(); return 0; }
}
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"
fn reset() = native::stats::reset;
fn next() -> i32 = native::stats::next;
fn ordered(a: i32, b: i32) -> bool = native::stats::ordered;
fn first(b: bytes) -> i32 = native::stats::first;
fn scaled(xs: [i32], scale: float, ok: bool) -> Result<float, i32> = native::stats::sum;
fn accept(valid: bool) -> Result<(), i32> = native::stats::accept;
fn present(n: i32) -> Result<bool, i32> = native::stats::present;
fn answer() -> Result<i32, i32> = native::stats::answer;

fn propagate(ok: bool) -> Result<float, i32> {
  scaled([-4, 1], 1.5, ok)! + 1.0
}

#[test]
fn values() {
  assert(ordered(next(), next()));
  assert(!ordered(b: next(), a: next()));
  assert(next() == 5);
  reset();
  assert(next() == 1);
  assert(first(b"") == -1 && first(b"\xff\x00") == 255);
  assert(scaled([], 1.5, true) == Result::Ok(0.0));
  assert(propagate(true) == Result::Ok(-3.5));
  assert(propagate(false) == Result::Err(-19));
  assert(accept(true).is_ok() && accept(false) == Result::Err(42));
  assert(present(1) == Result::Ok(true) && present(0) == Result::Ok(false));
  assert(answer() == Result::Ok(-42));
  let saved = first;
  assert(saved(b"ABC") == 65);
}
"#,
  );
  for target in ["python", "wasm"] {
    fails(root, &["test", "-t", target], "cannot link native binding");
  }
  assert!(success(root, &["test", "-t", "native"]).contains("1 passed"));
}

#[test]
fn python_references_keep_identity_and_reject_invalid_native_results() {
  if std::env::var_os("GOO_TEST_NATIVE").is_none() {
    return;
  }
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  // Deliberately violate each return rule in isolation. These test symbols
  // use only the stable CPython ABI and never access the object layout.
  archive(
    root,
    r#"
extern "C" {
  struct _object;
  using PyObject = _object;
  void Py_IncRef(PyObject *);
  void PyErr_SetObject(PyObject *, PyObject *);
  extern PyObject *PyExc_LookupError;
  PyObject *identity(PyObject *x) { Py_IncRef(x); return x; }
  PyObject *oops() { return nullptr; }
  PyObject *both(PyObject *e) {
    PyErr_SetObject(PyExc_LookupError, e);
    return identity(e);
  }
  double fail_number(PyObject *e) {
    PyErr_SetObject(PyExc_LookupError, e);
    return 0.0;
  }
}
"#,
  );
  write(
    root,
    "src/lib.goo",
    r#"
use python::PyObject;
use python::collections::Counter;
pub fn identity(x: PyObject) -> PyObject = native::stats::identity;
pub fn checked(x: PyObject) -> Counter = native::stats::identity;
pub fn oops() -> PyObject = native::stats::oops;
pub fn both(e: PyObject) -> PyObject = native::stats::both;
pub fn fail_number(e: PyObject) -> float = native::stats::fail_number;
pub fn caught(e: PyObject) -> bool { fail_number(e).#try().is_err() }
"#,
  );
  run_python_client(
    root,
    "extension",
    "refs",
    ".",
    r#"
import sys
from collections import Counter
sys.path.insert(0, ".")
import refs

def fails(kind, call, *args):
  try:
    call(*args)
  except kind as exc:
    return exc
  raise AssertionError(call)

x = Counter("abc")
count = sys.getrefcount(x)
for i in range(500):
  assert refs.identity(x) is x and refs.checked(x) is x
assert sys.getrefcount(x) == count
fails(TypeError, refs.checked, [])
assert "NULL" in str(fails(SystemError, refs.oops))
e = LookupError("from native code")
assert refs.caught(e)
assert fails(LookupError, refs.both, e) is e
assert fails(LookupError, refs.fail_number, e) is e
assert refs.identity(x) is x
"#,
  );
}

#[test]
#[ignore = "requires the packages/native release archives, NumPy and Polars"]
fn native_science_against_python() {
  let project = Path::new(env!("CARGO_MANIFEST_DIR"));
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let standalone = Command::new(GOO)
    .current_dir(project)
    .env("GOO_PYTHON", root.join("absent"))
    .env("GOO_PYTHON_CONFIG", root.join("absent"))
    .args(["test", "packages/native/polars", "-t", "native"])
    .output()
    .unwrap();
  assert!(
    standalone.status.success(),
    "{}",
    String::from_utf8_lossy(&standalone.stderr)
  );
  assert!(String::from_utf8_lossy(&standalone.stdout).contains("2 passed"));
  success(project, &["test", "packages/native/numpy", "-t", "native"]);
  let output = success(
    project,
    &["run", "examples/native_statistics", "-t", "native"],
  );
  assert_eq!(output, "median 240.0 tokens/s\nfitted 224.0 tokens/s\n");
  for package in ["numpy", "polars"] {
    let input = format!("packages/native/{package}");
    let module = format!("goo_native_{package}.so");
    success(
      project,
      &[
        "build",
        &input,
        "-t",
        "extension",
        "-o",
        root.join(module).to_str().unwrap(),
      ],
    );
  }
  let client = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args([
      "-I",
      "-X",
      "dev",
      "-c",
      include_str!("../fixtures/native_statistics.py"),
    ])
    .output()
    .unwrap();
  assert!(
    client.status.success(),
    "{}",
    String::from_utf8_lossy(&client.stderr)
  );
}

#[test]
fn managed_native_objects_keep_aliases_and_release_dead_intermediates() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0311-native-objects.md");
  write(root, "Goo.toml", rfc_sample(guide, "toml"));
  write(root, "src/main.goo", rfc_sample(guide, "rust"));
  success(root, &["check", "-t", "native"]);
  for target in ["python", "wasm"] {
    fails(root, &["build", "-t", target], "cannot link native binding");
  }
  archive(root, rfc_sample(guide, "cpp"));
  assert_eq!(
    success(root, &["run", "-t", "native"]),
    rfc_sample(guide, "text")
  );
  let ir = success(root, &["ir"]);
  assert!(ir.contains("Resource") && !ir.contains(&*root.to_string_lossy()));
  archive(
    root,
    r#"
#include <cstdint>
#include <cstddef>
#include <numeric>
#include <new>
struct Num { double n; };
static int live;
extern "C" {
  void release(Num *p) { delete p; --live; }
  int32_t alive() { return live; }
  double get(Num *p) { return p->n; }
  int32_t set(Num *p, int32_t i, double x) {
    if (i != 0) return 2;
    p->n = x;
    return 0;
  }
  int32_t make(const double *x, size_t n, Num **out) {
    if (!n) return 1;
    *out = new (std::nothrow) Num {std::accumulate(x, x + n, 0.0)};
    if (!*out) return 7;
    ++live;
    return 0;
  }
  double add(Num *const *x, size_t count) {
    double s = 0;
    for (size_t i = 0; i < count; i++) s += x[i]->n;
    return s;
  }
  struct Text { const uint8_t *ptr; size_t n; };
  Text last(const Text *s, size_t n) { return n ? s[n - 1] : Text {nullptr, 0}; }
  Text echo(const uint8_t *ptr, size_t n) { return Text {ptr, n}; }
}
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"
type Num = native::math::release;
#[native(status)]
fn make(x: [float]) -> Num = native::math::make;
fn get(x: Num) -> float = native::math::get;
fn add(xs: [Num]) -> float = native::math::add;
fn echo(value: str) -> str = native::math::echo;
fn last(xs: [str]) -> str = native::math::last;
fn alive() -> i32 = native::math::alive;

#[native(status)]
fn update(x: Num, index: i32, value: float) = native::math::set;

impl Num {
  #[property]
  pub fn size(self) -> i32 { 1 }

  #[property]
  pub fn value(self) -> float { get(self) }

  #[protocol(getitem)]
  fn item(self, i: i32) -> float { assert(i == 0); get(self) }

  #[protocol(setitem)]
  fn store(self, i: i32, v: float) { update(self, i, v); }

  #[protocol(ge)]
  fn test_ge(self, x: i32) -> str { if get(self) >= float(x) { "high" } else { "low" } }

  #[protocol(mul)]
  fn scale(self, x: float) -> Num { make([get(self) * x]) }
}

fn main() {
  let x = make([4.5, 7.0]);
  let y = x;
  assert(x is y && x == y);
  assert(x is not (make([11.5])));
  assert(get(x) == 11.5);
  assert(add([x, y]) == 23.0);
  assert(make([]).#try(ValueError).is_err());
  assert(echo("abc\x00你好") == "abc\x00你好");
  for i in 0..1000 {
    assert(get(make([float(i)])) == float(i));
  }
  assert(x.size == 1 && x.value == 11.5);
  y[0] = 4.0;
  assert(x[0] == 4.0 && (y >= 4) == "high" && (x >= 5) == "low");
  assert((y * 2.0).value == 8.0);
  assert(update(y, 1, 9.0).#try(IndexError).is_err());
  assert(last(["alpha", "β\x00γ"]) == "β\x00γ" && last([]) == "");
  assert(alive() < 64);
  println(get(y));
}
"#,
  );
  assert_eq!(success(root, &["run", "-t", "native"]), "4.0\n");
}

#[test]
fn native_resource_bindings_reject_forged_values_and_bad_signatures() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", rfc_sample(GUIDE, "toml"));
  let header = "type A = native::stats::drop_a; type B = native::stats::drop_b; ";
  for (case, reason) in [
    ("fn main() { let invalid = A {}; }", "cannot be constructed"),
    (
      "type Bad<T> = native::stats::drop_bad;",
      "cannot have type parameters",
    ),
    (
      "type Bad = native::other::release;",
      "unknown native library",
    ),
    (
      "pub fn f(a: A) = native::stats::drop_a;",
      "cannot be called directly",
    ),
    (
      "pub fn f(a: A) = native::stats::go; pub fn g(b: B) = native::stats::go;",
      "conflicting native bindings",
    ),
    (
      "pub fn f() -> A = native::stats::go; pub fn g() -> B = native::stats::go;",
      "conflicting native bindings",
    ),
    (
      "pub fn f(a: A, b: B) -> bool { a is b }",
      "expected A, found B",
    ),
    ("#[native(status)] fn f() {}", "requires a native function"),
    (
      "#[native(status)] fn f() -> Result<i32, i32> = native::stats::f;",
      "without `#[native(status)]`",
    ),
  ] {
    write(root, "src/main.goo", &format!("{header}{case}"));
    fails(root, &["check", "-t", "native"], reason);
  }
}

#[test]
fn two_packages_can_share_one_native_archive_and_object_type() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nmaker={path='maker'}\nreader={path='reader'}",
  );
  write(
    root,
    "src/main.goo",
    "use maker::make; use reader::read; fn main() { println(read(make(7))); }",
  );
  for package in ["maker", "reader"] {
    let dep = if package == "reader" {
      "[dependencies]\nmaker={path='../maker'}"
    } else {
      ""
    };
    write(
      root,
      &format!("{package}/Goo.toml"),
      &format!("[package]\nname='{package}'\n[native]\nlocal='../libstats.a'\n{dep}"),
    );
  }
  write(
    root,
    "maker/src/new.goo",
    r#"
pub type Cell = native::local::release;
pub fn make(value: i32) -> Cell = native::local::make;
"#,
  );
  write(
    root,
    "reader/src/input.goo",
    "use maker::Cell; pub fn read(cell: Cell) -> i32 = native::local::read_cell;",
  );
  archive(
    root,
    r#"
static int cells = 0;
extern "C" {
  int *make(int value) { ++cells; return new int(value); }
  void release(int *p) { --cells; delete p; }
  int read_cell(int *p) { return cells == 1 ? *p : -1; }
}
"#,
  );
  assert_eq!(success(root, &["run", "-t", "native"]), "7\n");
}
