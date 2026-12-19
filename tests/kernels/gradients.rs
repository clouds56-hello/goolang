use super::*;

const GRAD: &str = include_str!("../../rfcs/0146-kernel-gradients.md");
const FIXTURE: &str = "tests/fixtures/gradients.goo";

#[test]
fn gradients_are_opt_in_and_preserve_the_scalar_program() {
  scalar_guide(GRAD);
  let src = section(GRAD, "```rust\n");
  let marked = Package::single(src).check().unwrap();
  let ordinary = Package::single(src.replace("#[kernel(grad)]", "#[kernel]"))
    .check()
    .unwrap();
  assert!(marked.functions[0].kernel_options.grad);
  assert!(!ordinary.functions[0].kernel_options.grad);
  assert_eq!(
    goolang::wasm::emit(&marked).unwrap(),
    goolang::wasm::emit(&ordinary).unwrap()
  );
  assert_eq!(
    goolang::python::emit(&marked).unwrap(),
    goolang::python::emit(&ordinary).unwrap()
  );

  for (option, problem) in [
    ("", "expected a kernel option"),
    ("grad, grad", "duplicate kernel option"),
    ("unknown", "unknown kernel option"),
  ] {
    let pkg = Package::single(src.replace("(grad)", &format!("({option})")));
    let err = pkg.test_suite("unmatched").err().unwrap();
    assert!(pkg.render(&err).contains(problem), "{}", pkg.render(&err));
  }
  let invalid = Package::single("#[kernel(grad)] pub fn ratio(x: float) -> float { 1.0 / x }");
  assert!(invalid.test_suite("unselected").is_err());
  let names = Package::single("#[kernel(grad,)] pub fn grad(grad: float) -> float { grad * grad }");
  assert!(names.check().is_ok());
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
fn backward_buffers_grouping_and_selective_outputs() {
  let pkg = Package::single(section(GRAD, "```rust\n"));
  c_host(&pkg, "tests/fixtures/grad_host.c");
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
fn scalar_extension_does_not_import_torch() {
  let temp = tempdir().unwrap();
  extension(temp.path(), FIXTURE, "gradients", false);
  let script = r#"
import sys
sys.path.insert(0, ".")
import gradients
assert gradients.nested(2.0, 0.0) == 2.0
assert gradients.gated_square(2.0, 0.5) == 2.0
assert "torch" not in sys.modules
"#;
  assert!(
    Command::new(goolang::python::interpreter())
      .current_dir(temp.path())
      .args(["-I", "-S", "-c", script])
      .status()
      .unwrap()
      .success()
  );
}

#[test]
#[ignore = "requires Clang with LLVM NVPTX support"]
fn ptx_gradient_exports_and_forward_calls_are_stable() {
  let src = section(GRAD, "```rust\n");
  let helper = "#[kernel] pub fn simple(x: float) -> float { x * x }";
  let example = src.replace("x * x * gain", "simple(x) * gain");
  let ptx = |src| native::emit_ptx(&Package::single(src).check().unwrap()).unwrap();
  let binary = ptx(format!("{helper}\n{example}"));
  assert_eq!(binary, ptx(format!("{example}\n{helper}")));
  let text = std::str::from_utf8(&binary).unwrap();
  assert_eq!(text.matches(".visible .entry").count(), 12);
  for format in ["f16", "bf16", "f32", "f64"] {
    assert!(text.contains(&format!(".entry goo_vjp_gated_square_{format}(")));
  }
  assert!(!text.contains("goo_vjp_simple"));
}

#[test]
#[ignore = "requires PyTorch and CPython development files, optionally CUDA"]
fn gradients_match_pytorch() {
  let temp = tempdir().unwrap();
  let device = std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into());
  extension_guide(temp.path(), GRAD, "gates");
  let ops = extension(temp.path(), FIXTURE, "gradients", device == "cuda");
  pytorch("tests/gradients.py", &[ops], &device);
}
