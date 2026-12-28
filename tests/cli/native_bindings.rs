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
      "fn f(x: [float]) = native::stats::f;",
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
