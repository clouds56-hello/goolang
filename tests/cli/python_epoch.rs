use super::*;

#[test]
fn check_epoch_parameter_types_without_python() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
  let tensors = repo.join("packages/tensors");
  let package = repo.join("workloads/causal_epoch");
  let manifest = include_str!("../../workloads/causal_epoch/Goo.toml");
  write(
    root,
    "Goo.toml",
    &manifest.replace("\"../../packages/tensors\"", &format!("{tensors:?}")),
  );
  fs::create_dir(root.join("src")).unwrap();
  for file in fs::read_dir(package.join("src")).unwrap() {
    let file = file.unwrap();
    if file.path().extension().is_some_and(|ext| ext == "goo") {
      fs::copy(file.path(), root.join("src").join(file.file_name())).unwrap();
    }
  }
  let probe = r#"
use python::builtins as py;
use python::torch::Tensor;
use optimizer::{ModelParameter, Updates};
use parallel_plan::Plan;

fn inspect(plan: Plan, steps: Updates) {
  for p in plan.weights { let trainable: bool = p.requires_grad; }
  for (index, p) in py::enumerate(plan.parameters, 4) {
    let slot: int = index;
    let param: ModelParameter = p;
    let grad: Tensor | None = p.grad;
    if grad is not None { let active: Tensor = grad; }
  }
  for p in steps.parameters { let grad: Tensor | None = p.grad; }
}
"#;
  write(root, "src/inspect.goo", probe);
  let output = check_without_python(root);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  for (before, after, message) in [
    (
      "let grad: Tensor | None",
      "let grad: Tensor",
      "expected torch.Tensor, found None | torch.Tensor",
    ),
    ("let slot: int", "let slot: str", "expected str, found int"),
    (
      "let param: ModelParameter",
      "let param: str",
      "expected str, found ModelParameter",
    ),
    (
      "let trainable: bool",
      "let trainable: int",
      "expected int, found bool",
    ),
  ] {
    write(root, "src/inspect.goo", &probe.replacen(before, after, 1));
    let output = check_without_python(root);
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && diagnostic.contains(message),
      "{diagnostic}"
    );
  }
}
