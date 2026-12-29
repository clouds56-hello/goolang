use super::*;
#[path = "wheel_requirements.rs"]
mod requirements;

fn package(root: &Path) {
  write(
    root,
    "Goo.toml",
    r#"[package]
name = "Wheel--Demo"
version = "1.2.0"

[dependencies]
math_helper = { path = "helper" }
"#,
  );
  write(
    root,
    "src/lib.goo",
    "use math_helper::lib::twice;\npub fn answer() -> i32 { twice(21) }\n\
      #[kernel] pub fn square(value: float) -> float { value * value }\n",
  );
  write(root, "helper/Goo.toml", "[package]\nname = 'math_helper'\n");
  write(
    root,
    "helper/src/lib.goo",
    "pub fn twice(n: i32) -> i32 { n * 2 }\n",
  );
}

fn contents(target: &str) {
  let mut previous = None;
  for reversed in [false, true] {
    let dir = tempdir().unwrap();
    let root = dir.path();
    package(root);
    if target == "mixed" {
      write(
        root,
        "src/lib.goo",
        r#"
use math_helper::lib::twice;
pub fn answer() -> i32 { inc(twice(20)) }
#[target(wasm)]
fn inc(x: i32) -> i32 { x + 2 }
#[target(wasm)]
pub fn square(value: float) -> float { value * value }
"#,
      );
      write(
        root,
        "helper/src/lib.goo",
        "#[target(native)] pub fn twice(n: i32) -> i32 { n * 2 }",
      );
    }
    let requirements = ["A.test==1.0", "lib-name>=2.4.1", "third"];
    let mut order = requirements;
    if reversed {
      order.reverse();
    }
    let kind = match target {
      "cuda" => "extension",
      "mixed" => "python",
      _ => target,
    };
    let mut args = vec!["wheel", "src/lib.goo", "-t", kind, "--out-dir", "my wheels"];
    if target == "cuda" {
      args.push("--cuda");
    }
    for dependency in order {
      args.extend(["--requires", dependency]);
    }
    let output = success(root, &args);
    let file = output.trim().strip_prefix("built ").unwrap();
    assert!(file.starts_with("my wheels/") && file.ends_with(".whl"));
    let bytes = fs::read(root.join(file)).unwrap();
    if let Some(first) = previous {
      assert!(first == bytes, "rebuilding {target} changed the wheel");
    }
    previous = Some(bytes);
    let result = Command::new(goolang::python::interpreter())
      .current_dir(root)
      .args(["-I", "-S"])
      .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/wheel_contents.py"))
      .args([file, "Wheel__Demo", target])
      .args(requirements)
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
  }
}

#[test]
fn bytecode_wheels_are_reproducible_and_self_contained() {
  contents("python");
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
fn mixed_wheels_include_native_dependencies_and_the_wasm_host() {
  contents("mixed");
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
#[ignore = "requires Clang with NVPTX support and matching CPython headers"]
fn cuda_build_tag_and_cpu_import() {
  contents("cuda");
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
fn extension_wheels_use_the_selected_release_headers() {
  contents("extension");
  let dir = tempdir().unwrap();
  package(dir.path());
  let wrong = if support::python_version() == "3.12" {
    "3.13"
  } else {
    "3.12"
  };
  let result = Command::new(GOO)
    .current_dir(dir.path())
    .args(["wheel", "-t", "extension", "--python-version", wrong])
    .output()
    .unwrap();
  assert!(!result.status.success());
  let error = String::from_utf8_lossy(&result.stderr);
  assert!(
    error.contains(&format!("requires CPython {wrong} headers")),
    "{error}"
  );
  assert!(!dir.path().join("build").exists());
}

#[test]
fn cross_build_bytecode_wheels_without_any_interpreter() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(root);
  let manifest = fs::read_to_string(root.join("Goo.toml")).unwrap();
  write(
    root,
    "Goo.toml",
    &format!("{manifest}\n[python]\nname = 'project_name'\nrequires = ['tensor-lib>=1.4']\n"),
  );
  for version in ["3.12", "3.13", "3.14"] {
    let result = Command::new(GOO)
      .env_clear()
      .env("PATH", "")
      .env("GOO_PYTHON", "missing")
      .current_dir(root)
      .args([
        "wheel",
        "--name",
        "goo_numbers",
        "--python-version",
        version,
      ])
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    let tag = version.replace('.', "");
    assert!(
      root
        .join(format!("build/goo_numbers-1.2.0-cp{tag}-none-any.whl"))
        .is_file()
    );
  }
}

#[test]
fn invalid_wheel_options_and_errors_cannot_replace_a_working_wheel() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  package(root);
  let output = success(root, &["wheel"]);
  let previous = root.join(output.trim().strip_prefix("built ").unwrap());
  let bytes = fs::read(&previous).unwrap();
  for name in [
    "", "class", "None", "9lives", "_a", "a-", "../a", "a.b", "a\nb", "a,b", "a/b",
  ] {
    fails(root, &["wheel", "--name", name], "invalid wheel name");
  }
  for bad in [
    "",
    "x\nName: trick",
    "x,",
    "x==01",
    "a==2.3==4",
    "x>=0.",
    ".a",
    "x=",
    "file:///x",
  ] {
    fails(root, &["wheel", "--requires", bad], "invalid --requires");
  }
  fails(
    root,
    &[
      "wheel",
      "--requires",
      "one-lib",
      "--requires",
      "One..__LiB==2",
    ],
    "duplicate Python dependency",
  );
  fails(root, &["wheel", "--cuda"], "--target extension");
  fails(root, &["wheel", "-t", "wasm"], "invalid value");
  write(root, "src/lib.goo", "pub fn wrong() -> i32 { false }");
  fails(root, &["wheel"], "i32");
  write(root, "src/lib.goo", "pub fn answer() -> i32 { 42 }");
  for version in [
    "",
    "1.02",
    "1.0-beta",
    "..",
    "1+local",
    "1/../2",
    "1\\nName: x",
  ] {
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname = 'demo'\nversion = \"{version}\"\n"),
    );
    fails(root, &["wheel"], "version in Goo.toml");
    success(root, &["check"]);
  }
  write(root, "Goo.toml", "[package]\nname = 'demo'\n");
  fails(root, &["wheel"], "version in Goo.toml");
  assert_eq!(fs::read(previous).unwrap(), bytes);
  assert_eq!(fs::read_dir(root.join("build")).unwrap().count(), 1);
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn install_test(suite: &str) {
  let result = Command::new(goolang::python::interpreter())
    .args(["-I", "tests/wheel_install.py", GOO, suite])
    .env("GOO_PRECISION", "fp32")
    .status()
    .unwrap();
  assert!(result.success());
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
#[ignore = "requires venv with pip, Clang and matching CPython headers"]
fn install_in_fresh_environments() {
  install_test("basic");
}

#[cfg(all(
  target_os = "linux",
  target_endian = "little",
  any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
#[ignore = "requires venv with pip, CPU PyTorch, Clang and matching CPython headers"]
fn install_training_modules() {
  install_test("training");
}
