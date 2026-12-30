//! The authored HIR and the specialized launch describe the same accesses.
use super::*;
use goolang::{
  hir::Node,
  ir::tile::Access::{self, Read, ReadWrite, Write},
};
use serde_json::json;

const MATRIX: &str = include_str!("../../examples/transformer_kernels/src/matrix.goo");
const FLASH: &str = include_str!("../../examples/transformer_kernels/src/flash.goo");
const NORM: &str = include_str!("../../examples/tile_ops/src/norm.goo");

fn nodes(root: &Node) -> Vec<&Node> {
  let mut result = vec![root];
  for child in &root.children {
    result.extend(nodes(child));
  }
  result
}

fn effects(node: &Node) -> Vec<(&str, Access)> {
  node
    .effects
    .iter()
    .map(|effect| (effect.buffer.as_str(), effect.access))
    .collect()
}

#[test]
fn matrix_calls_keep_symbolic_types_and_checked_effects() {
  let pkg = Package::single(MATRIX);
  let (ir, hir, _) = pkg.check_with_mir().unwrap();
  let matmul = hir.functions.iter().find(|f| f.name == "matmul").unwrap();
  let body = nodes(&matmul.body);
  let node = |kind, label| {
    *body
      .iter()
      .find(|n| n.kind == kind && n.label.as_deref() == Some(label))
      .unwrap()
  };
  for (binding, expected) in [
    ("(m, k)", "(i32, i32)"),
    ("lhs", "Buffer<dtype, [BM, BK], Shared>"),
    ("rhs", "Buffer<dtype, [BK, BN], Shared>"),
    ("acc", "Buffer<f32, [BM, BN], Fragment>"),
    ("out", "Buffer<dtype, [m, n], Output>"),
  ] {
    assert_eq!(node("Let", binding).ty.as_deref(), Some(expected));
  }
  for source in ["p * BK", "bx * BN", "p", "by"] {
    let index = body
      .iter()
      .find(|n| &MATRIX[n.span.start..n.span.end] == source)
      .unwrap();
    assert_eq!(index.ty.as_deref(), Some("i32"), "{source}");
  }
  let gemm = node("Call", "tile::gemm");
  assert_eq!(gemm.ty.as_deref(), Some("None"));
  assert_eq!(
    &MATRIX[gemm.span.start..gemm.span.end],
    "tile::gemm(lhs, rhs, acc)"
  );
  assert_eq!(
    effects(gemm),
    [("lhs", Read), ("rhs", Read), ("acc", ReadWrite)]
  );
  assert_eq!(effects(node("Call", "tile::clear")), [("acc", Write)]);
  assert_eq!(
    effects(node("Call", "tile::copy")),
    [("a", Read), ("lhs", Write)]
  );

  let plan = serde_json::to_value(&ir.tiles["matmul"]).unwrap();
  assert!(!plan.to_string().contains("\"span\""));
  let imp = &plan["variants"]["default"];
  assert_eq!(
    buffer(imp, "a"),
    &json!({
      "name": "a", "shape": ["m", "k"], "element": "dtype", "space": "input"
    })
  );
  assert_eq!(buffer(imp, "acc")["shape"], json!([32, 64]));
  let call = &imp["body"][1]["body"][2];
  assert_eq!(call["op"], "call");
  assert_eq!(call["intrinsic"], "tile::gemm");
  for (i, effect) in gemm.effects.iter().enumerate() {
    assert_eq!(call["args"][i]["name"], effect.buffer);
    assert_eq!(call["args"][i]["access"], json!(effect.access));
  }
}

#[test]
fn row_reductions_and_indexed_accesses_are_local_to_their_variant() {
  let (ir, hir, _) = Package::single(NORM).check_with_mir().unwrap();
  let plan = serde_json::to_value(&ir.tiles["rms_norm"]).unwrap();
  let norm = hir.functions.iter().find(|f| f.name == "rms_norm").unwrap();
  for variant in &norm.body.children {
    let target = variant.label.as_deref().unwrap();
    let imp = &plan["variants"][target];
    assert_eq!(buffer(imp, "weight")["shape"], json!(["n"]));
    assert_eq!(buffer(imp, "x")["shape"], json!(["m", "n"]));
    let body = nodes(variant);
    let reduction = if target == "cann" {
      "tile::reduce_mean"
    } else {
      "tile::reduce_sum"
    };
    let call = body
      .iter()
      .find(|n| n.kind == "Call" && n.label.as_deref() == Some(reduction))
      .unwrap();
    assert_eq!(call.ty.as_deref(), Some("f32"));
    assert_eq!(effects(call), [("squares", Read)]);
    assert!(
      body
        .iter()
        .any(|n| n.kind == "Index" && effects(n) == [("squares", Write)])
    );
    assert!(
      body
        .iter()
        .any(|n| n.kind == "Axes" && effects(n) == [("out", Write)])
    );
    let copy = body
      .iter()
      .find(|n| effects(n) == [("x", Read), ("values", Write)]);
    assert_eq!(copy.is_some(), target == "b200");
    if target == "b200" {
      let op = imp["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["intrinsic"] == "tile::copy")
        .unwrap();
      assert_eq!(
        op["args"][0]["offsets"],
        json!([{"axis":"m", "index":"row", "step":1}, null])
      );
      assert_eq!(op["args"][1]["offsets"], json!([]));
    }
  }
}

#[test]
fn attention_predicates_indices_and_reductions_are_typed() {
  let (_, hir, _) = Package::single(FLASH).check_with_mir().unwrap();
  let forward = hir
    .functions
    .iter()
    .find(|f| f.name == "flash_fwd")
    .unwrap();
  let body = nodes(&forward.body);
  for (name, ty) in [
    ("keys", "i32"),
    ("qi", "i32"),
    ("keep", "bool"),
    ("next", "f32"),
  ] {
    let binding = body
      .iter()
      .find(|n| n.kind == "Let" && n.label.as_deref() == Some(name))
      .unwrap();
    assert_eq!(binding.ty.as_deref(), Some(ty), "{name}");
  }
  let reduce = body
    .iter()
    .find(|n| n.kind == "Call" && n.label.as_deref() == Some("tile::reduce_max"))
    .unwrap();
  assert_eq!(effects(reduce), [("scores", Read), ("current", Write)]);
  assert!(body.iter().any(|n| n.kind == "Call"
    && n.label.as_deref() == Some("tile::fill")
    && effects(n) == [("peak", Write)]));
}

#[test]
fn diagnostics_point_at_the_operands_and_the_failing_candidate() {
  for (src, operand, hint) in [
    (
      MATRIX.replace("tile::clear(acc);", ""),
      "acc",
      "tile::clear(acc)",
    ),
    (
      MATRIX.replace("alloc_shared([BK, BN])", "alloc_fragment([BK, BN])"),
      "rhs",
      "Buffer<dtype, [32, 64], Fragment>",
    ),
    (
      MATRIX.replace("([BM, BN])", "([BN, BN])"),
      "acc",
      "Expected accumulator shape [32, 64], found [64, 64]",
    ),
    (
      FLASH.replace(
        "tile::reduce_max(scores, current",
        "tile::reduce_max(scores, scores",
      ),
      "scores",
      "along dim 1 needs",
    ),
  ] {
    let err = Package::single(&src).check().unwrap_err();
    assert_eq!(&src[err.span.start..err.span.end], operand, "{err:?}");
    assert!(
      err.help.as_deref().is_some_and(|s| s.contains(hint)),
      "{err:?}"
    );
  }
  // BK and BM happen to agree for the default, but differ in the second tuple.
  let src = MATRIX.replace("([BM, BN])", "([BK, BN])");
  let err = Package::single(&src).check().unwrap_err();
  assert_eq!(&src[err.span.start..err.span.end], "(64, 64, 32)");
  assert!(
    err
      .help
      .unwrap()
      .contains("Expected accumulator shape [64, 64], found [32, 64]")
  );
  let cause = err.previous.unwrap();
  assert_eq!(&src[cause.start..cause.end], "acc");
}

#[test]
fn fixed_scratch_must_fit_even_when_each_extent_fits() {
  for (width, buffer) in [(32768, "y"), (65536, "x"), (i32::MAX, "x")] {
    let src = MATRIX.replace("let size = 32;", &format!("let size = {width};"));
    let err = Package::single(&src).check().unwrap_err();
    assert_eq!(
      err.message,
      format!("scratch size exceeds the 32-bit index range at `{buffer}`")
    );
    assert_eq!(
      &src[err.span.start..err.span.end],
      "tile::alloc_fragment::<f32>([size, size])"
    );
  }
  Package::single(MATRIX.replace("let size = 32;", "let size = 32767;"))
    .check()
    .unwrap();
}

#[test]
fn preview_checks_target_limits_for_default_and_automatic_launches() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = MATRIX
    .replace(", tune: [(64, 64, 32)]", "")
    .replace("const BM: i32 = 32", "const BM: i32 = 16");
  write(root, "ops.goo", &source);
  // The CPU fallback can use 16 rows. No explicit constant was supplied.
  fails(
    root,
    &[
      "tile", "ops.goo", "--kernel", "matmul", "--emit", "schedule",
    ],
    "row tiles divisible by 32",
  );
  preview(root, &["--kernel", "matmul", "--framework", "cpu"]);
  preview(root, &["--kernel", "matmul", "--const", "BM=32"]);
  let grid = ["--kernel", "add", "--dim", "m=2097121"];
  fails(
    root,
    &[&["tile", "ops.goo"][..], &grid].concat(),
    "65536 for `m`",
  );
  preview(root, &[&grid[..], &["--framework", "cpu"]].concat());
  preview(root, &["--kernel", "add", "--dim", "m=2097120"]);

  // Padded scratch exceeds the index range even though the tensor fits.
  write(
    root,
    "ops.goo",
    include_str!("../../examples/transformer_kernels/src/deepseek.goo"),
  );
  let sink = ["--kernel", "mhc_sinkhorn", "--dim", "n=32769"];
  fails(
    root,
    &[&["tile", "ops.goo"][..], &sink].concat(),
    "32-bit index range at `mix`",
  );
  preview(root, &[&sink[..], &["--framework", "cpu"]].concat());
  preview(root, &["--kernel", "mhc_sinkhorn", "--dim", "n=32768"]);

  // Only the second candidate exhausts the combined scratch limit.
  write(root, "ops.goo", FLASH);
  let dims = [
    "--kernel",
    "flash_fwd",
    "--dim",
    "dim=14000000",
    "--dim",
    "m=1",
    "--dim",
    "n=1",
  ];
  preview(root, &dims);
  fails(
    root,
    &[&["tile", "ops.goo"][..], &dims, &["--const", "BM=_"]].concat(),
    "candidate 2: scratch size",
  );
}

#[test]
fn a_second_output_store_reports_both_sites() {
  let store = "tile::copy(acc, out[by * BM, bx * BN]);";
  let src = MATRIX.replace(store, &format!("{store}\n    {store}"));
  let err = Package::single(&src).check().unwrap_err();
  assert!(err.message.contains("second write"), "{err:?}");
  let first = err.previous.unwrap();
  assert!(first.end < err.span.start);
  for span in [*first, err.span] {
    assert_eq!(&src[span.start..span.end], "out[by * BM, bx * BN]");
  }
}
