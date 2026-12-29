//! Compiler and target selection tests never need a device or an installed
//! Python package. The opt-in tests pass real tensors through TileLang.
use super::*;
use goolang::{Package, python};
use serde_json::Value;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/tile_ops");
const VARIANTS: [&str; 4] = [
  "#[kernel(tile)] pub fn step(x: Tile) -> Tile { x }",
  "#[kernel(tile, framework: \"cuda\")] pub fn step(x: Tile) -> Tile { x + 1 }",
  "#[kernel(tile, framework: \"cann\")] pub fn step(x: Tile) -> Tile { x + 2 }",
  "#[kernel(tile, device: \"b200\", threads: 256)] pub fn step(x: Tile) -> Tile { x + 3 }",
];

fn preview(root: &Path, args: &[&str]) -> Value {
  let mut cmd = vec!["tile", "ops.goo"];
  cmd.extend_from_slice(args);
  serde_json::from_str(&success(root, &cmd)).unwrap()
}

#[test]
fn dispatch_is_order_independent_and_model_specific() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let mut previous = None;
  let mut variants = VARIANTS;
  for _ in 0..variants.len() {
    write(root, "ops.goo", &variants.join("\n"));
    let b200 = preview(root, &["--device", "b200"]);
    assert_eq!(b200["selected"], "b200");
    assert_eq!(b200["implementation"]["threads"], 256);
    assert_eq!(b200["implementation"]["nodes"][1]["value"], 3.0);
    let b100 = preview(root, &["--device", "b100"]);
    assert_eq!(b200["arch"], b100["arch"]);
    assert_eq!(b100["selected"], "cuda");
    assert_eq!(preview(root, &["--framework", "cann"])["selected"], "cann");
    assert_eq!(
      preview(root, &["--framework", "cpu"])["selected"],
      "default"
    );
    let out = root.join("ops.pyc");
    let status = Command::new(GOO)
      .current_dir(root)
      .env("GOO_PYTHON", root.join("missing"))
      .args(["build", "ops.goo", "-t", "tilelang", "-o", "ops.pyc"])
      .output()
      .unwrap();
    assert!(status.status.success(), "{status:?}");
    let bytes = fs::read(out).unwrap();
    if let Some(before) = previous.replace(bytes.clone()) {
      assert_eq!(before, bytes);
    }
    variants.rotate_left(1);
  }
  fails(
    root,
    &["tile", "ops.goo", "--device", "b200", "--framework", "cann"],
    "requires framework `cuda`",
  );
  fails(
    root,
    &["tile", "ops.goo", "--device", "b201"],
    "unknown tile device",
  );
  fails(
    root,
    &["tile", "ops.goo", "--framework", "missing"],
    "unknown tile framework",
  );
  fails(
    root,
    &["tile", "ops.goo", "--kernel", "unknown"],
    "unknown tile kernel",
  );
  fails(
    root,
    &["tile", "ops.goo", "--width", "65536", "--rows", "65536"],
    "32-bit index range",
  );
}

#[test]
fn two_modules_can_override_the_same_name_independently() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'pair'\n");
  for (module, increment) in [("left", 1), ("right", 2)] {
    write(
      root,
      &format!("src/{module}.goo"),
      &format!(
        r#"
#[kernel(tile, framework: "cpu")]
pub fn step(tile_launch: Tile) -> Tile {{ tile_launch + {increment} }}

#[kernel(tile)]
pub fn step(tile_launch: Tile) -> Tile {{ tile_launch }}
"#
      ),
    );
  }
  let ir: Value = serde_json::from_str(&success(root, &["ir"])).unwrap();
  let functions = ir["functions"].as_array().unwrap();
  let launch = functions
    .iter()
    .position(|f| f["name"] == "@std::tile_launch")
    .unwrap();
  for (name, increment) in [("left::step", 1.0), ("right::step", 2.0)] {
    let out = success(root, &["tile", "--kernel", name, "--framework", "cpu"]);
    let plan: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(plan["implementation"]["nodes"][1]["value"], increment);
    // The generated call must stay direct even when an input shares
    // the name of the private adapter.
    let host = functions.iter().find(|f| f["name"] == name).unwrap();
    assert!(
      host["body"]
        .as_array()
        .unwrap()
        .iter()
        .any(|stmt| { stmt["Set"][1]["Call"][0] == launch })
    );
  }
  fails(root, &["tile", "--kernel", "step"], "unknown tile kernel");
}

#[test]
fn every_variant_is_checked_before_execution() {
  let base = VARIANTS[0];
  let invalid = [
    (VARIANTS[1], "needs a fallback"),
    (
      "#[kernel(tile)] fn step(x: float) -> float { x }",
      "at least one `Tile`",
    ),
    (
      "#[kernel(tile)] fn step(x: [float]) -> Tile { x }",
      "expected `Tile`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile, x: Tile) -> Tile { x }",
      "duplicate tile parameter",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Row { x }",
      "returns `Tile`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { x.mean() }",
      "shape `float`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> float { x }",
      "shape `Tile`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> float { x.mean().sum() }",
      "needs a vector",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { x.unknown() }",
      "unknown tile operation",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { missing + x }",
      "unknown tile value",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { let mut v = x; v }",
      "immutable name",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { let v: float = x; v }",
      "expected `Tile`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> float { let v: Tile = x.max(); v }",
      "expected `float`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { while false {} x }",
      "immutable `let`",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile) -> Tile { x[0] }",
      "unsupported expression",
    ),
    (
      "#[kernel(tile)] fn step<T>(x: Tile) -> Tile { x }",
      "do not take generics",
    ),
    (
      "#[kernel(tile)] fn step(x: Tile, a: float = 2.0) -> Tile { x }",
      "do not take generics",
    ),
    (
      "#[kernel(tile, threads: 48)] fn step(x: Tile) -> Tile { x }",
      "power of two",
    ),
    (
      "#[kernel(tile, framework: \"cpu\", threads: 64)] fn step(x: Tile) -> Tile { x }",
      "only CUDA",
    ),
    (
      "#[kernel(tile, framework: \"cann\", device: \"b200\")] fn step(x: Tile) -> Tile { x }",
      "requires framework",
    ),
    (
      "#[kernel(tile, device: \"cuda\")] fn step(x: Tile) -> Tile { x }",
      "unknown tile device",
    ),
    (
      "#[kernel(tile, framework: \"b200\")] fn step(x: Tile) -> Tile { x }",
      "unknown tile framework",
    ),
    (
      "#[kernel(tile, threads: 32, threads: 64)] fn step(x: Tile) -> Tile { x }",
      "duplicate tile option",
    ),
    (
      "#[kernel(tile, typo: 32)] fn step(x: Tile) -> Tile { x }",
      "unknown tile option",
    ),
  ];
  for (source, expected) in invalid {
    let pkg = Package::single(source);
    let error = pkg.render(&pkg.check().unwrap_err());
    assert!(error.contains(expected), "{source}\n{error}");
    assert!(error.contains("main.goo:"), "{error}");
  }
  for (variant, expected) in [
    (base.to_owned(), "duplicate `default`"),
    (
      format!("{}\n{}", VARIANTS[3], VARIANTS[3]),
      "duplicate `b200`",
    ),
    (
      VARIANTS[2].replace("x + 2", "println(x)"),
      "unsupported expression",
    ),
    (VARIANTS[2].replace("pub fn", "fn"), "must match"),
    (
      VARIANTS[2].replace("x: Tile", "x: Tile, w: Row"),
      "must match",
    ),
    (VARIANTS[2].replace("x: Tile", "v: Tile"), "must match"),
    (VARIANTS[2].replace("-> Tile", "-> float"), "must match"),
  ] {
    let pkg = Package::single(format!("{base}\n{variant}"));
    let error = pkg.render(&pkg.check().unwrap_err());
    assert!(error.contains(expected), "{variant}\n{error}");
  }
}

#[test]
fn a_live_reduction_is_scheduled_once_and_calls_stay_typed() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'client'\n[dependencies]\nops = { path = 'ops' }\n",
  );
  write(root, "ops/Goo.toml", "[package]\nname = 'ops'\n");
  write(
    root,
    "ops/src/math.goo",
    r#"
#[kernel(tile)]
pub fn normalize(x: Tile, scale: float, w: Row) -> Tile {
  let unused = x.min();
  let center: float = x.mean();
  let centered: Tile = x - center;
  let scaled = centered * scale;
  return scaled * w / (scaled * scaled).mean().sqrt();
}
"#,
  );
  let host = r#"
use python::torch::Tensor;
use ops::math::normalize;

pub fn host(x: Tensor, w: Tensor) -> Tensor { x.::normalize(0.5, w) }
"#;
  write(root, "src/host.goo", host);
  let pkg = Package::load(root).unwrap();
  let (program, _, _) = pkg.check_with_mir().map_err(|e| pkg.render(&e)).unwrap();
  assert_eq!(program.tiles.len(), 1);
  let tiles = serde_json::to_value(program.tiles.values().next().unwrap()).unwrap();
  let stages = tiles["variants"]["default"]["stages"].as_array().unwrap();
  assert_eq!(stages.len(), 3);
  let stubs = python::emit_stub(&program).unwrap();
  assert!(
    stubs.contains("def host(x: _torch.Tensor, w: _torch.Tensor) -> _torch.Tensor:"),
    "{stubs}"
  );
  assert!(!stubs.contains("normalize"));
  write(
    root,
    "src/host.goo",
    &host.replace("use ops::math::normalize;", ""),
  );
  fails(root, &["check"], "normalize");
  write(root, "src/host.goo", &host.replace("0.5", "true"));
  fails(root, &["check"], "float");
}

#[test]
fn example_builds_without_running_the_backend() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for target in ["tilelang", "python", "pyi"] {
    success(root, &["check", SAMPLE, "-t", target]);
  }
  assert_eq!(
    success(root, &["test", SAMPLE, "-t", "tilelang", "--list"]).trim(),
    "uniform_rows"
  );
  fails(root, &["check", SAMPLE, "-t", "wasm"], "Python");
  fails(root, &["tile", SAMPLE], "select a kernel");
  write(
    root,
    "other.goo",
    "#[kernel] pub fn plain(x: float) -> float { x }",
  );
  fails(
    root,
    &["check", "other.goo", "-t", "tilelang"],
    "at least one",
  );
  success(root, &["check", "other.goo", "-t", "ptx"]);
  let asm = success(root, &["hir", SAMPLE]);
  assert!(asm.contains("torch.Tensor"));
  let ir: Value = serde_json::from_str(&success(root, &["ir", SAMPLE])).unwrap();
  assert_eq!(
    ir["tiles"]["softmax"]["variants"]["default"]["stages"]
      .as_array()
      .unwrap()
      .len(),
    3
  );
  let choices = &ir["tiles"]["rms_norm"]["variants"];
  assert_eq!(choices["b200"]["threads"], 256);
  assert!(choices["cann"].is_object());
  success(
    root,
    &["build", SAMPLE, "-t", "tilelang", "--out-dir", "out"],
  );
  assert!(root.join("out/tile_ops.pyc").exists());
  success(root, &["build", SAMPLE, "-t", "pyi", "--out-dir", "out"]);
  let pyi = fs::read_to_string(root.join("out/tile_ops.pyi")).unwrap();
  assert_eq!(pyi.matches("def rms_norm(").count(), 1);
  assert!(pyi.contains("eps: float) -> _torch.Tensor"));
}

#[test]
#[ignore = "requires TileLang 0.1.16 and PyTorch, but no target device"]
fn inspect_real_tilelang_output() {
  let dir = tempdir().unwrap();
  let inspect = |emit: &str, target: &[&str]| {
    let mut args = vec![
      "tile", SAMPLE, "--kernel", "rms_norm", "--width", "37", "--emit", emit,
    ];
    args.extend_from_slice(target);
    success(dir.path(), &args)
  };
  let ir = inspect("tir", &["--device", "b200"]);
  assert!(
    ir.contains("@T.prim_func") && ir.contains("T.reduce(") && ir.contains("T.parallel(256)"),
    "{ir}"
  );
  let gpu = inspect("source", &["--device", "b200"]);
  assert!(
    gpu.contains("__launch_bounds__(256, 1)") && gpu.contains("rsqrtf("),
    "{gpu}"
  );
  let ascend = inspect("source", &["--framework", "cann"]);
  assert!(
    ascend.contains("kernel_operator.h") && ascend.contains("AscendC::Std::sqrt"),
    "{ascend}"
  );
}

#[test]
#[ignore = "requires TileLang 0.1.16, PyTorch and a C++ compiler, GOO_DEVICE=cuda for GPU"]
fn run_with_real_tensors() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  for name in ["softmax", "norm"] {
    let file = format!("src/{name}.goo");
    write(
      root,
      &file,
      &fs::read_to_string(Path::new(SAMPLE).join(&file)).unwrap(),
    );
  }
  write(root, "Goo.toml", "[package]\nname = 'tile_ops'\n");
  write(
    root,
    "src/probes.goo",
    r#"
#[kernel(tile)]
pub fn energy(x: Tile) -> float { (x * x).sum() }

#[kernel(tile)]
pub fn low(x: Tile) -> float { x.min() }

#[kernel(tile)]
pub fn high(x: Tile) -> float { x.max() }

#[kernel(tile)]
pub fn affine(weight: Row, a: float, x: Tile, b: float) -> Tile { x * a + b * weight }

#[kernel(tile)]
pub fn update(x: Tile, rate: float, grad: Tile) -> Tile { x - rate * grad }

#[kernel(tile)]
pub fn math_ops(x: Tile) -> Tile {
  (-x.abs()).tanh() + (x.abs() + 0.2).log() - (x.abs() + 1).sqrt()
}

#[kernel(tile, framework: "cuda")]
pub fn marker(x: Tile) -> Tile { x + 1 }

#[kernel(tile)]
pub fn marker(x: Tile) -> Tile { x }

#[kernel(tile, framework: "cann")]
pub fn marker(x: Tile) -> Tile { x + 2 }

#[kernel(tile, device: "rtx_3080_ti", threads: 32)]
pub fn marker(x: Tile) -> Tile { x + 3 }

#[kernel(tile, device: "b200", threads: 256)]
pub fn marker(x: Tile) -> Tile { x + 4 }
"#,
  );
  for (target, suffix) in [("tilelang", "pyc"), ("extension", "so")] {
    if target == "extension" && std::env::var_os("GOO_TEST_NATIVE").is_none() {
      continue;
    }
    let path = format!("{target}/tile_ops.{suffix}");
    success(root, &["build", "-t", target, "-o", &path]);
    let script = concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/tests/fixtures/tilelang_kernels.py"
    );
    let out = Command::new(python::interpreter())
      .current_dir(root)
      .args(["-P", script, &path, &device])
      .output()
      .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
      out.status.success(),
      "{target}\n{stdout}\n{}",
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("TileLang kernels passed"));
  }
  for target in ["tilelang", "native"] {
    if target == "native" && std::env::var_os("GOO_TEST_NATIVE").is_none() {
      continue;
    }
    let out = Command::new(GOO)
      .current_dir(root)
      .env("GOO_DEVICE", &device)
      .args([
        "--python-version",
        support::python_version(),
        "run",
        SAMPLE,
        "-t",
        target,
      ])
      .output()
      .unwrap();
    assert!(
      out.status.success(),
      "{target}\n{}",
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("matched PyTorch"));
  }
}
