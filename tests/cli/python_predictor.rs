use super::*;

const GUIDE: &str = include_str!("../../rfcs/0267-byte-predictor-view.md");
const CLIENT: &str = r#"
use predictor::model::{BytePredictor, make_model};
use predictor::batches::collate;
use python::torch::Tensor;
use python::torch::nn::Module;
use python::PyObject;

multi fn typed(x: Tensor) -> bool { true }
multi fn typed(x: PyObject) -> bool { false }

pub fn create() -> BytePredictor { make_model() }

pub fn weight(model: BytePredictor) -> Tensor {
  let w = model.output.weight;
  assert(typed(w));
  w
}

pub fn run(model: BytePredictor, rows: [Tensor]) -> (Tensor, Tensor, Tensor) {
  let base: Module = model;
  assert(base is model);
  let batch = collate(rows);
  let w = model.embedding.weight;
  let invoked = model(**batch)["logits"];
  let direct = model.forward(input_ids: batch["input_ids"], attention_mask: batch["attention_mask"])["logits"];
  assert(typed(w) && typed(invoked) && typed(direct));
  (w, invoked, direct)
}
"#;

// Use the same relative dependency as the guide. Both packages can
// independently enable source discovery without editing the checkout.
fn project(root: &Path, paths: &[String]) -> PathBuf {
  let dependency = root.join("workloads/byte_predictor");
  let client = root.join("client");
  let search = format!("type_paths = {paths:?}\n");
  let manifest = include_str!("../../workloads/byte_predictor/Goo.toml");
  write(&dependency, "Goo.toml", &format!("{manifest}\n{search}"));
  write(
    &dependency,
    "src/model.goo",
    include_str!("../../workloads/byte_predictor/src/model.goo"),
  );
  write(
    &dependency,
    "src/batches.goo",
    include_str!("../../workloads/byte_predictor/src/batches.goo"),
  );
  let client_manifest = rfc_sample(GUIDE, "toml");
  write(
    &client,
    "Goo.toml",
    &format!("{client_manifest}\n[python]\n{search}"),
  );
  client
}

fn check_without_python(root: &Path) -> Output {
  Command::new(GOO)
    .current_dir(root)
    .env("GOO_PYTHON", root.join("unavailable"))
    .args(["check", "--python-version", "3.14"])
    .output()
    .unwrap()
}

#[test]
fn predictor_exports_checked_calls_to_a_goo_dependency() {
  let temp = tempdir().unwrap();
  let client = project(temp.path(), &[]);
  write(&client, "src/main.goo", rfc_sample(GUIDE, "rust"));
  write(&client, "src/client.goo", CLIENT);
  let checked = check_without_python(&client);
  assert!(
    checked.status.success(),
    "{}",
    String::from_utf8_lossy(&checked.stderr)
  );
  fails(&client, &["check", "-t", "wasm"], "Python import");
  for (expr, message) in [
    ("model(x)", "missing argument `attention_mask`"),
    ("model(x, false)", "expected torch.Tensor, found bool"),
    (
      "model.recurrent(false)",
      "expected torch.Tensor, found bool",
    ),
    ("model.embedding(x, x)", "too many positional arguments"),
    (
      "model.forward(x, false)",
      "expected torch.Tensor, found bool",
    ),
    (
      "let s: str = model.recurrent(x)",
      "expected str, found (torch.Tensor, torch.Tensor)",
    ),
    (
      "let s: str = model.embedding.weight",
      "expected str, found torch.Tensor",
    ),
    (
      "let s: str = model(x, x)[\"logits\"]",
      "expected str, found torch.Tensor",
    ),
  ] {
    write(
      &client,
      "src/bad.goo",
      &format!(
        "use predictor::model::make_model; use python::torch::Tensor; fn bad(x: Tensor) {{ let model = make_model(); {expr}; }}"
      ),
    );
    let output = check_without_python(&client);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && stderr.contains(message),
      "{expr}: {stderr}"
    );
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_predictor_package_keeps_registered_layers() {
  let temp = tempdir().unwrap();
  for paths in [vec![], vec![torch_type_path()]] {
    let client = project(temp.path(), &paths);
    for host in hosts() {
      write(&client, "src/main.goo", rfc_sample(GUIDE, "rust"));
      let target = if host == "extension" { "native" } else { host };
      assert_eq!(
        success(&client, &["run", "-t", target, "."]),
        rfc_sample(GUIDE, "text")
      );
      write(&client, "src/main.goo", CLIENT);
      run_python_client(
        &client,
        host,
        "client",
        ".",
        include_str!("../fixtures/predictor_client.py"),
      );
    }
  }
}
