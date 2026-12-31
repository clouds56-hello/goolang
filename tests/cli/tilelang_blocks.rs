//! The small row language and multidimensional launches use the same
//! host and dispatch machinery. Check the block program without a JIT.
use super::*;

const BLOCKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/transformer_kernels");
const MATRIX: &str = include_str!("../../examples/transformer_kernels/src/matrix.goo");
const FLASH: &str = include_str!("../../examples/transformer_kernels/src/flash.goo");
const DEEPSEEK: &str = include_str!("../../examples/transformer_kernels/src/deepseek.goo");

pub(super) const ORDERED: &str = r#"
#[kernel(tile)]
pub fn pack(x: Tensor) -> Tensor {
  let (b, h, m, d) = x.shape;
  let out = tile::empty([b, h, m, d], order: [h, m, b, d]);
  with grid = tile::kernel(b, h, m, threads: 32) {
    let (i, j, k) = grid;
    let row = tile::alloc_shared([d]);
    tile::copy(x[i, j, k, 0], row);
    tile::copy(row, out[i, j, k, 0]);
  }
  out
}
"#;

fn inspect(root: &Path, name: &str, extra: &[&str]) -> Value {
  let mut args = vec!["tile", BLOCKS, "--kernel", name];
  args.extend_from_slice(extra);
  serde_json::from_str(&success(root, &args)).unwrap()
}

#[test]
fn matrix_tiles_and_both_product_orientations() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let plan = inspect(
    root,
    "matmul",
    &["--dim", "k=39", "--dim", "n=51", "--dim", "m=33"],
  );
  assert_eq!(
    plan["dimensions"],
    serde_json::json!({"m":33,"n":51,"k":39})
  );
  let imp = &plan["implementation"];
  assert_eq!(imp["grid"][0]["axis"], "n");
  assert_eq!(imp["grid"][0]["step"], 64);
  assert_eq!(imp["grid"][1]["axis"], "m");
  assert_eq!(buffer(imp, "lhs")["space"], "shared");
  assert_eq!(buffer(imp, "acc")["element"], "f32");
  let ops = &imp["body"];
  assert_eq!(operations(ops), ["tile::clear", "pipelined", "tile::copy"]);
  assert_eq!(ops[1]["stages"], 2);
  assert_eq!(
    operations(&ops[1]["body"]),
    ["tile::copy", "tile::copy", "tile::gemm"]
  );
  assert_eq!(ops[1]["body"][2]["transpose_b"], false);
  let nt = inspect(root, "gemm_nt", &[]);
  assert_eq!(
    nt["implementation"]["body"][1]["body"][2]["transpose_b"],
    true
  );
  assert_eq!(
    nt["layout"]["tensors"][1]["axes"],
    serde_json::json!(["n", "k"])
  );
  let sink = inspect(root, "mhc_sinkhorn", &["--dim", "n=4"]);
  let body = sink["implementation"]["body"].as_array().unwrap();
  let serial = body.iter().find(|op| op["op"] == "serial").unwrap();
  assert_eq!(serial["count"], 9);
  assert_eq!(serial["body"][0]["dim"], 1);
  assert_eq!(serial["body"][2]["dim"], 0);
}

#[test]
fn one_axis_grid_can_move_a_vector_tile() {
  let src = r#"
#[kernel(tile)]
pub fn copy_vector(x: Tensor) -> Tensor {
  let (n,) = x.shape;
  let out = tile::empty_like(x);
  let size = 128;
  with block = tile::kernel(tile::ceildiv(n, size)) {
    let part = tile::alloc_fragment([size]);
    tile::copy(x[block * size], part);
    tile::copy(part, out[block * size]);
  }
  out
}
"#;
  let dir = tempdir().unwrap();
  write(dir.path(), "ops.goo", src);
  let plan = preview(dir.path(), &["--dim", "n=133"]);
  let ops = &plan["implementation"]["body"];
  assert_eq!(ops[0]["args"][0]["offsets"][0]["step"], 128);
  assert_eq!(ops[1]["args"][1]["offsets"][0]["index"], "block");
  rejected(
    &src.replace("out[block * size]", "out[block]"),
    "partition of",
  );
  let redundant = src.replace(
    "with block = tile::kernel(tile::ceildiv(n, size)) {",
    "with grid = tile::kernel(tile::ceildiv(n, size), n) { let (block, extra) = grid;",
  );
  rejected(&redundant, "each grid index exactly once");
  rejected(
    &src.replace("x.shape", "tile::shape::<f32>(x)"),
    "supply the storage dtype",
  );
}

#[test]
fn output_order_preserves_logical_axes_and_requires_a_dense_permutation() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "ops.goo", ORDERED);
  let plan = preview(root, &[]);
  let output = &plan["layout"]["outputs"][0];
  assert_eq!(output["axes"], serde_json::json!(["b", "h", "m", "d"]));
  assert_eq!(output["permute"], serde_json::json!([2, 0, 1, 3]));
  let listing = success(root, &["tile", "ops.goo", "--emit", "schedule"]);
  assert!(
    listing.contains("store out in order [h, m, b, d]"),
    "{listing}"
  );
  let order = "[h, m, b, d]";
  for invalid in ["[b, b, m, d]", "[h, b, d]", "[h, m, b, d, d]"] {
    rejected(
      &ORDERED.replace(order, invalid),
      "each output dimension once",
    );
  }
  rejected(&ORDERED.replace(order, "[b, h, d, m]"), "last output axis");
  rejected(&ORDERED.replace("order:", "storage:"), "optional `order`");
  rejected(
    &ORDERED
      .replace(order, "[b, h, h, d]")
      .replace("[b, h, m, d]", "[b, h, h, d]"),
    "each output dimension once",
  );
  let device = ORDERED
    .replace("#[kernel(tile)]", "#[kernel(tile, device: \"b200\")]")
    .replace(order, "[b, h, m, d]");
  rejected(&format!("{ORDERED}\n{device}"), "agree on tensor");
}

#[test]
fn grouped_reads_require_an_exact_partition_and_a_single_writer() {
  let tmp = tempdir().unwrap();
  let args = ["--dim", "heads=6", "--dim", "kv_heads=2"];
  let plan = inspect(tmp.path(), "flash_fwd", &args);
  assert_eq!(
    plan["layout"]["groups"],
    serde_json::json!([["heads", "kv_heads"]])
  );
  let listing = success(
    tmp.path(),
    &[
      "tile",
      BLOCKS,
      "--kernel",
      "flash_fwd",
      "--emit",
      "schedule",
    ],
  );
  assert!(listing.contains("tile::group(h, kv_heads)"), "{listing}");
  for bad in ["kv_heads=3", "kv_heads=8"] {
    fails(
      tmp.path(),
      &[
        "tile",
        BLOCKS,
        "--kernel",
        "flash_fwd",
        "--dim",
        "heads=4",
        "--dim",
        bad,
      ],
      "must be divisible by kv_heads",
    );
  }

  let group = "tile::group(h, kv_heads)";
  for (bad, error) in [
    ("tile::group(h)", "grid_index, dimension"),
    ("tile::group(h, heads)", "input dimension"),
    ("tile::group(bq, kv_heads)", "unit-step grid index"),
    ("tile::group(bk, kv_heads)", "unit-step grid index"),
    ("h", "partition of `kv_heads`"),
  ] {
    rejected(&FLASH.replace(group, bad), error);
  }
  for (before, after) in [
    ("x[i, j, k, 0]", "x[i, j, k, tile::group(k, d)]"),
    ("out[i, j, k, 0]", "out[i, tile::group(j, h), k, 0]"),
  ] {
    rejected(&ORDERED.replace(before, after), "leading input axis");
  }
}

#[test]
fn attention_specializations_are_bounded_and_typed() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let plain = inspect(root, "flash_fwd", &[]);
  let masked = inspect(
    root,
    "flash_fwd",
    &[
      "--flag", "causal", "--dim", "m=65", "--dim", "n=1025", "--dim", "dim=37",
    ],
  );
  assert_eq!(plain["flags"], serde_json::json!([false]));
  assert_eq!(masked["flags"], serde_json::json!([true]));
  assert_eq!(plain["implementation"], masked["implementation"]);
  assert_eq!(
    masked["layout"]["outputs"][1],
    serde_json::json!({"axes":["batch","heads","m"],"f32":true})
  );
  let schedule = &masked["implementation"];
  assert_eq!(schedule["grid"][2]["reverse"], true);
  assert_eq!(
    masked["layout"]["outputs"][0]["permute"],
    serde_json::json!([0, 2, 1, 3])
  );
  let buffers = schedule["buffers"].as_array().unwrap();
  for buf in buffers
    .iter()
    .filter(|b| b["space"] == "shared" || b["space"] == "fragment")
  {
    let axes = buf["shape"].as_array().unwrap();
    assert!(!axes.iter().any(|v| v == "n" || v == "m"), "{buf}");
  }
  let body = schedule["body"].as_array().unwrap();
  let pipeline = body.iter().find(|op| op["op"] == "pipelined").unwrap();
  let steps = operations(&pipeline["body"]);
  assert_eq!(steps.iter().filter(|&&s| s == "tile::gemm").count(), 2);
  assert_eq!(
    steps
      .iter()
      .filter(|&&s| matches!(s, "tile::reduce_max" | "tile::reduce_sum"))
      .count(),
    2
  );
  let dkv = inspect(root, "flash_dkv", &[]);
  assert_eq!(dkv["layout"]["tensors"][4]["f32"], true);
  assert_eq!(
    dkv["implementation"]["outputs"],
    serde_json::json!(["dk", "dv"])
  );

  success(root, &["check", BLOCKS, "-t", "python"]);
  fails(
    root,
    &["check", BLOCKS, "-t", "wasm"],
    "Use --target python",
  );
  success(root, &["build", BLOCKS, "-t", "python", "-o", "ops.pyc"]);
  success(root, &["build", BLOCKS, "-t", "pyi", "-o", "ops.pyi"]);
  let stub = fs::read_to_string(root.join("ops.pyi")).unwrap();
  assert!(stub.contains("causal: bool,"));
  assert!(stub.contains("-> tuple[_torch.Tensor, _torch.Tensor]:"));
  assert!(stub.contains("-> tuple[_torch.Tensor, _torch.Tensor, _torch.Tensor]:"));
  assert!(!stub.contains("block_launch"));
  assert_eq!(
    success(root, &["test", BLOCKS, "-t", "python", "--list"]).trim(),
    "masked_rows"
  );
}

#[test]
fn reject_unbound_axes_incompatible_products_and_conflicting_writes() {
  for (src, from, to, message) in [
    (MATRIX, "let (m, n) = b.shape;", "", "physical shape of"),
    (
      MATRIX,
      "let (bx, by) = grid",
      "let (bx, by, bz) = grid",
      "one index per grid",
    ),
    (
      MATRIX,
      "const BN: i32 = 64",
      "const BN: i32 = 0",
      "positive `i32` tile size",
    ),
    (
      MATRIX,
      "tile::ceildiv(n, BN)",
      "tile::ceildiv(k, BN)",
      "partition of",
    ),
    (
      MATRIX,
      "a[by * BM, p * BK]",
      "a[by * BM, p]",
      "partition of",
    ),
    (MATRIX, "stages: 2", "stages: 0", "positive tile size"),
    (MATRIX, "stages: 2", "stages: 5", "1 to 4 stages"),
    (MATRIX, "tile::clear(acc);", "", "fill `acc`"),
    (
      MATRIX,
      "tile::gemm(lhs, rhs, acc);",
      "tile::gemm(lhs, rhs, acc, transpose_b: true);",
      "matrix product",
    ),
    (
      MATRIX,
      "tile::alloc_shared([BK, BN])",
      "tile::alloc_fragment([BK, BN])",
      "shared right operand",
    ),
    (
      MATRIX,
      "tile::copy(a[by * size, bx * size], x);",
      "",
      "before reading",
    ),
    (MATRIX, "+ y[i, j]", "+ y[j, i]", "scratch extents"),
    (MATRIX, "+ y[i, j]", "+ b[i, j]", "global tensors"),
    (MATRIX, "x[i, j] =", "x[j, i] =", "scratch extents"),
    (
      MATRIX,
      "x[i, j] + y[i, j]",
      "x[i, j] > y[i, j]",
      "numeric tile value",
    ),
    (
      MATRIX,
      "let (m, n) = b.shape;",
      "let (m, n) = b.shape; let z = tile::empty_like(a);",
      "return every",
    ),
    (
      MATRIX,
      "tile::gemm(lhs, rhs, acc);",
      "tile::copy(acc, out[by * BM, bx * BN]);",
      "after the pipeline",
    ),
    (
      MATRIX,
      "tile::copy(acc, out[by * BM, bx * BN]);",
      "tile::copy(acc, out[by * BM, bx * BN]); tile::copy(acc, out[by * BM, bx * BN]);",
      "exactly once",
    ),
    (
      FLASH,
      "let (batch, heads, m, dim) = q.shape;",
      "let (batch, heads, m, dim) = q.shape; let (batch, heads, m, dim) = q.shape;",
      "bind each input",
    ),
    (FLASH, "(out, lse)", "(out, out)", "distinct tile outputs"),
    (FLASH, "if keep", "if 2.0", "boolean tile condition"),
    (
      FLASH,
      "scores, partial, dim: 1",
      "acc, partial, dim: 0",
      "f32 vector",
    ),
    (
      FLASH,
      "tile::reduce_max(scores, current, dim: 1)",
      "tile::reduce_max(scores, partial, dim: 3)",
      "reduction axis",
    ),
    (
      DEEPSEEK,
      "tile::serial(9)",
      "tile::serial(0)",
      "positive tile size",
    ),
    (
      DEEPSEEK,
      "tile::copy(mix, out[token, 0, 0]);",
      "tile::copy(mix, logits[token, 0, 0]);",
      "read-only",
    ),
  ] {
    assert!(src.contains(from), "{from}");
    rejected(&src.replacen(from, to, 1), message);
  }
}

#[test]
fn preview_checks_physical_dimensions_and_specialization_flags() {
  let tmp = tempdir().unwrap();
  for (tail, message) in [
    (&["--dim", "m=0"][..], "positive size"),
    (&["--dim", "oops=1"], "unknown tile dimension"),
    (
      &["--dim", "m=3", "--dim", "m=4"],
      "duplicate tile dimension",
    ),
    (&["--dim", "m=65536", "--dim", "dim=65536"], "32-bit index"),
    (&["--flag", "scale"], "unknown boolean"),
    (
      &["--flag", "causal", "--flag", "causal"],
      "duplicate tile flag",
    ),
    (&["--width", "33"], "physical dimensions"),
  ] {
    let mut cmd = vec!["tile", BLOCKS, "--kernel", "flash_fwd"];
    cmd.extend_from_slice(tail);
    fails(tmp.path(), &cmd, message);
  }
  fails(
    tmp.path(),
    &["tile", SAMPLE, "--kernel", "softmax", "--dim", "n=32"],
    "last-axis",
  );
}

#[test]
fn block_overrides_share_a_tensor_contract() {
  let src = MATRIX.split("\n#[kernel(tile, tune:").next().unwrap();
  let special = src
    .replace("#[kernel(tile)]", "#[kernel(tile, device: \"b200\")]")
    .replace("let size = 32", "let size = 64");
  let dir = tempdir().unwrap();
  write(dir.path(), "ops.goo", &format!("{special}\n{src}"));
  assert_eq!(
    preview(dir.path(), &["--device", "b200"])["implementation"]["grid"][0]["step"],
    64
  );
  assert_eq!(
    preview(dir.path(), &["--device", "h100"])["implementation"]["grid"][0]["step"],
    32
  );
  let changed = special.replace("tile::empty_like(a)", "tile::empty::<f32>([m,n])");
  rejected(&format!("{src}\n{changed}"), "agree on tensor");
}

#[test]
#[ignore = "requires TileLang and PyTorch, no device"]
fn inspect_tiled_ir() {
  let tmp = tempdir().unwrap();
  let tir = success(
    tmp.path(),
    &[
      "tile",
      BLOCKS,
      "--kernel",
      "flash_fwd",
      "--dim",
      "m=47",
      "--dim",
      "n=97",
      "--flag",
      "causal",
      "--emit",
      "tir",
      "--dtype",
      "float16",
    ],
  );
  assert_eq!(tir.matches("T.gemm(").count(), 2, "{tir}");
  assert_eq!(tir.matches("T.reduce(").count(), 2, "{tir}");
  assert!(
    tir.contains("T.serial(T.max(0, T.min(4,")
      && tir.contains("goo_keys")
      && tir.contains("goo_bk")
      && tir.contains("output1"),
    "{tir}"
  );
  let fixed = success(
    tmp.path(),
    &[
      "tile", BLOCKS, "--kernel", "matmul", "--const", "BM=64", "--dim", "m=65", "--dim", "n=51",
      "--dim", "k=39", "--dtype", "float16", "--emit", "tir",
    ],
  );
  assert!(
    fixed.contains("goo_by in T.thread_binding(2,")
      && fixed.contains("goo_acc = T.sblock_alloc_buffer((64, 64)")
      && fixed.contains("x0[goo_by * 64, goo_p * 32]"),
    "{fixed}"
  );
  let src = success(
    tmp.path(),
    &[
      "tile", BLOCKS, "--kernel", "matmul", "--dtype", "float16", "--dim", "k=39", "--emit",
      "source",
    ],
  );
  assert!(
    src.contains("__global__") && src.contains("goo_tile_matmul"),
    "{src}"
  );
  let ascend = success(
    tmp.path(),
    &[
      "tile",
      BLOCKS,
      "--kernel",
      "flash_fwd",
      "--framework",
      "cann",
      "--flag",
      "causal",
      "--dim",
      "m=47",
      "--dim",
      "n=97",
      "--dim",
      "batch=2",
      "--dim",
      "heads=3",
      "--dtype",
      "float16",
      "--emit",
      "source",
    ],
  );
  assert!(
    ascend.contains("__vector__")
      && ascend.contains("goo_tile_flash_fwd")
      && ascend.contains("block_idx"),
    "{ascend}"
  );
}

#[test]
#[ignore = "requires TileLang, PyTorch and a C++ compiler, GOO_DEVICE=cuda for GPU"]
fn train_rotary_decoder_with_goo_kernels() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for source in [
    concat!(env!("CARGO_MANIFEST_DIR"), "/workloads/rotary_lm"),
    BLOCKS,
    concat!(env!("CARGO_MANIFEST_DIR"), "/examples/llama_step.goo"),
  ] {
    success(root, &["build", source, "--out-dir", "llama"]);
  }
  let mut cmd = Command::new(python::interpreter());
  cmd.current_dir(root).arg("llama/llama_step.pyc");
  if std::env::var("GOO_DEVICE").as_deref() != Ok("cuda") {
    cmd.env("CUDA_VISIBLE_DEVICES", "");
  }
  let result = cmd.output().unwrap();
  let stdout = String::from_utf8_lossy(&result.stdout);
  assert!(
    result.status.success()
      && stdout.lines().any(|line| {
        line
          .strip_prefix("loss = ")
          .and_then(|number| number.parse::<f64>().ok())
          .is_some_and(|loss| loss.is_finite() && loss > 0.0)
      }),
    "{stdout}\n{}",
    String::from_utf8_lossy(&result.stderr)
  );
}

#[test]
#[ignore = "requires TileLang, PyTorch and a C++ compiler, GOO_DEVICE=cuda for GPU"]
fn run_transformer_kernels() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  for (target, suffix) in [("python", "pyc"), ("extension", "so")] {
    if target == "extension" && std::env::var_os("GOO_TEST_NATIVE").is_none() {
      continue;
    }
    let path = format!("{target}/transformer_kernels.{suffix}");
    success(root, &["build", BLOCKS, "-t", target, "-o", &path]);
    let trainer = concat!(env!("CARGO_MANIFEST_DIR"), "/workloads/byte_lm");
    let model = format!("{target}/byte_lm.{suffix}");
    success(root, &["build", trainer, "-t", target, "-o", &model]);
    let result = Command::new(python::interpreter())
      .current_dir(root)
      .args([
        "-P",
        concat!(
          env!("CARGO_MANIFEST_DIR"),
          "/tests/fixtures/check_transformer_kernels.py"
        ),
        &path,
        &device,
      ])
      .output()
      .unwrap();
    let out = String::from_utf8_lossy(&result.stdout);
    assert!(
      result.status.success(),
      "{target}\n{out}\n{}",
      String::from_utf8_lossy(&result.stderr)
    );
    assert!(out.contains("Transformer kernels passed"), "{out}");
  }
}
