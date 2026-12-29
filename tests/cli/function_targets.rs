//! Per-function execution in a Python build (RFC 0315).

use super::*;
use goolang::{Package, python};
use serde_json::Value;

const GUIDE: &str = include_str!("../../rfcs/0315-function-targets.md");
#[cfg(all(bundled_native_runtime, bundled_wasm_host))]
const FIXTURE: &str = include_str!("../fixtures/function_targets.goo");

#[test]
fn reject_invalid_declarations_even_when_unused() {
  for (source, reason) in [
    ("#[target(tilelang)] fn t() {}", "`#[kernel(tile)]`"),
    ("#[target(python)] fn t() {}", "ordinary functions"),
    ("#[target(wasm)] #[target(native)] fn t() {}", "duplicate"),
    (
      "#[target(native)] #[test] fn t() {}",
      "ordinary package function",
    ),
    (
      "#[kernel(tile)] #[target(native)] fn t() {}",
      "ordinary package function",
    ),
    (
      "#[target(native)] const N: i32 = 1;",
      "ordinary package function",
    ),
    (
      "#[target(native)] multi fn inc(x: i32) -> i32 { x }",
      "ordinary package function",
    ),
    ("#[target(wasm)] fn id<T>(x: T) -> T { x }", "non-generic"),
    (
      "#[target(native)] fn id(x: i32) -> i32 = math::id;",
      "Goo body",
    ),
    (
      "#[target(native)] fn id(x: bytearray) -> bytearray { x }",
      "cannot cross",
    ),
    (
      "#[target(wasm)] fn bad(v: [(str, PyObject)]) {}",
      "cannot cross",
    ),
    ("#[target(wasm)] fn bad(x) { x }", "cannot cross"),
    ("#[target(wasm)] fn bad() { println(7); }", "host I/O"),
    (
      "#[target(wasm)] fn bad(x: str) { #try(int(x)); }",
      "exception handler",
    ),
    (
      "#[target(wasm)] fn bad() { work(); } fn work() { sys::version; }",
      "Python operation",
    ),
    (
      "#[target(wasm)] fn bad() { work(); } fn work() { let f = other; f(); } #[target(native)] fn other() {}",
      "`#[target(native)]` function through `other`",
    ),
    (
      "#[target(native)] fn bad() { other(); } #[target(wasm)] fn other() {}",
      "cannot use a `#[target(wasm)]`",
    ),
    (
      "#[target(native)] fn bad((x, y): PyObject, a: PyObject = x) -> PyObject { a }",
      "destructured Python input",
    ),
  ] {
    let package = Package::single(format!("use python::{{PyObject, sys}};\n{source}"));
    let error = package.check().expect_err(source);
    let message = package.render(&error);
    assert!(
      message.to_lowercase().contains(&reason.to_lowercase()),
      "{source}: {message}"
    );
  }
}

#[test]
fn keep_placement_on_the_same_declaration_at_each_stage() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "pipeline.goo", rfc_sample(GUIDE, "goo"));
  for args in [
    &["hir", "pipeline.goo"][..],
    &["mir", "--json", "pipeline.goo"],
    &["ir", "pipeline.goo"],
  ] {
    let data: Value = serde_json::from_str(&success(root, args)).unwrap();
    let functions = data["functions"].as_array().unwrap();
    for (name, target) in [("score", "native"), ("classify", "wasm")] {
      let f = functions.iter().find(|f| f["name"] == name).unwrap();
      assert_eq!(f["target"], target);
    }
    assert!(
      functions
        .iter()
        .find(|f| f["name"] == "main")
        .unwrap()
        .get("target")
        .is_none()
    );
  }
  let mir = success(root, &["mir", "pipeline.goo"]);
  assert!(mir.contains("#[target(wasm)]\nfn classify("));
  assert!(mir.contains("#[target(native)]\nfn score("));
  for mode in ["check", "build", "run"] {
    fails(
      root,
      &[mode, "pipeline.goo", "-t", "wasm"],
      "--target python",
    );
    if goolang::native::check_host().is_ok() {
      fails(
        root,
        &[mode, "pipeline.goo", "-t", "native"],
        "--target python",
      );
    }
  }
  if goolang::native::check_host().is_ok() {
    fails(
      root,
      &["check", "pipeline.goo", "-t", "extension"],
      "--target python",
    );
    #[cfg(bundled_wasm_host)]
    assert_eq!(success(root, &["run", "pipeline.goo"]), "42\n");
  } else {
    fails(root, &["check", "pipeline.goo"], "the native target");
  }
}

#[test]
fn standalone_backends_accept_their_own_functions_and_drop_unreachable_ones() {
  let tmp = tempdir().unwrap();
  for (target, dead) in [("wasm", "native"), ("native", "wasm")] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    write(
      tmp.path(),
      "prog.goo",
      &format!(
        "
      #[target({dead})] fn unused() {{}}
      fn main() {{ println(inc(41)); }}
      #[target({target})] fn inc(x: i32) -> i32 {{ x + 1 }}
    "
      ),
    );
    assert_eq!(
      success(tmp.path(), &["run", "prog.goo", "-t", target]),
      "42\n"
    );
  }
  let program = Package::single("#[target(native)] fn dead() {} pub fn live() {}")
    .check()
    .unwrap();
  assert!(
    python::bundle_for(&program, python::Version::default())
      .unwrap()
      .companions
      .is_empty()
  );
}

#[cfg(all(bundled_native_runtime, bundled_wasm_host))]
#[test]
fn mixed_tests_callbacks_default_arguments_and_python_imports() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "mixed.goo", FIXTURE);
  let program = Package::single(FIXTURE).check().unwrap();
  assert!(python::emit(&program).unwrap_err().contains("bundle_for"));
  let (bytes, listing) = python::inspect(&program, python::Version::default()).unwrap();
  for suffix in [".native.so", ".wasm.so"] {
    assert!(bytes.windows(suffix.len()).any(|w| w == suffix.as_bytes()));
  }
  for (name, call) in [("tokenize", "$native.f"), ("classify", "$wasm")] {
    let f = listing.iter().find(|f| f.name == name).unwrap();
    assert!(f.body.contains(call), "{}", f.body);
  }
  success(root, &["check", "mixed.goo"]);
  success(
    root,
    &["build", "mixed.goo", "-t", "pyi", "-o", "mixed.pyi"],
  );
  let stub = fs::read_to_string(root.join("mixed.pyi")).unwrap();
  assert!(stub.contains("def tokenize(text: str) -> list[int]"));
  assert!(!stub.contains("$native") && !stub.contains("_goo_wasm"));
  let output = success(root, &["test", "mixed.goo"]);
  assert!(output.contains("2 passed, 0 failed"), "{output}");
  fails(
    root,
    &["test", "mixed.goo", "-t", "native", "--list"],
    "--target python",
  );
  let out = Command::new(GOO)
    .args([
      "--python-version",
      support::python_version(),
      "test",
      "mixed.goo",
      "-t",
      "python",
      "--filter",
      "portable",
    ])
    .current_dir(root)
    .env("GOO_CLANG", root.join("unused"))
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  assert!(!root.join("build").exists());
  run_python_client(
    root,
    "python",
    "mixed",
    "mixed.goo",
    include_str!("../fixtures/function_targets.py"),
  );
}

#[cfg(all(bundled_native_runtime, bundled_wasm_host))]
#[test]
fn libraries_are_required_siblings_of_the_requested_output() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "pipeline.goo", rfc_sample(GUIDE, "goo"));
  let output = "custom build/pipeline.pyc";
  let args = ["build", "pipeline.goo", "-o", output];
  write(root, output, "previous");
  fs::create_dir(root.join(format!("{output}.wasm.so"))).unwrap();
  fails(root, &args, "output is a directory");
  assert_eq!(fs::read_to_string(root.join(output)).unwrap(), "previous");
  assert!(!root.join(format!("{output}.native.so")).exists());
  fs::remove_dir(root.join(format!("{output}.wasm.so"))).unwrap();
  success(root, &args);
  let run = || {
    Command::new(python::interpreter())
      .args(["-I", "-S"])
      .arg(root.join(output))
      .output()
      .unwrap()
  };
  let out = run();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  assert_eq!(out.stdout, b"42\n");
  for suffix in [".native.so", ".wasm.so"] {
    let lib = root.join(format!("{output}{suffix}"));
    assert!(fs::read(&lib).unwrap().starts_with(b"\x7fELF"));
    fs::rename(&lib, root.join("missing")).unwrap();
    let out = run();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(suffix));
    fs::rename(root.join("missing"), lib).unwrap();
  }
}

#[cfg(all(bundled_native_runtime, bundled_wasm_host))]
#[test]
fn modules_and_packages_can_have_the_same_guest_export_names() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  for (name, n) in [("a", 1), ("b", 2)] {
    let package = root.join(name);
    write(
      &package,
      "Goo.toml",
      &format!("[package]\nname = '{name}'\n"),
    );
    write(
      &package,
      "src/scale.goo",
      &format!("#[target(native)] pub fn step(x: i32) -> i32 {{ x * {n} }}"),
    );
    write(
      &package,
      "src/add.goo",
      &format!("#[target(wasm)] pub fn step(x: i32) -> i32 {{ x + {n} }}"),
    );
    write(
      &package,
      "src/main.goo",
      "pub fn result(x: i32) -> i32 { add::step(scale::step(x)) }",
    );
    success(
      root,
      &["build", name, "-t", "python", "--out-dir", "modules"],
    );
  }
  let script = r#"
import sys
sys.path.insert(0, "modules")
import a, b
assert a.result(9) == 10
assert b.result(9) == 20
assert a.result(4) == 5
assert getattr(b, "scale::step")(7) == 14
assert getattr(b, "add::step")(7) == 9
assert "_goo_wasm" not in sys.modules and "_goo_native" not in sys.modules
"#;
  let out = Command::new(python::interpreter())
    .current_dir(root)
    .args(["-I", "-S", "-c", script])
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
}
