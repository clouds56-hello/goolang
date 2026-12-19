use goolang::{Package, native};
use std::{fs, process::Command};
use tempfile::tempdir;

const GOO: &str = env!("CARGO_BIN_EXE_goo");
const GUIDE: &str = include_str!("../rfcs/0145-numerical-kernels.md");
mod support;

fn section(fence: &str) -> &'static str {
  GUIDE
    .split_once(fence)
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0
}

#[test]
fn kernels_are_checked_before_linking() {
  for (decl, reason) in [
    (
      "fn foo(x: float) -> float { x }",
      "invalid kernel signature",
    ),
    (
      "pub fn foo(x: i32) -> float { float(x) }",
      "invalid kernel signature",
    ),
    ("pub fn foo() -> float { 1.0 }", "invalid kernel signature"),
    (
      "pub fn foo(x: float) -> bool { x > 1.0 }",
      "invalid kernel signature",
    ),
    (
      "pub fn foo(x: float = 1.0) -> float { x }",
      "invalid kernel signature",
    ),
    (
      "pub multi fn foo(x: float) -> float { x }",
      "invalid kernel signature",
    ),
    (
      "pub fn foo(x: float) -> float { println(x); x }",
      "unsupported operation",
    ),
    (
      "pub fn foo(x: float) -> float { x / x }",
      "unsupported operation",
    ),
    (
      "pub fn foo(x: float) -> float { [x][0] }",
      "unsupported operation",
    ),
    (
      "pub fn foo(x: float) -> float { while false {} x }",
      "loops",
    ),
    ("pub fn foo(x: float) -> float { foo(x) }", "recursive"),
    (
      "pub fn foo(x: float) -> float { bar(x) } fn bar(x: float) -> float { x }",
      "only other kernels",
    ),
    (
      "pub fn foo(x: float) -> float { bar(x) } #[kernel] pub fn bar(x: float) -> float { foo(x) }",
      "recursive",
    ),
    ("const X: float = 0.0;", "requires a function"),
  ] {
    let pkg = Package::single(format!("#[kernel] {decl}"));
    let err = pkg.test_suite("unselected").err().expect(decl);
    assert!(
      pkg.render(&err).contains(reason),
      "{decl}: {}",
      pkg.render(&err)
    );
  }
  let ordinary = Package::single("pub fn foo(x: float) -> float { x }")
    .check()
    .unwrap();
  assert!(
    native::check_ptx(&ordinary)
      .unwrap_err()
      .contains("#[kernel]")
  );
}

#[test]
fn kernels_follow_package_scope_and_ordinary_scalar_rules() {
  let temp = tempdir().unwrap();
  let path = temp.path().join("updates.goo");
  fs::write(&path, section("```rust\n")).unwrap();
  for name in ["wasm", "python", "native"] {
    if name == "native" && native::check_host().is_err() {
      continue;
    }
    let out = Command::new(GOO)
      .args([
        "test",
        "-t",
        name,
        "--python-version",
        support::python_version(),
      ])
      .arg(&path)
      .output()
      .unwrap();
    assert!(
      out.status.success(),
      "{name}: {}",
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
  }
  let program = Package::load("workloads/train_ops")
    .unwrap()
    .check()
    .unwrap();
  assert_eq!(
    program
      .functions
      .iter()
      .filter(|f| f.public && f.kernel)
      .count(),
    4
  );
  assert!(native::check_ptx(&program).is_ok());

  let output = temp.path().join("previous");
  fs::write(&output, "unchanged").unwrap();
  for args in [["-t", "ptx"], ["-t", "extension"]] {
    let out = Command::new(GOO)
      .arg("build")
      .args(args)
      .args(if args[1] == "extension" {
        &["--cuda"][..]
      } else {
        &[]
      })
      .arg(&path)
      .arg("-o")
      .arg(&output)
      .env("GOO_CLANG", "absent-goo-clang")
      .output()
      .unwrap();
    assert!(!out.status.success());
    assert_eq!(fs::read_to_string(&output).unwrap(), "unchanged");
  }
  let fail = Command::new(GOO)
    .args(["build", "-t", "wasm", "--cuda"])
    .arg(&path)
    .output()
    .unwrap();
  assert!(!fail.status.success());
  assert!(String::from_utf8_lossy(&fail.stderr).contains("--target extension"));
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
fn contiguous_buffers_and_scalar_broadcasts_through_c() {
  let temp = tempdir().unwrap();
  let pkg = Package::load("workloads/train_ops").unwrap();
  let path = temp.path().join("libtrain.so");
  fs::write(&path, native::emit(&pkg.check().unwrap()).unwrap()).unwrap();
  let exe = temp.path().join("host");
  let build = Command::new(std::env::var_os("GOO_CLANG").unwrap_or_else(|| "clang".into()))
    .arg("tests/fixtures/kernel_host.c")
    .arg(path)
    .arg("-o")
    .arg(&exe)
    .output()
    .unwrap();
  assert!(
    build.status.success(),
    "{}",
    String::from_utf8_lossy(&build.stderr)
  );
  assert!(Command::new(exe).status().unwrap().success());
}

#[test]
#[ignore = "requires Clang with LLVM NVPTX support"]
fn ptx_entries_follow_kernel_declaration_order_independently() {
  let guide = section("```rust\n");
  let second =
    "#[kernel] pub fn score(a: float, b: float) -> float { abs(clipped_step(a, b, 0.25)) }";
  let ptx = |source| {
    let program = Package::single(source).check().unwrap();
    native::emit_ptx(&program).unwrap()
  };
  let a = ptx(format!("{second}\n{guide}"));
  let b = ptx(format!("{guide}\n{second}"));
  assert_eq!(a, b);
  let text = std::str::from_utf8(&a).unwrap();
  assert!(text.contains(".target sm_80"));
  assert_eq!(text.matches(".visible .entry").count(), 8);
  for function in ["clipped_step", "score"] {
    for format in ["f16", "bf16", "f32", "f64"] {
      assert!(text.contains(&format!(".entry goo_kernel_{function}_{format}(")));
    }
  }
}

#[test]
#[ignore = "requires PyTorch and CPython development files, optionally CUDA"]
fn tensor_kernels_and_training() {
  let temp = tempdir().unwrap();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  let compile = |selector: &str, name: &str, cuda: bool| {
    let path = temp.path().join(format!("{name}.so"));
    let mut cmd = Command::new(GOO);
    cmd
      .args(["build", selector, "-t", "extension", "-o"])
      .arg(&path);
    if cuda {
      cmd.arg("--cuda");
    }
    let result = cmd.output().unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    path
  };
  let src = temp.path().join("updates.goo");
  fs::write(&src, section("```rust\n")).unwrap();
  compile(src.to_str().unwrap(), "updates", false);
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}",
    section("```python\n")
  );
  assert!(
    Command::new(goolang::python::interpreter())
      .current_dir(temp.path())
      .args(["-I", "-c", &script])
      .status()
      .unwrap()
      .success()
  );
  let ops = compile("workloads/train_ops", "train_ops", device == "cuda");
  let model = compile("workloads/byte_lm", "byte_lm", false);
  let mut reference = Command::new(goolang::python::interpreter());
  reference
    .args(["-I", "tests/kernels.py"])
    .arg(ops)
    .arg(model)
    .arg(device);
  if std::env::var_os("GOO_BENCHMARK").is_some() {
    reference.arg("--benchmark");
  }
  if std::env::var_os("GOO_PROFILE").is_some() {
    reference.arg("--profile");
  }
  assert!(reference.status().unwrap().success());
}
