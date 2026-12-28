use super::*;

const GUIDE: &str = include_str!("../../rfcs/0309-numpy-polars-bindings.md");
const APP: &str = "examples/batch_fit";
const PACKAGES: [&str; 3] = ["packages/numpy", "packages/polars", APP];

// Keep the actual relative dependency graph. Each package has independent
// type paths, so exercise all three against the same source configuration.
fn project(root: &Path, paths: &[String]) -> PathBuf {
  for package in PACKAGES {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(package);
    let dest = root.join(package);
    let mut manifest = fs::read_to_string(src.join("Goo.toml")).unwrap();
    if package == APP {
      assert_eq!(manifest, rfc_sample(GUIDE, "toml"));
      manifest.push_str("\n[python]\n");
    }
    manifest.push_str(&format!("type_paths = {paths:?}\n"));
    write(&dest, "Goo.toml", &manifest);
    fs::create_dir_all(dest.join("src")).unwrap();
    for file in fs::read_dir(src.join("src")).unwrap() {
      let file = file.unwrap();
      if file.path().extension().is_some_and(|s| s == "goo") {
        fs::copy(file.path(), dest.join("src").join(file.file_name())).unwrap();
      }
    }
  }
  root.join(APP)
}

#[test]
fn views_and_bindings_check_without_an_interpreter() {
  let tmp = tempdir().unwrap();
  let app = project(tmp.path(), &[]);
  let check = || {
    Command::new(GOO)
      .current_dir(&app)
      .env("GOO_PYTHON", app.join("missing"))
      .args(["check", "--python-version", "3.14"])
      .output()
      .unwrap()
  };
  let out = check();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  fails(&app, &["check", "-t", "wasm"], "Python import");
  success(&app, &["build", "-t", "pyi", "-o", "batch_fit.pyi"]);
  let stub = fs::read_to_string(app.join("batch_fit.pyi")).unwrap();
  assert!(stub.contains("def fit(batches: _polars.LazyFrame) -> _numpy.ndarray: ..."));

  for (expr, message) in [
    (
      "let s: str = x.reshape((1, 2))",
      "expected str, found numpy::Array",
    ),
    ("let n: int = f.columns[0]", "expected int, found str"),
    (
      "let n: str = f[\"x\"].to_numpy().shape[0]",
      "expected str, found int",
    ),
    (
      "let s: str = f[\"x\"]",
      "expected str, found polars::Series",
    ),
    (
      "let n: int = f.lazy().select([]).collect()",
      "expected int, found polars::DataFrame",
    ),
    (
      "f[\"x\"].to_numpy(false)",
      "too many positional arguments for `to_numpy`",
    ),
    ("f.to_numpy(allow_copy: 1)", "expected bool, found i32"),
    (
      "f.lazy().collect(\"streaming\")",
      "too many positional arguments for `collect`",
    ),
    ("f[1]", "expected str, found i32"),
    ("f.lazy().filter(3)", "expected polars::Expr, found i32"),
    ("np::stack([x, 1])", "expected numpy::Array, found i32"),
    ("x.reshape()", "missing argument 1"),
  ] {
    let source = format!(
      r#"use mod numpy::arrays as np;
use mod polars::frames as pl;
fn bad(x: np::Array, f: pl::DataFrame) {{ {expr}; }}"#
    );
    write(&app, "src/bad.goo", &source);
    let out = check();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
      !out.status.success() && stderr.contains(message),
      "{expr}: {stderr}"
    );
  }
}

#[test]
#[ignore = "requires NumPy and Polars in the selected CPython environment"]
fn binding_guides() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let app = project(root, &[]);
  let (_, bindings) = include_str!("../../docs/python.md")
    .split_once("### Use the NumPy and Polars bindings")
    .unwrap();
  let (_, custom) = bindings.split_once("### Write a custom binding").unwrap();
  assert!(rfc_sample(GUIDE, "toml").contains(rfc_sample(bindings, "toml")));
  write(&app, "src/main.goo", rfc_sample(bindings, "rust"));
  write(root, "custom.goo", rfc_sample(custom, "rust"));
  for host in python_types::hosts() {
    let target = if host == "extension" { "native" } else { host };
    for (input, doc) in [(APP, bindings), ("custom.goo", custom)] {
      let output = success(root, &["run", input, "-t", target]);
      assert_eq!(output, rfc_sample(doc, "text"));
    }
  }
}

#[test]
#[ignore = "requires NumPy and Polars in the selected CPython environment"]
fn packages_and_fit_against_python() {
  let mut installed = ["numpy", "polars"]
    .map(python_types::package_type_path)
    .to_vec();
  installed.sort();
  installed.dedup();
  for paths in [vec![], installed] {
    for host in python_types::hosts() {
      let tmp = tempdir().unwrap();
      let root = tmp.path();
      let app = project(root, &paths);
      let (target, suffix) = if host == "python" {
        ("python", "pyc")
      } else {
        ("native", "so")
      };
      for package in PACKAGES {
        success(root, &["test", package, "-t", target]);
      }
      let output = success(root, &["run", APP, "-t", target]);
      assert_eq!(output, rfc_sample(GUIDE, "text"));
      for lib in ["numpy", "polars"] {
        let input = format!("packages/{lib}");
        let file = format!("goo_{lib}.{suffix}");
        success(root, &["build", &input, "-t", host, "-o", &file]);
      }
      write(
        &app,
        "src/client.goo",
        include_str!("../fixtures/numpy_polars_bindings.goo"),
      );
      run_python_client(
        root,
        host,
        "batch_fit",
        APP,
        include_str!("../fixtures/numpy_polars_bindings.py"),
      );
    }
  }
}
