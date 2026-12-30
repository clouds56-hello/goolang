//! Physical partitions remain responsible for copy origins even if
//! individual blocks visit only part of the partition.
use super::*;

fn guide() -> &'static str {
  include_str!("../../rfcs/0317-pipeline-bounds.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0
}

#[test]
fn pipeline_indices_and_intervals_have_distinct_roles() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "ops.goo", guide());
  let plan = preview(root, &["--dim", "rows=4"]);
  let grid = &plan["implementation"]["grid"];
  assert_eq!(grid[0]["reverse"], true);
  assert_eq!(grid[0]["axis"], "rows");
  assert!(grid[1].get("reverse").is_none());
  let ops = &plan["implementation"]["body"];
  assert_eq!(ops[1]["value"]["index"], true);
  let window = &ops[2];
  assert_eq!(window["axis"]["axis"], "rows");
  assert_eq!(window["axis"]["step"], 1);
  assert_eq!(window["start"]["method"], "sub");
  assert_eq!(window["end"]["name"], "limit");
  assert_eq!(window["stages"], 2);
  assert_eq!(window["body"][0]["args"][0]["offsets"][1], window["axis"]);
  assert_eq!(ops[3]["args"][1]["offsets"][1]["index"], "row");
  success(root, &["build", "ops.goo", "-o", "guide.pyc"]);
}

#[test]
fn reversal_maps_blocks_without_changing_the_partition() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = r#"
#[kernel(tile)]
pub fn copy_rows(x: Tensor) -> Tensor {
  let (m, n) = x.shape;
  let y = tile::empty_like(x);
  with i = tile::kernel(tile::reverse(tile::ceildiv(m, 16))) {
    let part = tile::alloc_shared([16, n]);
    tile::copy(x[i * 16, 0], part);
    tile::copy(part, y[i * 16, 0]);
  }
  y
}
"#;
  write(root, "ops.goo", source);
  let plan = preview(root, &["--dim", "m=33"]);
  let listing = success(root, &["tile", "ops.goo", "--emit", "schedule"]);
  assert!(
    listing.contains("grid i in reverse(ceildiv(m, 16))"),
    "{listing}"
  );
  let kernel = &plan["implementation"];
  let partition = serde_json::json!({"index":"i", "axis":"m", "step":16});
  assert_eq!(kernel["grid"][0]["reverse"], true);
  assert_eq!(kernel["grid"][0]["step"], 16);
  for (op, arg) in [(0, 0), (1, 1)] {
    assert_eq!(kernel["body"][op]["args"][arg]["offsets"][0], partition);
  }
  rejected(&source.replace("y[i * 16", "y[i * 8"), "partition of");
  for args in ["", "rows, rows", "rows, step: 2", "tile::reverse(rows)"] {
    rejected(
      &guide().replace("tile::reverse(rows)", &format!("tile::reverse({args})")),
      "tile::reverse(count)",
    );
  }
  rejected(
    &guide().replace("pipelined(rows,", "pipelined(tile::reverse(rows),"),
    "on a grid axis",
  );
}

#[test]
fn bounds_are_integral_and_resolved_before_the_loop() {
  let reordered = guide().replace(
    "start: row - 1, end: limit, stages: 2",
    "stages: 1, end: tile::max(tile::min(limit, rows), 0), start: -2147483648",
  );
  Package::single(reordered).check().unwrap();
  for (arg, message) in [
    ("start: -2147483649", "32-bit index literal"),
    ("end: 2147483648", "32-bit index literal"),
    ("end: i", "unknown tile scalar"),
    ("end: j", "unknown tile scalar"),
    ("end: empty", "integer tile index"),
    ("end: row / 2", "integer tile index"),
    ("end: 2.0", "integer tile index"),
    ("start: tile::min(row, 2.0)", "integer tile index"),
    ("end: tile::ceildiv(0.5, 32)", "integer tile index"),
    ("end: tile::ceildiv(row, 0)", "positive tile size"),
    ("start: tile::floordiv(row, width)", "constant tile size"),
    ("stride: 2", "expected `start`"),
    ("start: 0, start: 1", "duplicate"),
    ("end: 1, end: 2", "duplicate"),
    ("stages: 1, stages: 2", "duplicate"),
  ] {
    rejected(
      &guide().replace("start: row - 1, end: limit, stages: 2", arg),
      message,
    );
  }
  rejected(
    &guide().replace("row + 2", "row + 2.0"),
    "integer tile index",
  );
  rejected(
    &guide().replace("row - 2", "row - 2.0"),
    "integer tile index",
  );
  rejected(
    &guide().replace("x[b, i, 0]", "x[b, i * 2, 0]"),
    "partition of",
  );
}

#[test]
fn clipped_pipeline_does_not_initialize_scratch() {
  // part is valid after a complete traversal because rows is nonempty.
  let last = guide().replace("tile::copy(total, out", "tile::copy(part, out");
  let options = ", start: row - 1, end: limit, stages: 2";
  Package::single(last.replace(options, "")).check().unwrap();
  for interval in [", start: row", ", end: limit", options] {
    rejected(
      &last.replace(options, interval),
      "fill `part` before reading",
    );
  }
}

#[test]
#[ignore = "requires TileLang, PyTorch and a C++ compiler, GOO_DEVICE=cuda for GPU"]
fn run_clipped_pipelines_and_tuned_attention() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", "[package]\nname = 'bounded'\n");
  write(root, "src/window.goo", guide());
  write(root, "src/pack.goo", super::blocks::ORDERED);
  // floor((3 * row - 1) / 3) + 1 is row, even for a negative numerator
  // at row zero. Rounding up i32::MAX must not wrap the endpoint.
  let suffix = guide()
    .split_once("fn main()")
    .unwrap()
    .0
    .replace("neighbor_sum", "suffix_sum")
    .replace("row - 2", "(rows - row - 1) * 32")
    .replace("row + 2", "2147483647")
    .replace(
      "start: row - 1, end: limit",
      "start: tile::floordiv(row * 3 - 1, 3) + 1, end: tile::ceildiv(limit, 32)",
    );
  write(root, "src/suffix.goo", &suffix);
  write(
    root,
    "src/flash.goo",
    include_str!("../../examples/transformer_kernels/src/flash.goo"),
  );
  write(
    root,
    "src/flash_backward.goo",
    include_str!("../../examples/transformer_kernels/src/flash_backward.goo"),
  );
  write(
    root,
    "src/measure.goo",
    r#"
use python::torch::Tensor;
use flash::flash_fwd;
use flash_backward::{flash_dq, flash_dkv};

pub fn measure_fwd(
  q: Tensor, k: Tensor, v: Tensor, scale: float, causal: bool,
) -> (Tensor, Tensor) {
  flash_fwd::<_>(q, k, v, scale, causal)
}

pub fn measure_bwd(
  q: Tensor, k: Tensor, v: Tensor, out: Tensor, lse: Tensor,
  grad: Tensor, scale: float, causal: bool,
) -> (Tensor, Tensor, Tensor) {
  let (dq, delta) = flash_dq::<_>(q, k, v, grad, out, lse, scale, causal);
  let (dk, dv) = flash_dkv::<32, _>(q, k, v, grad, lse, delta, scale, causal);
  (dq, dk, dv)
}
"#,
  );
  success(root, &["build", "-o", "bounded.pyc"]);
  let out = Command::new(python::interpreter())
    .current_dir(root)
    .args([
      "-P",
      concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/check_tile_bounds.py"
      ),
    ])
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "{}\n{}",
    String::from_utf8_lossy(&out.stdout),
    String::from_utf8_lossy(&out.stderr)
  );
}
