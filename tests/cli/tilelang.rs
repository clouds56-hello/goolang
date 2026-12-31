//! Compiler and target selection tests never need a device or an installed
//! Python package. The opt-in tests pass real tensors through TileLang.
#[path = "tilelang_blocks.rs"]
mod blocks;
#[path = "tilelang_bounds.rs"]
mod bounds;
#[path = "tilelang_parameters.rs"]
mod parameters;
#[path = "tilelang_types.rs"]
mod types;

use super::*;
use goolang::{Package, python};
use serde_json::Value;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/tile_ops");
#[cfg(bundled_native_runtime)]
const MIXED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/mixed_pipeline");

// Keep selector tests small while exercising a complete launch.
fn variant(selector: &str, threads: &str, add: usize) -> String {
  variant_with_input("x", selector, threads, add)
}

fn variant_with_input(input: &str, selector: &str, threads: &str, add: usize) -> String {
  format!(
    r#"
#[kernel(tile{selector})]
pub fn step({input}: Tensor) -> Tensor {{
  let (m, n) = {input}.shape;
  let out = tile::empty_like({input});
  with row = tile::kernel(m{threads}) {{
    for j in tile::parallel(n) {{
      out[row, j] = {input}[row, j] + {add};
    }}
  }}
  out
}}
"#
  )
}

fn variants() -> [String; 4] {
  [
    variant("", "", 0),
    variant(r#", framework: "cuda""#, "", 1),
    variant(r#", framework: "cann""#, "", 2),
    variant(r#", device: "b200""#, ", threads: 256", 3),
  ]
}

fn operations(ops: &Value) -> Vec<&str> {
  ops
    .as_array()
    .unwrap()
    .iter()
    .map(|op| match op["op"].as_str().unwrap() {
      "call" => op["intrinsic"].as_str().unwrap(),
      other => other,
    })
    .collect()
}

fn buffer<'a>(schedule: &'a Value, name: &str) -> &'a Value {
  schedule["buffers"]
    .as_array()
    .unwrap()
    .iter()
    .find(|b| b["name"] == name)
    .unwrap_or_else(|| panic!("missing tile buffer {name}"))
}

fn tile_key(host: &Value) -> &str {
  let ops = host["body"].as_array().unwrap();
  assert!(ops.iter().all(|op| op["Set"][1].get("Str").is_none()));
  let mut keys = ops
    .iter()
    .filter_map(|op| op["Set"][1]["TilePlan"].as_str());
  let key = keys
    .next()
    .expect("generated host loads a checked tile plan");
  assert!(keys.next().is_none());
  key
}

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
  let mut variants = variants();
  for _ in 0..variants.len() {
    write(root, "ops.goo", &variants.join("\n"));
    let b200 = preview(root, &["--device", "b200"]);
    assert_eq!(b200["selected"], "b200");
    assert_eq!(b200["implementation"]["threads"], 256);
    assert_eq!(b200["implementation"]["body"][0]["body"][1]["value"], 3.0);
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
      .args(["build", "ops.goo", "-t", "python", "-o", "ops.pyc"])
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
fn inspection_keeps_the_kernel_source_and_loads_its_plan_by_name() {
  let mut source = variants().join("\n");
  source.push_str(
    r#"
pub fn message() -> str { "{\"name\":\"step\",\"variants\":{}}" }
"#,
  );
  source.push_str(&variant("", "", 1).replace("pub fn step", "fn unused"));
  let package = Package::single(&source);
  let (ir, hir, mir) = package
    .check_with_mir()
    .map_err(|e| package.render(&e))
    .unwrap();
  let step = hir.functions.iter().find(|f| f.name == "step").unwrap();
  assert_eq!(step.body.kind, "TileKernel");
  assert_eq!(step.body.children.len(), 4);
  for variant in &step.body.children {
    assert_eq!(variant.kind, "TileVariant");
    let key = variant.label.as_deref().unwrap();
    assert_eq!(Some(variant.span), ir.tiles["step"].variant_span(key));
    let block = variant.children.last().unwrap();
    let launch = block.children.iter().find(|n| n.kind == "With").unwrap();
    assert_eq!(launch.label.as_deref(), Some("row"));
    let body = &source[launch.span.start..launch.span.end];
    assert!(body.contains("tile::kernel(m"));
    assert!(body.contains("tile::parallel(n)"));
  }
  let id = step.linked_function.unwrap();
  let listing = mir.listing(id);
  assert!(listing.contains("PyObject = tile.plan @step"), "{listing}");
  assert!(listing.contains("call @std::tile_launch("));
  assert!(!listing.contains("str = const"));
  assert_eq!(
    tile_key(&serde_json::to_value(&ir.functions[id]).unwrap()),
    "step"
  );
  let message = ir.functions.iter().find(|f| f.name == "message").unwrap();
  assert!(message.body.iter().any(|op| matches!(
    op, goolang::ir::Inst::Set(_, goolang::ir::Op::Str(s))
      if s == r#"{"name":"step","variants":{}}"#
  )));
  // The unlinked declaration is inspectable but creates no module data.
  assert!(ir.tiles.contains_key("unused"));
  let (bytes, functions) = python::inspect(&ir, python::Version::default()).unwrap();
  assert!(
    !bytes
      .windows(b"$tile.unused".len())
      .any(|w| w == b"$tile.unused")
  );
  let code = &functions.iter().find(|f| f.name == "step").unwrap().body;
  assert!(
    code
      .lines()
      .any(|line| line.contains("LOAD_GLOBAL") && line.contains("$tile.step"))
  );
  assert!(!code.contains("<str of") && !code.contains(" bytes>"));
}

#[test]
fn schedule_output_is_device_code_in_checked_order_without_a_backend() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "ops.goo", &variants().join("\n"));
  let listing = |args: &[&str]| {
    let mut cmd = vec!["tile", "ops.goo", "--emit", "schedule"];
    cmd.extend_from_slice(args);
    success(root, &cmd)
  };
  let b200 = listing(&["--device", "b200"]);
  assert!(b200.starts_with("kernel @step(x: Tensor) -> Tensor"));
  assert!(b200.contains("target b200  variant b200"));
  assert!(b200.contains("threads 256"));
  let mut remaining = b200.as_str();
  for op in [
    "parallel j in n",
    "load x[row, j]",
    "const 3.0",
    "add %0, %1",
    "store %2 -> out[row, j]",
  ] {
    remaining = remaining
      .split_once(op)
      .unwrap_or_else(|| panic!("missing {op} in {remaining}"))
      .1;
  }
  assert!(listing(&["--device", "a100"]).contains("threads 128"));
  assert!(!listing(&["--framework", "cpu"]).contains("threads"));
  assert!(!listing(&["--framework", "cann"]).contains("threads"));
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
      &[
        variant_with_input("tile_launch", r#", framework: "cpu""#, "", increment),
        variant_with_input("tile_launch", "", "", 0),
      ]
      .join("\n"),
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
    assert_eq!(
      plan["implementation"]["body"][0]["body"][1]["value"],
      increment
    );
    // The generated call must stay direct even when an input shares
    // the name of the private adapter.
    let host = functions.iter().find(|f| f["name"] == name).unwrap();
    assert_eq!(tile_key(host), name);
    assert_eq!(ir["tiles"][name]["variants"]["cpu"], plan["implementation"]);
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

fn rejected(source: &str, expected: &str) {
  let pkg = Package::single(source);
  let error = pkg.render(&pkg.check().unwrap_err());
  assert!(error.contains(expected), "{source}\n{error}");
  assert!(error.contains("main.goo:"), "{error}");
}

#[test]
fn every_variant_is_checked_before_execution() {
  let [base, cuda, cann, b200] = variants();
  rejected(&cuda, "needs a fallback");
  for (source, expected) in [
    (
      base.replace("x: Tensor", "x: float"),
      "at least one `Tensor`",
    ),
    (base.replace("x: Tensor", "x: Tile"), "expected `Tensor`"),
    (base.replace("x: Tensor", "x: [float]"), "expected `Tensor`"),
    (
      base.replace("x: Tensor", "x: Tensor, x: Tensor"),
      "duplicate tile parameter",
    ),
    (base.replace("-> Tensor", "-> float"), "returns a `Tensor`"),
    (base.replace("step(", "step<T>("), "do not take generics"),
    (
      base.replace("x: Tensor", "x: Tensor, a: float = 2.0"),
      "do not take generics",
    ),
    (
      base.replace("kernel(m)", "kernel(m, threads: 48)"),
      "power of two",
    ),
    (
      base.replace("kernel(m)", "kernel(m, threads: n)"),
      "power of two",
    ),
    (
      base.replace("tile)]", "tile, threads: 64)]"),
      "on `tile::kernel",
    ),
    (
      base.replace("tile)]", "tile, typo: 64)]"),
      "unknown tile option",
    ),
    (
      variant(r#", framework: "cann", device: "b200""#, "", 0),
      "requires framework",
    ),
    (variant(r#", device: "cuda""#, "", 0), "unknown tile device"),
    (
      variant(r#", framework: "b200""#, "", 0),
      "unknown tile framework",
    ),
    (
      variant(r#", device: "a100", device: "b200""#, "", 0),
      "duplicate tile option",
    ),
  ] {
    rejected(&source, expected);
  }
  for (variant, expected) in [
    (
      variant(r#", framework: "cpu""#, ", threads: 64", 0),
      "only CUDA",
    ),
    (base.clone(), "duplicate `default`"),
    (format!("{b200}\n{b200}"), "duplicate `b200`"),
    (
      format!(
        "{b200}\n{}",
        b200.replace("device:", "framework: \"cuda\", device:")
      ),
      "duplicate `b200`",
    ),
    (
      cann.replace("x[row, j] + 2", "println(x)"),
      "unsupported expression",
    ),
    (cann.replace("pub fn", "fn"), "must match"),
    (
      cann.replace("x: Tensor", "x: Tensor, w: Tensor"),
      "must match",
    ),
    (cann.replace("x: Tensor", "v: Tensor"), "must match"),
    (
      cann
        .replace("tile::empty_like(x)", "tile::empty::<f32>([m])")
        .replace(
          "for j in tile::parallel(n) {\n      out[row, j] = x[row, j] + 2;\n    }",
          "out[row] = 2;",
        ),
      "agree on tensor",
    ),
  ] {
    rejected(&format!("{base}\n{variant}"), expected);
  }
}

#[test]
fn check_the_grid_memory_and_index_spaces() {
  let rms = include_str!("../../examples/tile_ops/src/norm.goo")
    .split("\n#[kernel(")
    .next()
    .unwrap();
  let store = "squares[j] = x[row, j] * x[row, j];";
  for (from, to, error) in [
    ("let (m, n)", "let (m, m)", "fresh tile binding"),
    ("x.shape", "x.stride", "dimensions"),
    ("tile::kernel(m,", "tile::kernel(n,", "row count"),
    ("tile::parallel(n)", "tile::parallel(m)", "row width"),
    ("tile::parallel(n)", "0..n", "tile::parallel"),
    (
      "tile::alloc_fragment::<f32>([n])",
      "tile::alloc_fragment([n])",
      "::<f32>",
    ),
    ("<f32>", "<int>", "::<f32>"),
    ("<f32>([n])", "<f32>([m])", "row width"),
    ("let squares", "let mut squares", "immutable"),
    ("x[row, j]", "x[j, row]", "current row index"),
    ("x[row, j]", "x[row, 0]", "parallel index"),
    ("x[row, j]", "x[row, j+1]", "parallel index"),
    ("x[row, j]", "x[j]", "both matrix and vector"),
    ("weight[j]", "weight[row]", "parallel index"),
    (store, "squares[j] = squares[j] * 2;", "before reading"),
    (store, "x[row, j] = 1;", "read-only"),
    (store, "squares[j] = out[row, j];", "write-only"),
    (
      store,
      "squares[j] = tile::reduce_sum(squares);",
      "outside `tile::parallel`",
    ),
    (store, "let v = 4;", "must write"),
    (
      "tile::reduce_sum(squares)",
      "tile::reduce_sum(x)",
      "initialized scratch",
    ),
    ("let scale =", "let scale = j +", "unknown tile binding"),
    (
      "let scale =",
      "let scale = x[row, j] +",
      "inside `tile::parallel`",
    ),
    ("let scale =", "let scale = v +", "unknown tile binding"),
    (
      "out[row, j] =",
      "out[row, j] = 1; out[row, j] =",
      "exactly once",
    ),
    ("out[row, j] =", "squares[j] =", "never writes"),
    ("out[row, j] =", "out[row] =", "vector or scratch"),
    (
      "let scale =",
      "tile::copy(squares, squares); let scale =",
      "distinct buffers",
    ),
    (
      "let scale =",
      "tile::copy(x[row, 1..], squares); let scale =",
      "complete row",
    ),
    (
      "let scale =",
      "tile::copy(squares, x[row, ..]); let scale =",
      "read-only",
    ),
    ("  out\n", "  x\n", "newly allocated output"),
  ] {
    assert!(rms.contains(from), "{from}");
    rejected(&rms.replace(from, to), error);
  }
}

#[test]
fn preserve_the_authored_order_and_the_typed_host_boundary() {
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
pub fn normalize(x: Tensor, scale: float, w: Tensor) -> Tensor {
  let (m, n) = x.shape;
  let out = tile::empty_like(x);
  with row = tile::kernel(m) {
    let data = tile::alloc_shared::<f32>([n]);
    tile::copy(x[row, ..], data);
    let center: f32 = tile::reduce_mean(data);
    for j in tile::parallel(n) {
      data[j] = (data[j] - center) * scale;
    }
    let maximum = tile::reduce_max(data);
    for j in tile::parallel(n) {
      out[row, j] = data[j] * w[j] / maximum;
    }
  }
  return out;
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
  let body = &tiles["variants"]["default"]["body"];
  assert_eq!(
    operations(body),
    [
      "alloc",
      "tile::copy",
      "tile::reduce_mean",
      "bind",
      "parallel",
      "tile::reduce_max",
      "bind",
      "parallel"
    ]
  );
  assert_eq!(body[2]["args"][0]["access"], "read");
  assert_eq!(body[5]["args"][0]["access"], "read");
  let implementation = &tiles["variants"]["default"];
  let slot = body[0]["slot"].as_u64().unwrap() as usize;
  assert_eq!(implementation["buffers"][slot]["space"], "shared");
  assert_eq!(implementation["buffers"][slot]["element"], "f32");
  assert_eq!(
    tiles["layout"]["inputs"],
    serde_json::json!(["matrix", "vector"])
  );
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
  for target in ["python", "pyi"] {
    success(root, &["check", SAMPLE, "-t", target]);
  }
  assert_eq!(
    success(root, &["test", SAMPLE, "--list"]).trim(),
    "uniform_rows"
  );
  fails(root, &["check", SAMPLE, "-t", "wasm"], "Python");
  fails(root, &["tile", SAMPLE], "select a kernel");
  write(
    root,
    "other.goo",
    "#[kernel] pub fn plain(x: float) -> float { x }",
  );
  fails(root, &["check", SAMPLE, "-t", "tilelang"], "invalid value");
  success(root, &["check", "other.goo", "-t", "ptx"]);
  let asm = success(root, &["hir", SAMPLE]);
  assert!(asm.contains("torch.Tensor"));
  let ir: Value = serde_json::from_str(&success(root, &["ir", SAMPLE])).unwrap();
  assert_eq!(
    operations(&ir["tiles"]["softmax"]["variants"]["default"]["body"]),
    [
      "alloc",
      "tile::copy",
      "tile::reduce_max",
      "bind",
      "parallel",
      "tile::reduce_sum",
      "bind",
      "parallel"
    ]
  );
  let choices = &ir["tiles"]["rms_norm"]["variants"];
  assert_eq!(choices["b200"]["threads"], 256);
  assert!(choices["cann"].is_object());
  success(root, &["build", SAMPLE, "--out-dir", "out"]);
  let run = Command::new(python::interpreter())
    .current_dir(root)
    .args([
      "-I",
      "-S",
      concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/tile_runtime.py"
      ),
      "out/tile_ops.pyc",
    ])
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{}",
    String::from_utf8_lossy(&run.stderr)
  );
  success(root, &["build", SAMPLE, "-t", "pyi", "--out-dir", "out"]);
  let pyi = fs::read_to_string(root.join("out/tile_ops.pyi")).unwrap();
  assert_eq!(pyi.matches("def rms_norm(").count(), 1);
  assert!(pyi.contains("eps: float) -> _torch.Tensor"));
}

#[cfg(bundled_native_runtime)]
#[test]
fn one_source_module_can_mix_four_backends() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  success(root, &["check", MIXED]);
  let plan = success(root, &["tile", MIXED, "--kernel", "probabilities"]);
  assert!(plan.contains("probabilities"));
  let ir = success(root, &["ir", MIXED]);
  for target in ["native", "wasm"] {
    assert!(ir.contains(&format!("\"target\": \"{target}\"")));
  }
  success(root, &["build", MIXED, "-o", "model.pyc"]);
  for file in ["model.pyc", "model.pyc.native.so"] {
    assert!(root.join(file).is_file());
  }
  assert_eq!(
    root.join("model.pyc.wasm.so").is_file(),
    cfg!(bundled_wasm_host)
  );
  #[cfg(bundled_wasm_host)]
  {
    let result = success(root, &["test", MIXED]);
    assert!(result.contains("1 passed, 0 failed"));
  }
}

#[cfg(bundled_native_runtime)]
#[test]
#[ignore = "requires TileLang, PyTorch and matching CPython headers, GOO_DEVICE=cuda for GPU"]
fn mixed_pipeline_matches_pytorch() {
  let dir = tempdir().unwrap();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  let result = Command::new(GOO)
    .current_dir(dir.path())
    .env("GOO_DEVICE", &device)
    .args(["--python-version", support::python_version(), "run", MIXED])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  assert!(String::from_utf8_lossy(&result.stdout).contains(&format!("matched on {device}")));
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
  let normal = success(
    dir.path(),
    &["tile", SAMPLE, "--kernel", "rms_norm", "--emit", "tir"],
  );
  assert_eq!(normal.matches("T.parallel(1024)").count(), 2, "{normal}");
  assert!(
    normal.contains("goo_squares =")
      && normal.contains("for goo_row in T.thread_binding")
      && normal.contains("for goo_j in T.parallel")
      && normal.contains("goo_scale: T.float32")
      && !normal.contains("T.copy(")
  );
  let tail = inspect("tir", &[]);
  assert_eq!(tail.matches("T.parallel(128)").count(), 2, "{tail}");
  assert_eq!(tail.matches("if goo_j < 37:").count(), 2, "{tail}");
  assert!(
    tail.contains("goo_squares[goo_j] = T.float32(0.0)"),
    "{tail}"
  );
  let cached = success(
    dir.path(),
    &[
      "tile", SAMPLE, "--kernel", "rms_norm", "--emit", "tir", "--device", "b200",
    ],
  );
  assert!(
    cached.contains("T.copy(") && cached.contains("values =") && cached.contains("T.reduce("),
    "{cached}"
  );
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
    include_str!("../fixtures/tilelang_probes.goo"),
  );
  let mut bodies = variants().to_vec();
  bodies[3] = variant(r#", device: "b200""#, ", threads: 256", 4);
  bodies.push(variant(r#", device: "rtx_3080_ti""#, ", threads: 32", 3));
  write(
    root,
    "src/marker.goo",
    &bodies.join("\n").replace("fn step", "fn marker"),
  );
  for (target, suffix) in [("python", "pyc"), ("extension", "so")] {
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
  for target in ["python", "native"] {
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
