//! Constants are resolved after lexical lookup and before host emission.
use super::*;
use serde_json::json;

const MATRIX: &str = include_str!("../../examples/transformer_kernels/src/matrix.goo");

fn row(selector: &str, threads: u32) -> String {
  variant(selector, ", threads: THREADS", 0).replace(
    "fn step(",
    &format!("fn step<const THREADS: i32 = {threads}>("),
  )
}

#[test]
fn inspection_distinguishes_schedule_constants_from_tensor_extents() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "ops.goo", MATRIX);
  let plan = preview(root, &["--kernel", "matmul", "--dim", "m=73"]);
  assert_eq!(plan["const_parameters"], json!(["BM", "BN", "BK"]));
  assert_eq!(plan["const_defaults"], json!({"BM":32, "BN":64, "BK":32}));
  assert_eq!(
    plan["parameters"],
    json!([["a", "tensor"], ["b", "tensor"]])
  );
  let base = &plan["implementation"];
  assert_eq!(base["constants"], json!({"BM":32,"BN":64,"BK":32}));
  assert_eq!(base["grid"][1]["step"], 32);
  assert_eq!(buffer(base, "acc")["shape"], json!([32, 64]));
  assert!(base.get("candidates").is_none());
  let auto = preview(
    root,
    &["--kernel", "matmul", "--dim", "m=73", "--const", "BM=_"],
  );
  assert_eq!(auto["implementation"]["constants"], base["constants"]);
  let candidate = &auto["implementation"]["candidates"][0];
  assert_eq!(candidate["constants"], json!({"BM":64,"BN":64,"BK":32}));
  assert_eq!(candidate["grid"][1]["step"], 64);
  assert_eq!(buffer(candidate, "acc")["shape"], json!([64, 64]));
  assert_eq!(candidate["body"][2]["args"][1]["offsets"][0]["step"], 64);

  let fixed = preview(
    root,
    &[
      "--kernel", "matmul", "--dim", "m=73", "--const", "BK=16", "--const", "BN=128",
    ],
  );
  assert_eq!(fixed["dimensions"], plan["dimensions"]);
  assert_eq!(fixed["layout"], plan["layout"]);
  let imp = &fixed["implementation"];
  assert!(imp.get("candidates").is_none());
  assert_eq!(imp["constants"], json!({"BM":32,"BN":128,"BK":16}));
  assert_eq!(imp["grid"][0]["step"], 128);
  assert_eq!(buffer(imp, "rhs")["shape"], json!([16, 128]));
  let cpu = preview(
    root,
    &[
      "--kernel",
      "matmul",
      "--framework",
      "cpu",
      "--const",
      "BM=16",
    ],
  );
  assert_eq!(cpu["implementation"]["constants"]["BM"], 16);
  for (extra, message) in [
    (vec!["--const", "BM=16"], "row tiles divisible by 32"),
    (vec!["--const", "BN=23"], "column tiles divisible by 8"),
    (vec!["--const", "BK=17"], "inner tiles divisible by 16"),
    (vec!["--const", "m=64"], "unknown tile constant"),
    (vec!["--dim", "BM=64"], "unknown tile dimension"),
    (vec!["--const", "BM=0"], "positive"),
    (vec!["--const", "BM=2147483648"], "positive"),
    (vec!["--const", "BM"], "NAME=SIZE"),
    (
      vec!["--const", "BM=32", "--const", "BM=64"],
      "duplicate tile constant",
    ),
  ] {
    let mut args = vec!["tile", "ops.goo", "--kernel", "matmul"];
    args.extend(extra);
    fails(root, &args, message);
  }
}

#[test]
fn only_automatic_positions_vary_across_complete_tuples() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let matrix = MATRIX
    .replace("const BM: i32 = 32", "const BM: i32")
    .replace(
      "[(64, 64, 32)]",
      "[(64, 128, 32), (32, 64, 32), (64, 64, 32), (32, 128, 16)]",
    );
  let host = r#"
use python::torch::Tensor;
pub fn by_rows(a: Tensor, b: Tensor) -> Tensor { matmul::<_, 128, 32>(a, b) }
pub fn by_cols(a: Tensor, b: Tensor) -> Tensor { matmul::<64, _>(a, b) }
pub fn fixed(a: Tensor, b: Tensor) -> Tensor { matmul::<96>(a, b) }
"#;
  write(root, "ops.goo", &format!("{host}\n{matrix}"));
  let listing = success(
    root,
    &[
      "tile", "ops.goo", "--kernel", "matmul", "--emit", "schedule", "--const", "BN=128",
      "--const", "BK=_",
    ],
  );
  assert!(listing.contains("candidate 2 of 2"));
  assert!(listing.contains("const BM = 64, BN = 128, BK = 32"));
  assert!(listing.contains("const BM = 32, BN = 128, BK = 16"));
  assert!(listing.contains("pipelined p in ceildiv(k, 32) stages 2"));
  assert!(listing.contains("call tile::gemm(read lhs, read rhs, read/write acc)"));
  let ordinary = preview(root, &["--kernel", "matmul"]);
  assert_eq!(
    ordinary["const_defaults"],
    json!({"BM":null, "BN":64, "BK":32})
  );
  let imp = &ordinary["implementation"];
  // BM has no default, BN and BK do. Skip the first listed tuple
  // because it would change BN, even on a backend without timing.
  assert_eq!(imp["constants"], json!({"BM":32,"BN":64,"BK":32}));
  assert_eq!(imp["candidates"].as_array().unwrap().len(), 1);
  assert_eq!(
    imp["candidates"][0]["constants"],
    json!({"BM":64,"BN":64,"BK":32})
  );
  let by_rows = preview(root, &["--kernel", "matmul", "--const", "BN=128"]);
  let by_cols = preview(
    root,
    &["--kernel", "matmul", "--const", "BM=64", "--const", "BN=_"],
  );
  assert_eq!(
    by_rows["implementation"]["constants"],
    json!({"BM":64,"BN":128,"BK":32})
  );
  assert!(by_rows["implementation"].get("candidates").is_none());
  assert_eq!(
    by_cols["implementation"]["constants"],
    json!({"BM":64,"BN":128,"BK":32})
  );
  assert_eq!(
    by_cols["implementation"]["candidates"][0]["constants"],
    json!({"BM":64,"BN":64,"BK":32})
  );
  let fixed = preview(root, &["--kernel", "matmul", "--const", "BM=96"]);
  assert_eq!(
    fixed["implementation"]["constants"],
    json!({"BM":96,"BN":64,"BK":32})
  );
  assert!(fixed["implementation"].get("candidates").is_none());

  // The exact same schedules must reach the Goo adapter, with no
  // fallback to the default if an automatic selection has no match.
  let ir: Value = serde_json::from_str(&success(root, &["ir", "ops.goo"])).unwrap();
  let plans = ir["functions"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|f| f["name"].as_str().unwrap().starts_with("matmul$tile_"))
    .map(tile_key)
    .collect::<Vec<_>>();
  assert_eq!(plans.len(), 3);
  for (key, plan) in [
    ("matmul::<_, 128>", by_rows),
    ("matmul::<64, _>", by_cols),
    ("matmul::<96>", fixed),
  ] {
    assert!(plans.contains(&key), "{plans:?}");
    let selected = preview(root, &["--kernel", key]);
    assert_eq!(selected["implementation"], plan["implementation"]);
    assert_eq!(
      ir["tile_specializations"][key]["variants"]["default"],
      plan["implementation"]
    );
  }
  fails(
    root,
    &[
      "tile",
      "ops.goo",
      "--kernel",
      "matmul::<96>",
      "--const",
      "BM=64",
    ],
    "use --const with the kernel name",
  );
  fails(
    root,
    &["tile", "ops.goo", "--kernel", "matmul::<128>"],
    "unknown tile kernel",
  );
  fails(
    root,
    &["tile", "ops.goo", "--kernel", "matmul", "--const", "BN=256"],
    "no tuning schedule",
  );
  rejected(
    &format!("{}\n{matrix}", host.replace("_, 128, 32", "_, 256, 32")),
    "no tuning schedule",
  );
  rejected(
    &matrix.replace("const BN: i32 = 64", "const BN: i32 = 256"),
    "no tuning schedule",
  );
}

#[test]
fn device_then_framework_then_default_selects_the_candidates() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let cuda = row(r#", framework: "cuda", tune: [(128,), (512,)]"#, 256);
  let device = row(r#", tune: [(512,), (256,)], device: "b200""#, 512)
    .replace("THREADS: i32 = 512", "THREADS: i32");
  let default = row("", 64);
  write(root, "ops.goo", &[cuda, device, default].join("\n"));
  let plan = preview(root, &["--device", "b200"]);
  let imp = &plan["implementation"];
  assert_eq!(imp["threads"], 512);
  assert_eq!(imp["candidates"].as_array().unwrap().len(), 1);
  assert_eq!(imp["candidates"][0]["threads"], 256);
  let plan = preview(root, &["--device", "b100"]);
  let imp = &plan["implementation"];
  assert_eq!(imp["threads"], 256);
  assert!(imp.get("candidates").is_none());
  let plan = preview(root, &["--device", "b100", "--const", "THREADS=_"]);
  let imp = &plan["implementation"];
  assert_eq!(imp["threads"], 256);
  assert_eq!(imp["candidates"].as_array().unwrap().len(), 2);
  assert_eq!(imp["candidates"][0]["threads"], 128);
  assert_eq!(imp["candidates"][1]["threads"], 512);
  assert_eq!(
    preview(root, &["--framework", "cpu"])["implementation"]["threads"],
    64
  );
  let plan = preview(root, &["--device", "b200", "--const", "THREADS=32"]);
  assert_eq!(plan["selected"], "b200");
  assert_eq!(plan["implementation"]["threads"], 32);
  assert!(plan["implementation"].get("candidates").is_none());
  fails(
    root,
    &["tile", "ops.goo", "--const", "THREADS=42"],
    "power of two",
  );
}

#[test]
fn explicit_calls_share_a_private_host_adapter_and_keep_their_lexical_scope() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'parameters'\n");
  write(root, "src/products.goo", MATRIX);
  let host = r#"
use python::torch::Tensor;
use products::matmul as multiply;

pub fn via_name(a: Tensor, b: Tensor) -> Tensor { multiply::<64>(b: b, a: a) }
pub fn via_full(a: Tensor, b: Tensor) -> Tensor { multiply::<64, 64, 32>(a, b) }
pub fn via_path(a: Tensor, b: Tensor) -> Tensor { products::matmul::<64>(a, b) }
pub fn via_receiver(a: Tensor, b: Tensor) -> Tensor { a.::multiply::<64>(b) }
pub fn via_reference(a: Tensor, b: Tensor) -> Tensor {
  let product = multiply::<64>;
  product(a, b)
}
pub fn fixed_default(a: Tensor, b: Tensor) -> Tensor { multiply::<32>(a, b) }
pub fn another(a: Tensor, b: Tensor) -> Tensor { a.products::matmul::<32, 128, 16>(b) }
"#;
  write(root, "src/host.goo", host);
  let pkg = Package::load(root).unwrap();
  let (program, _, _) = pkg.check_with_mir().map_err(|e| pkg.render(&e)).unwrap();
  let stubs = python::emit_stub(&program).unwrap();
  assert!(!stubs.contains("$tile"), "{stubs}");
  assert!(!stubs.contains("BM"), "{stubs}");
  assert!(
    stubs.contains("a: _torch.Tensor, b: _torch.Tensor"),
    "{stubs}"
  );
  let ir: Value = serde_json::from_str(&success(root, &["ir"])).unwrap();
  let functions = ir["functions"].as_array().unwrap();
  let fixed: Vec<_> = functions
    .iter()
    .filter(|f| f["name"].as_str().unwrap().contains("$tile_"))
    .collect();
  // Explicitly spelling a declared default reuses the ordinary adapter.
  assert_eq!(fixed.len(), 2);
  let mut shapes = Vec::new();
  for host in fixed {
    assert_eq!(host["public"], false);
    assert_eq!(host["params"].as_array().unwrap().len(), 2);
    let key = tile_key(host);
    let plan = &ir["tile_specializations"][key];
    let name = plan["name"].as_str().unwrap();
    assert!(ir["tiles"].get(name).is_some());
    assert!(key.starts_with(&format!("{name}::<")), "{key}");
    let schedule = &plan["variants"]["default"];
    assert!(schedule.get("candidates").is_none());
    shapes.push(json!([
      buffer(schedule, "lhs")["shape"],
      buffer(schedule, "rhs")["shape"]
    ]));
  }
  for shape in [json!([[64, 32], [32, 64]]), json!([[32, 16], [16, 128]])] {
    assert!(shapes.contains(&shape), "{shapes:?}");
  }
  // A device override can give BN a different default. The full
  // argument list must then remain distinct from the short one.
  let (_, body) = MATRIX.split_once("pub fn matmul<").unwrap();
  let device = body.replace("const BN: i32 = 64", "const BN: i32 = 128");
  write(
    root,
    "src/products.goo",
    &format!("{MATRIX}\n#[kernel(tile, device: \"b200\")]\npub fn matmul<{device}"),
  );
  let ir: Value = serde_json::from_str(&success(root, &["ir"])).unwrap();
  let fixed = ir["functions"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|f| f["name"].as_str().unwrap().contains("$tile_"))
    .count();
  assert_eq!(fixed, 3);
  write(
    root,
    "src/host.goo",
    &host.replace("use products::matmul as multiply;", ""),
  );
  fails(root, &["check"], "multiply");
}

#[test]
fn bad_declarations_and_even_unselected_schedules_are_rejected() {
  let base = row("", 64);
  for (from, to, message) in [
    ("i32 = 64", "i32", "needs a default"),
    ("i32 = 64", "float = 64", "expected `i32`"),
    ("i32 = 64", "i32 = 0", "positive"),
    ("i32 = 64", "i32 = 2147483648", "positive"),
    ("i32 = 64", "i32 = -1", "positive"),
    (
      "i32 = 64",
      "i32 = 64, const THREADS: i32 = 32",
      "duplicate tile parameter",
    ),
    ("THREADS", "x", "duplicate tile parameter"),
    ("THREADS", "m", "fresh tile binding"),
    ("kernel(tile)", "kernel(tile, tune: [])", "at least one"),
    (
      "kernel(tile)",
      "kernel(tile, tune: [(64,)])",
      "duplicate tuning",
    ),
    (
      "kernel(tile)",
      "kernel(tile, tune: [(32,), (32,)])",
      "duplicate tuning",
    ),
    (
      "kernel(tile)",
      "kernel(tile, tune: [(32,64)])",
      "declaration order",
    ),
    (
      "kernel(tile)",
      "kernel(tile, tune: [(32,)], tune: [(128,)])",
      "duplicate tile option",
    ),
  ] {
    rejected(&base.replace(from, to), message);
  }
  rejected(
    &variant(", tune: [(128,)]", "", 1),
    "requires tile constant parameters",
  );
  let device = row(r#", device: "b200", tune: [(96,)]"#, 256);
  rejected(&format!("{base}\n{device}"), "power of two");
  let changed = row(r#", device: "b200""#, 256).replace("THREADS", "T");
  rejected(&format!("{base}\n{changed}"), "must match");
  let many = (1..=32)
    .map(|n| format!("({n},)"))
    .collect::<Vec<_>>()
    .join(",");
  let copy = MATRIX
    .split("\n#[kernel(tile, tune:")
    .next()
    .unwrap()
    .replace("let size = 32;", "")
    .replace("fn add(", "fn add<const size: i32 = 64>(")
    .replace("kernel(tile)", &format!("kernel(tile, tune: [{many}])"));
  rejected(&copy, "at most 32 schedules");
}

#[test]
fn explicit_arguments_must_fit_the_resolved_schedule() {
  let base = row("", 64);
  for (args, message) in [
    ("0", "positive"),
    ("-1", "positive"),
    ("2147483648", "positive"),
    ("32,128", "at most 1"),
    ("16", "power of two"),
    ("i32", "size literal"),
    ("value", "size literal"),
  ] {
    rejected(
      &format!(
        "use python::torch::Tensor;\n{base}\nfn host(x: Tensor) -> Tensor {{ step::<{args}>(x) }}"
      ),
      message,
    );
  }
  rejected(
    "fn f<T>(x: T) -> T { x } fn main() { f::<32>(0); }",
    "only tile kernels",
  );
  rejected(
    &format!(
      "use python::torch::Tensor;\n{}\nfn run(x: Tensor) -> Tensor {{ step::<32>(x) }}",
      variant("", "", 0)
    ),
    "has no constant parameters",
  );
  let stage = MATRIX
    .replace(
      "const BK: i32 = 32,",
      "const BK: i32 = 32, const STAGES: i32 = 2,",
    )
    .replace("stages: 2", "stages: STAGES")
    .replace("[(64, 64, 32)]", "[(64, 64, 32, 5)]");
  rejected(&stage, "1 to 4 stages");
  rejected(
    &MATRIX.replace("[(64, 64, 32)]", "[(16, 64, 32)]"),
    "row tiles divisible by 32",
  );
}

#[test]
#[ignore = "requires TileLang and PyTorch, GOO_DEVICE=cuda exercises tuning"]
fn checked_tuning_reuses_the_winner_and_fixed_calls_bypass_it() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  let source = [
    "use python::torch::Tensor;",
    &row(", tune: [(128,), (256,)]", 128).replace("THREADS: i32 = 128", "THREADS: i32"),
    MATRIX,
    r#"
pub fn fixed(x: Tensor) -> Tensor { step::<128>(x) }
pub fn automatic(x: Tensor) -> Tensor { step::<_>(x) }
pub fn reference(x: Tensor) -> Tensor {
  let f = step::<128>;
  f(x)
}
pub fn explicit(a: Tensor, b: Tensor) -> Tensor { a.::matmul::<64>(b) }
pub fn default_sizes(a: Tensor, b: Tensor) -> Tensor { matmul::<32, 64, 32>(a, b) }
pub fn measured(a: Tensor, b: Tensor) -> Tensor { a.::matmul::<_>(b) }
"#,
  ]
  .join("\n");
  write(root, "ops.goo", &source);
  success(root, &["build", "ops.goo", "-o", "ops.pyc"]);
  let output = Command::new(python::interpreter())
    .current_dir(root)
    .args([
      "-P",
      concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/check_tile_parameters.py"
      ),
      "ops.pyc",
      &device,
    ])
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout);
  assert!(
    output.status.success(),
    "{stdout}\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(stdout.contains("Tile parameters passed"), "{stdout}");
}
