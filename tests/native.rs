//! Cross-check native executables, shared libraries and the CLI without
//! running the applications through a Python or WebAssembly launcher.
#![cfg(all(target_os = "linux", target_endian = "little"))]

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
use tempfile::tempdir;

const GOO: &str = env!("CARGO_BIN_EXE_goo");

fn goo(dir: &Path, args: &[&str]) -> String {
  let out = Command::new(GOO)
    .current_dir(dir)
    .args(args)
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "{args:?}: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  String::from_utf8(out.stdout).unwrap()
}

#[test]
fn native_guide_and_failure_atomicity() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let rfc = include_str!("../rfcs/0142-native-aot.md");
  let section = |fence| {
    rfc
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  fs::write(root.join("runs.goo"), section("```rust\n")).unwrap();
  goo(root, &["check", "runs.goo", "-t", "native"]);
  goo(root, &["build", "runs.goo", "-t", "native"]);
  let binary = root.join("build/runs");
  let data = fs::read(&binary).unwrap();
  assert!(data.starts_with(b"\x7fELF"));
  assert_ne!(binary.metadata().unwrap().permissions().mode() & 0o100, 0);
  let out = Command::new(&binary).env_clear().output().unwrap();
  assert!(out.status.success());
  assert_eq!(out.stdout, section("```text\n").as_bytes());
  assert_eq!(goo(root, &["run", "-t", "native", "runs.goo"]), "2\n");
  let failure = Command::new(GOO)
    .args(["build", "runs.goo", "-t", "native"])
    .current_dir(root)
    .env("GOO_CLANG", root.join("missing tool"))
    .output()
    .unwrap();
  assert!(!failure.status.success());
  assert!(String::from_utf8_lossy(&failure.stderr).contains("GOO_CLANG"));
  assert_eq!(fs::read(&binary).unwrap(), data);
  let fail = Command::new(GOO)
    .current_dir(root)
    .args(["build", "-t", "native", "runs.goo", "-o", "runs.goo"])
    .output()
    .unwrap();
  assert!(!fail.status.success());
  assert_eq!(
    fs::read_to_string(root.join("runs.goo")).unwrap(),
    section("```rust\n")
  );
}

#[test]
fn native_gc_closures_search_and_integer_rules() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  fs::write(
    root.join("probe.goo"),
    r#"
    use std::iter::chunks;
    fn main() {
      let fs = [1, 2, 3].map(k => (x: i32) => x + k);
      let keep = ["tea", "茶", "🐦"].chunks(2);
      for i in range(20000) {
        let row = [str(i), "hello"];
        assert(row[1] == "hello");
      }
      println(keep[0][1], fs[1](40), "aaamy word".find("my word"));
      println(2147483647 + 1, -2147483648 % -1, -7 / 3, -7 % 3);
      println(b"abc12345".endswith(b"12345"), "    ".replace(" ", "x"));
    }
    #[test]
    fn still_works() { assert((3 + 1) * 5 == 20); }
    #[test]
    fn fails_here() { assert(false); }
  "#,
  )
  .unwrap();
  assert_eq!(
    goo(root, &["run", "-t", "native", "probe.goo"]),
    "茶 42 3\n-2147483648 0 -2 -1\ntrue xxxx\n"
  );
  let report = goo(
    root,
    &["test", "-t", "native", "probe.goo", "--filter", "still"],
  );
  assert!(report.contains("1 passed, 0 failed"));
  let tests = Command::new(GOO)
    .current_dir(root)
    .args(["test", "-t", "native", "probe.goo"])
    .output()
    .unwrap();
  assert!(!tests.status.success());
  assert!(String::from_utf8_lossy(&tests.stdout).contains("1 passed, 1 failed"));
  assert!(!root.join("build").exists());
}

#[test]
fn native_traps_preserve_earlier_effects() {
  let dir = tempdir().unwrap();
  for expr in ["-2147483648 / -1", "1 / 0", "[4][-1]", "b\"\".append(256)"] {
    fs::write(
      dir.path().join("test.goo"),
      format!(r#"fn main() {{ print("before"); {expr}; print("after"); }}"#),
    )
    .unwrap();
    let out = Command::new(GOO)
      .current_dir(dir.path())
      .args(["run", "-t", "native", "test.goo"])
      .output()
      .unwrap();
    assert!(!out.status.success());
    assert_eq!(
      out.stdout,
      b"before",
      "{expr}: {}",
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("Goo runtime error"));
  }
}

#[test]
fn native_library_and_host_roots() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  fs::write(
    root.join("api.goo"),
    concat!(
      r#"
    pub const LIMIT: i32 = 42;
    pub fn add(a: i32, b: i32) -> i32 { a + b }
    pub fn twice(x: float) -> float { x * 2.0 }
    pub fn negate(x: bool) -> bool { !x }
    pub fn describe(x: i32) -> str { f"item {x}" }
    pub fn bump(xs: [i32]) -> [i32] { xs.map(n => n + 1) }
    pub fn café() -> i32 { 5 }
    pub fn has_inputs() -> bool {
      use std::env::{args, var};
      args() == [] && var("GOO_LIBRARY_SETTING") == Option::Some("已设置")
    }
    fn hidden() -> i32 { 0 }
  "#,
      include_str!("fixtures/exception_frames.goo")
    ),
  )
  .unwrap();
  goo(root, &["build", "-t", "native", "api.goo"]);
  let library = root.join("build/libapi.so");
  assert!(
    !fs::read(&library)
      .unwrap()
      .windows(9)
      .any(|s| s == b"libpython")
  );
  fs::write(root.join("host.c"), include_str!("fixtures/native_host.c")).unwrap();
  let host = root.join("host executable");
  let build = Command::new(std::env::var_os("GOO_CLANG").unwrap_or_else(|| "clang".into()))
    .arg(root.join("host.c"))
    .arg(&library)
    .arg("-o")
    .arg(&host)
    .output()
    .unwrap();
  assert!(
    build.status.success(),
    "{}",
    String::from_utf8_lossy(&build.stderr)
  );
  let out = Command::new(host)
    .arg("private host argument")
    .env("GOO_LIBRARY_SETTING", "已设置")
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  let exports = Command::new("nm")
    .arg("-D")
    .arg("--defined-only")
    .arg(&library)
    .output()
    .unwrap();
  assert!(exports.status.success());
  let names = String::from_utf8(exports.stdout).unwrap();
  assert!(!names.contains("hidden") && !names.contains("gc_enter"));
  assert!(names.contains("goo_fn___goo_636166c3a9"));
}

#[test]
fn scalar_loops_keep_float_bits_and_wrap_integers() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = include_str!("../workloads/linear_fit.goo");
  fs::write(root.join("fit.goo"), source).unwrap();
  assert_eq!(
    goo(root, &["run", "fit.goo", "-t", "native"]),
    "1.4563697376527929\n"
  );

  fs::write(
    root.join("bits.goo"),
    r#"
    fn update(x: float, n: i32) -> float {
      if n + 1 == -2147483648 && x > 0.0 {
        -(x * 0.0)
      } else {
        abs(x) / float(n)
      }
    }
    fn main() {
      println(update(3.14, 2147483647), update(-6.0, -2));
      update(1.0, 0);
    }
  "#,
  )
  .unwrap();
  let out = Command::new(GOO)
    .current_dir(root)
    .args(["run", "bits.goo", "-t", "native"])
    .output()
    .unwrap();
  assert!(!out.status.success());
  assert_eq!(
    out.stdout,
    b"-0.0 -3.0\n",
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  assert!(String::from_utf8_lossy(&out.stderr).contains("division by zero"));
}
