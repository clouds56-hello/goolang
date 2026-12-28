//! A swap changes only dependency paths or an isolated interpreter's import
//! directory. The reference packages, application sources and clients are
//! also tested against the installed libraries in the original test suites.
use super::*;
use std::os::unix::fs::symlink;

const GUIDE: &str = include_str!("../../rfcs/0312-standalone-scientific-packages.md");
const FIT: &str = "examples/batch_fit";
const NEIGHBORS: &str = "examples/model_neighbors";
const PACKAGES: [&str; 2] = ["numpy", "polars"];
const PROGRAMS: [(&str, &str); 2] = [
  (FIT, "overhead 0.250 s\nper token 0.002 s\n"),
  (NEIGHBORS, "medium 0.50\nsmall 1.00\n"),
];

fn repo() -> &'static Path {
  Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn copy_package(root: &Path, name: &str) {
  let src = repo().join(name);
  let dest = root.join(name);
  fs::create_dir_all(dest.join("src")).unwrap();
  fs::copy(src.join("Goo.toml"), dest.join("Goo.toml")).unwrap();
  for f in fs::read_dir(src.join("src")).unwrap() {
    let file = f.unwrap();
    if file.path().extension().is_some_and(|s| s == "goo") {
      fs::copy(file.path(), dest.join("src").join(file.file_name())).unwrap();
    }
  }
}

fn prepare(root: &Path, standalone: bool) {
  for lib in PACKAGES {
    if standalone {
      let package = format!("packages/standalone/{lib}");
      copy_package(root, &package);
      fs::copy(
        repo().join(format!("packages/{lib}/src/checks.goo")),
        root.join(package).join("src/reference.goo"),
      )
      .unwrap();
    } else {
      copy_package(root, &format!("packages/{lib}"));
    }
  }
  for (program, _) in PROGRAMS {
    copy_package(root, program);
    let path = root.join(program).join("Goo.toml");
    let manifest = fs::read_to_string(&path).unwrap();
    let swapped = match (standalone, program) {
      (true, FIT) => manifest.replace("../../packages/", "../../packages/standalone/"),
      (false, _) => manifest.replace("../../packages/standalone/", "../../packages/"),
      _ => manifest,
    };
    fs::write(path, swapped).unwrap();
  }
}

// Keep the storage and mask examples executable in a real consumer package.
fn check_guide(root: &Path) {
  let doc = include_str!("../../packages/standalone/README.md");
  let mut source = String::from("use mod numpy::arrays as np;\nuse mod polars::frames as pl;\n");
  for (i, snippet) in doc.split("```rust\n").skip(1).enumerate() {
    let (code, _) = snippet.split_once("```").unwrap();
    source.push_str(&format!("\n#[test]\nfn example_{i}() {{\n{code}}}\n"));
  }
  write(root, "examples/model_neighbors/src/guide.goo", &source);
}

fn checked(command: &mut Command) -> String {
  let out = command.output().unwrap();
  let stdout = String::from_utf8(out.stdout).unwrap();
  assert!(
    out.status.success(),
    "{command:?}\n{stdout}\n{}",
    String::from_utf8_lossy(&out.stderr)
  );
  stdout
}

fn native(root: &Path, args: &[&str]) -> Command {
  let mut cmd = Command::new(GOO);
  cmd
    .current_dir(root)
    .env("GOO_PYTHON", root.join("absent"))
    .env("GOO_PYTHON_CONFIG", root.join("absent-config"))
    .args(args)
    .args(["-t", "native"]);
  cmd
}

fn no_python(root: &Path, args: &[&str]) -> String {
  checked(&mut native(root, args))
}

#[test]
fn unchanged_sources_check_without_an_archive_or_interpreter() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  prepare(root, true);
  check_guide(root);
  for name in [
    "packages/standalone/numpy",
    "packages/standalone/polars",
    FIT,
    NEIGHBORS,
  ] {
    assert!(no_python(root, &["check", name]).contains("checked"));
  }
  assert!(!root.join("packages/standalone/target").exists());
  assert_eq!(
    rfc_sample(GUIDE, "toml"),
    include_str!("../../examples/model_neighbors/Goo.toml")
  );
  assert!(
    include_str!("../../examples/model_neighbors/src/main.goo").contains(rfc_sample(GUIDE, "rust"))
  );
  assert_eq!(rfc_sample(GUIDE, "text"), PROGRAMS[1].1);
  write(
    root,
    "examples/model_neighbors/src/wrong.goo",
    r#"
use numpy::Array;
use polars::Series;
fn wrong(x: Series) -> Array { x }
"#,
  );
  let out = native(root, &["check", NEIGHBORS]).output().unwrap();
  let stderr = String::from_utf8_lossy(&out.stderr);
  assert!(!out.status.success(), "{stderr}");
  assert!(
    stderr.contains("expected numpy::Array, found polars::Series"),
    "{stderr}"
  );
}

fn release(name: &str) -> PathBuf {
  let file = repo().join("packages/standalone/target/release").join(name);
  assert!(
    file.is_file(),
    "build {file:?} as described in packages/standalone/README.md"
  );
  file
}

#[test]
#[ignore = "requires the standalone release archive and native toolchain"]
fn native_packages_run_original_tests_and_both_applications() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  prepare(root, true);
  check_guide(root);
  let archive = "libgoo_science.a";
  let lib = root.join("packages/standalone/target/release");
  fs::create_dir_all(&lib).unwrap();
  symlink(release(archive), lib.join(archive)).unwrap();
  write(
    root,
    "packages/standalone/polars/src/parquet.goo",
    r#"
use mod frames as pl;

#[test]
fn round_trip() {
  let source = pl::frame({"name": ["red", "π", "blue"], "cost": [2.0, None, 4.0]});
  source.write_parquet("measurements.parquet");
  assert(pl::read_parquet("measurements.parquet").equals(source));
  let filtered = pl::scan_parquet("measurements.parquet")
    .filter(pl::col("cost") > 2.0)
    .collect();
  assert(filtered.height == 1 && str(filtered["name"][0]) == "blue");
}
"#,
  );
  for name in [
    "packages/standalone/numpy",
    "packages/standalone/polars",
    FIT,
    NEIGHBORS,
  ] {
    let tests = no_python(root, &["test", name]);
    assert!(
      tests
        .lines()
        .any(|line| line.starts_with("test ") && line.ends_with(" ... ok")),
      "{tests}"
    );
    assert!(tests.ends_with(" passed, 0 failed\n"), "{tests}");
  }
  for (name, expected) in PROGRAMS {
    no_python(root, &["build", name, "-o", "app"]);
    let output = checked(Command::new(root.join("app")).current_dir(root));
    assert_eq!(output, expected);
    let libraries = checked(
      Command::new("readelf")
        .current_dir(root)
        .args(["-d", "app"]),
    );
    assert!(!libraries.contains("libpython"), "{libraries}");
  }
}

fn imports(root: &Path) {
  let lib = release("libgoo_science_python.so");
  for package in PACKAGES {
    symlink(&lib, root.join(format!("{package}.so"))).unwrap();
  }
}

fn isolated(root: &Path, source: &str) -> String {
  let script = format!(
    r#"
import os, sys
assert sys.flags.no_site and sys.flags.isolated
sys.path.insert(0, ".")
{source}
for name in ("numpy","polars"):
  assert os.path.samefile(sys.modules[name].__file__, name + ".so")
"#
  );
  checked(
    Command::new(goolang::python::interpreter())
      .current_dir(root)
      .args(["-I", "-S", "-X", "dev", "-c", &script]),
  )
}

#[test]
#[ignore = "requires the standalone PyO3 library and a matching Goo Python target"]
fn original_python_clients_use_only_local_extensions() {
  for host in python_types::hosts() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    prepare(root, false);
    imports(root);
    write(
      root,
      "examples/batch_fit/src/client.goo",
      include_str!("../fixtures/numpy_polars_bindings.goo"),
    );
    let calibration = include_str!("../../docs/python.md")
      .split_once("### Calibrate scores in a lazy Polars query")
      .unwrap()
      .1;
    write(root, "calibration.goo", rfc_sample(calibration, "rust"));
    let suffix = if host == "python" { "pyc" } else { "so" };
    for (package, module) in [
      ("packages/numpy", "goo_numpy"),
      ("packages/polars", "goo_polars"),
      (FIT, "batch_fit"),
      ("examples/numpy_polars.goo", "numpy_polars"),
      (NEIGHBORS, "model_neighbors"),
      ("calibration.goo", "calibration"),
    ] {
      if package.starts_with("examples/") && package.ends_with(".goo") {
        fs::copy(repo().join(package), root.join(package)).unwrap();
      }
      success(
        root,
        &[
          "build",
          package,
          "-t",
          host,
          "-o",
          &format!("{module}.{suffix}"),
        ],
      );
    }
    isolated(root, include_str!("../fixtures/numpy_polars_bindings.py"));
    isolated(root, include_str!("../fixtures/numpy_polars_reports.py"));
    isolated(root, include_str!("../fixtures/numpy_polars_lazy.py"));
    isolated(
      root,
      r#"
import polars as pl
import numpy as np
import model_neighbors
data = pl.DataFrame({"name": ["slow","fast"],"latency_ms": [6., 2.], "memory_gib": [8.,8.]})
ranked = model_neighbors.nearest(data, np.array([2.,8.]))
assert ranked.rows() == [("fast",0.),("slow",4.)]
"#,
    );
  }
}

const APPLICATION: &str = include_str!("../fixtures/standalone_science.py");

#[test]
#[ignore = "requires only the standalone PyO3 library and CPython 3.12 or newer"]
fn python_application_needs_no_site_packages() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  imports(root);
  let output = isolated(root, APPLICATION);
  assert_eq!(output, "[('vit', 7.5, 2), ('λ', 8.0, 1)]\n");
}

#[test]
#[ignore = "requires the PyO3 library and installed NumPy and Polars"]
fn applications_and_parquet_agree_with_installed_libraries() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  prepare(root, false);
  for (name, expected) in PROGRAMS {
    assert_eq!(success(root, &["run", name, "-t", "python"]), expected);
    success(root, &["test", name, "-t", "python"]);
  }
  let reference = || {
    checked(
      Command::new(goolang::python::interpreter())
        .current_dir(root)
        .args(["-I", "-X", "dev", "-c", APPLICATION]),
    )
  };
  let expected = reference();
  let swap = || fs::rename(root.join("outgoing.parquet"), root.join("incoming.parquet")).unwrap();
  swap();
  imports(root);
  assert_eq!(isolated(root, APPLICATION), expected);
  swap();
  // -I omits the working directory, including our temporary module links.
  assert_eq!(reference(), expected);
}
