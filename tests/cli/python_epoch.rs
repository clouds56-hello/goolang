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
  // Inspect the selected object before it enters the list. The iterable
  // check performed later would also accept an untyped append here.
  let optimizer = include_str!("../../workloads/causal_epoch/src/optimizer.goo");
  for (read, error) in [
    ("let _: int = p;", "expected int, found ModelParameter"),
    (
      "let _: Tensor = p.grad;",
      "expected torch.Tensor, found None | torch.Tensor",
    ),
  ] {
    write(
      root,
      "src/optimizer.goo",
      &optimizer.replace("params.append(p);", read),
    );
    let output = check_without_python(root);
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && message.contains(error),
      "{message}"
    );
  }
  write(root, "src/optimizer.goo", optimizer);
  let probe = r#"
use python::builtins as py;
use python::torch::Tensor;
use evaluation::OnBatch;
use metrics::EpochReport;
use optimizer::{ModelParameter, OnUpdate, Updates};
use parallel_plan::{Plan, Settings};
use scoring::OnScores;

fn setup(settings: Settings) -> Result<(Plan, Updates), str> { settings.prepare() }

fn inspect(plan: Plan, steps: Updates, data: EpochReport) {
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
      "expected EpochReport, found str",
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

const REPORT_GUIDE: &str = include_str!("../../rfcs/0282-causal-epoch-reports.md");
const REPORT_CLIENT: &str = include_str!("../fixtures/epoch_reports.goo");

fn report_project(root: &Path) {
  let workloads = Path::new(env!("CARGO_MANIFEST_DIR")).join("workloads");
  let manifest =
    rfc_sample(REPORT_GUIDE, "toml").replace("../workloads", &workloads.to_string_lossy());
  write(root, "Goo.toml", &manifest);
  write(root, "src/main.goo", rfc_sample(REPORT_GUIDE, "rust"));
}

#[test]
fn epoch_report_types_cross_a_package_boundary_without_python() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  report_project(root);
  write(root, "src/client.goo", REPORT_CLIENT);
  let output = check_without_python(root);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  fails(root, &["check", "-t", "wasm"], "Python import");
  for (expression, error) in [
    (r#"report["loss"]"#, "expected int, found float"),
    (r#"report["accuracy"]"#, "expected int, found float"),
    (r#"report["missing"]"#, "expected int, found PyObject"),
    (r#"report.get("tokens")"#, "expected int, found int | None"),
    ("report[key]", "expected int, found PyObject"),
  ] {
    write(
      root,
      "src/invalid.goo",
      &format!(
        "use causal_epoch::metrics::EpochReport;\nfn read(report: EpochReport, key: str) -> int {{ {expression} }}"
      ),
    );
    let output = check_without_python(root);
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && message.contains(error),
      "{message}"
    );
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_epoch_reports_keep_live_dictionaries_in_goo_clients() {
  for host in hosts() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    report_project(root);
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "."]),
      rfc_sample(REPORT_GUIDE, "text")
    );
    write(root, "src/main.goo", REPORT_CLIENT);
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/epoch_reports.py"),
    );
  }
}
