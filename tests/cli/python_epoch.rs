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
use evaluation::OnBatch;
use optimizer::{ModelParameter, OnUpdate, Updates};
use parallel_plan::{Plan, Settings};
use scoring::OnScores;

fn setup(settings: Settings) -> Result<(Plan, Updates), str> { settings.prepare() }

fn inspect(plan: Plan, steps: Updates, data: py::dict) {
  for p in plan.weights { let trainable: bool = p.requires_grad; }
  for (index, p) in py::enumerate(plan.parameters, 4) {
    let slot: int = index;
    let param: ModelParameter = p;
    let grad: Tensor | None = p.grad;
    if grad is not None { let active: Tensor = grad; }
  }
  for p in steps.parameters { let grad: Tensor | None = p.grad; }
  let report: OnUpdate | None = steps.on_update;
  if report is not None { report(data); }
}

fn evaluate(batch: OnBatch, scores: Tensor, labels: Tensor) {
  batch(scores, labels);
}

fn complete(observer: OnScores, rows: py::list) {
  observer(rows);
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
    (
      "report(data)",
      r#"report("invalid")"#,
      "expected builtins.dict, found str",
    ),
    (
      "batch(scores, labels)",
      "batch(scores, None)",
      "expected torch.Tensor, found None",
    ),
    (
      "observer(rows)",
      "observer(1n)",
      "expected builtins.list, found int",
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
