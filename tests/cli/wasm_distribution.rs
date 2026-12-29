//! The wheel carries portable bytes. Only its execution engine is local.
use super::*;
use goolang::{Package, python};
use std::io::Read;
use zip::ZipArchive;

fn package(root: &Path) {
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'packet'\nversion = '1.2.3'\n",
  );
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/wasm_distribution.goo"),
  );
}

fn without_toolchain(root: &Path, args: &[&str]) -> String {
  let output = Command::new(GOO)
    .current_dir(root)
    .args(["--python-version", support::python_version()])
    .args(args)
    .env("GOO_CLANG", root.join("absent"))
    .env("GOO_PYTHON_CONFIG", root.join("absent"))
    .env("GOO_JS", root.join("absent"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{args:?}: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).unwrap()
}

#[test]
fn portable_wheel_contains_the_guest_and_declares_one_host_requirement() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  package(root);
  without_toolchain(root, &["check"]);
  let output = without_toolchain(root, &["wheel", "--requires", "goo_wasm.host>=0"]);
  let path = root.join(output.trim().strip_prefix("built ").unwrap());
  let tag = format!("cp{}-none-any", support::python_version().replace('.', ""));
  assert_eq!(
    path.file_name().unwrap(),
    format!("packet-1.2.3-{tag}.whl").as_str()
  );
  let mut archive = ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
  assert_eq!(archive.len(), 4);
  let mut pyc = Vec::new();
  archive
    .by_name("packet.pyc")
    .unwrap()
    .read_to_end(&mut pyc)
    .unwrap();
  let mut detail = |file| {
    let mut info = String::new();
    archive
      .by_name(&format!("packet-1.2.3.dist-info/{file}"))
      .unwrap()
      .read_to_string(&mut info)
      .unwrap();
    info
  };
  let wheel = detail("WHEEL");
  assert!(wheel.contains("Root-Is-Purelib: true"));
  assert!(wheel.contains(&format!("Tag: {tag}")));
  let metadata = detail("METADATA");
  let requirements: Vec<_> = metadata
    .lines()
    .filter_map(|l| l.strip_prefix("Requires-Dist: "))
    .collect();
  assert_eq!(requirements, [goo_wasm_host::REQUIREMENT]);

  let program = Package::load(root).unwrap().check().unwrap();
  let version = support::python_version().parse().unwrap();
  assert_eq!(pyc, python::emit_for(&program, version).unwrap());
  assert_eq!(pyc, python::inspect(&program, version).unwrap().0);
  assert!(pyc.windows(4).any(|bytes| bytes == b"\0asm"));
  fs::write(root.join("packet.pyc"), &pyc).unwrap();
  let run = || {
    Command::new(python::interpreter())
      .current_dir(root)
      .args([
        "-I",
        "-S",
        "-c",
        include_str!("../fixtures/wasm_distribution.py"),
        ".",
      ])
      .output()
      .unwrap()
  };
  let missing = run();
  assert!(!missing.status.success());
  assert!(String::from_utf8_lossy(&missing.stderr).contains("No module named '_goo_wasm'"));

  let local = python::bundle_for(&program, version).unwrap();
  #[cfg(not(bundled_wasm_host))]
  {
    assert_eq!(local.bytecode, pyc);
    assert!(local.companions.is_empty());
    assert_eq!(local.requirements, [goo_wasm_host::REQUIREMENT]);
    without_toolchain(root, &["build", "-o", "local.pyc"]);
    assert_eq!(fs::read(root.join("local.pyc")).unwrap(), pyc);
  }

  // Install just the local engine under its public import name. No
  // platform-specific sidecar is present next to the wheel's bytecode.
  #[cfg(bundled_wasm_host)]
  {
    assert!(local.requirements.is_empty());
    assert_eq!(local.companions.len(), 1);
    let (suffix, bytes) = &local.companions[0];
    let ext = if cfg!(windows) { "pyd" } else { "so" };
    assert_eq!(*suffix, format!(".wasm.{ext}"));
    fs::write(root.join(format!("_goo_wasm.{ext}")), bytes).unwrap();
    let result = run();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
  }
}

#[test]
fn host_dependency_follows_reachable_functions_and_respects_pins() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  package(root);
  fails(
    root,
    &["wheel", "--requires", "Goo.Wasm-Host==999"],
    "conflicting Python requirements",
  );
  fails(
    root,
    &["wheel", "--name", "Goo_Wasm_Host"],
    "depend on itself",
  );
  assert!(!root.join("build").exists());
  write(
    root,
    "src/main.goo",
    "#[target(wasm)] fn dead() {} pub fn live() {}",
  );
  let program = Package::load(root).unwrap().check().unwrap();
  let bundle = python::distribution_for(&program, python::Version::default()).unwrap();
  assert!(bundle.requirements.is_empty() && bundle.companions.is_empty());
  without_toolchain(root, &["wheel", "--requires", "Goo.Wasm-Host==999"]);
}

#[cfg(bundled_wasm_host)]
#[test]
fn wasm_alone_runs_without_goo_native_or_an_installed_engine() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  package(root);
  assert_eq!(without_toolchain(root, &["run"]), "42\n");
  assert!(without_toolchain(root, &["test"]).contains("1 passed, 0 failed"));
  assert!(!root.join("build").exists());
  without_toolchain(root, &["build", "-o", "local.pyc"]);
  let output = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args(["-I", "-S", "local.pyc"])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(output.stdout, b"42\n");
}
