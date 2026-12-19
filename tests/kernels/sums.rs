use super::*;

const SUM: &str = include_str!("../../rfcs/0147-kernel-sums.md");
const FIXTURE: &str = "tests/fixtures/sums.goo";

#[test]
fn sum_is_a_contextual_kernel_option() {
  scalar_guide(SUM);
  let src = section(SUM, "```rust\n");
  let marked = Package::single(src).check().unwrap();
  let ordinary = Package::single(src.replace("#[kernel(sum, grad)]", "#[kernel]"))
    .check()
    .unwrap();
  let options = marked.functions[0].kernel_options;
  assert!(options.sum && options.grad);
  assert!(!ordinary.functions[0].kernel_options.sum);
  assert_eq!(
    goolang::wasm::emit(&marked).unwrap(),
    goolang::wasm::emit(&ordinary).unwrap()
  );
  assert_eq!(
    goolang::python::emit(&marked).unwrap(),
    goolang::python::emit(&ordinary).unwrap()
  );
  let repeated = Package::single(src.replace("(sum, grad)", "(sum, grad, sum)"));
  let err = repeated.test_suite("unselected").err().unwrap();
  assert!(
    repeated
      .render(&err)
      .contains("duplicate kernel option `sum`")
  );
  let names = Package::single("#[kernel(grad, sum,)] pub fn sum(sum: float) -> float { sum }");
  assert!(names.check().is_ok());
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
fn host_sums_widen_results_and_seeds_and_skip_empty_inputs() {
  c_host(
    &Package::load(FIXTURE).unwrap(),
    "tests/fixtures/sum_host.c",
  );
}

#[test]
#[ignore = "requires Clang with LLVM NVPTX support"]
fn ptx_sums_have_distinct_entry_points() {
  let program = Package::load(FIXTURE).unwrap().check().unwrap();
  let binary = native::emit_ptx(&program).unwrap();
  let text = std::str::from_utf8(&binary).unwrap();
  assert_eq!(text.matches(".visible .entry").count(), 28);
  for format in ["f16", "bf16", "f32", "f64"] {
    for name in ["dot", "sum_squares", "squared_distance"] {
      assert!(text.contains(&format!(".entry goo_sum_{name}_{format}(")));
      assert!(!text.contains(&format!(".entry goo_kernel_{name}_{format}(")));
    }
    assert!(text.contains(&format!(".entry goo_kernel_square_{format}(")));
    for name in ["square", "sum_squares", "squared_distance"] {
      assert!(text.contains(&format!(".entry goo_vjp_{name}_{format}(")));
    }
  }
}

#[test]
#[ignore = "requires PyTorch and CPython development files, optionally CUDA"]
fn compare_rows_and_gradients_with_pytorch() {
  let temp = tempdir().unwrap();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  extension_guide(temp.path(), SUM, "norms");
  let ops = extension(temp.path(), FIXTURE, "sums", device == "cuda");
  pytorch("tests/sums.py", &[ops], &device);
}
