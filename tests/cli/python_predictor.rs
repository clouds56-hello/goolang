use super::*;

const GUIDE: &str = include_str!("../../rfcs/0267-byte-predictor-view.md");
const CLIENT: &str = r#"
use predictor::model::{BytePredictor, make_model};
use predictor::batches::collate;
use python::torch::Tensor;
use python::torch::nn::Module;
use python::PyObject;

multi fn inferred(_: [Tensor]) -> bool { true }
multi fn inferred(_: [PyObject]) -> bool { false }

pub fn create() -> BytePredictor { make_model() }

pub fn weight(model: BytePredictor) -> Tensor {
  let w = model.output.weight;
  assert(inferred([w]));
  w
}

pub fn run(model: BytePredictor, rows: [Tensor]) -> (Tensor, Tensor, Tensor) {
  let base: Module = model;
  assert(base is model);
  let batch = collate(rows);
  let w = model.embedding.weight;
  let invoked = model(**batch)["logits"];
  let direct = model.forward(input_ids: batch["input_ids"], attention_mask: batch["attention_mask"])["logits"];
  assert(inferred([w]) && inferred([invoked]) && inferred([direct]));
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

fn loader_example(language: &str) -> &'static str {
  let (_, section) = include_str!("../../workloads/byte_predictor/README.md")
    .split_once("## Consume a PyTorch DataLoader")
    .unwrap();
  rfc_sample(section, language)
}

#[test]
fn loader_checks_tensor_keys_and_inferred_results_without_python() {
  let temp = tempdir().unwrap();
  let client = project(temp.path(), &[]);
  let source = loader_example("rust");
  write(&client, "src/main.goo", source);
  let output = check_without_python(&client);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  fails(&client, &["check", "-t", "wasm"], "Python import");
  for (from, to, message) in [
    (
      "batch[\"input_ids\"]",
      "batch[false]",
      "expected str, found bool",
    ),
    (
      "let mask =",
      "let mask: str =",
      "expected str, found torch.Tensor",
    ),
    (
      "let logits =",
      "let logits: str =",
      "expected str, found torch.Tensor",
    ),
  ] {
    write(&client, "src/main.goo", &source.replace(from, to));
    let output = check_without_python(&client);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && error.contains(message),
      "{error}"
    );
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_loader_keeps_live_batches_and_tensor_gradients() {
  let source = loader_example("rust");
  let example = loader_example("python");
  let probe = r#"
use python::PyObject;

multi fn inferred(_: [Tensor]) -> int { 1n }
multi fn inferred(_: [Batch]) -> int { 2n }
multi fn inferred(_: [PyObject]) -> int { 3n }

pub fn first(loader: Batches) -> Batch | None {
  for batch in loader {
    assert(inferred([batch]) == 2n);
    assert(inferred([batch["input_ids"]]) == 1n);
    return batch;
  }
  None
}
"#;
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{example}\n{}",
    include_str!("../fixtures/predictor_batches.py")
  );
  for paths in [vec![], vec![torch_type_path()]] {
    let temp = tempdir().unwrap();
    let client = project(temp.path(), &paths);
    write(&client, "src/main.goo", &format!("{source}{probe}"));
    for host in hosts() {
      let result = run_python_client(&client, host, "client", ".", &script);
      assert_eq!(result.stdout, loader_example("text").as_bytes());
    }
  }
}

#[test]
#[ignore = "requires CPU PyTorch and local sockets for sharing tensors between two spawned workers"]
fn torch_loader_workers_can_import_the_compiled_collator() {
  let temp = tempdir().unwrap();
  let client = project(temp.path(), &[]);
  write(&client, "src/main.goo", loader_example("rust"));
  for host in hosts() {
    run_python_client(
      &client,
      host,
      "client",
      ".",
      include_str!("../fixtures/predictor_workers.py"),
    );
  }
}

fn mixed_example(language: &str) -> &'static str {
  let (_, example) = include_str!("../../workloads/byte_predictor/README.md")
    .split_once("## Read mixed batches with TypedDict")
    .unwrap();
  // The first Python snippet is the project's type declaration.
  if language == "script" {
    let (_, script) = example.split_once("```rust\n").unwrap();
    rfc_sample(script, "python")
  } else {
    rfc_sample(example, language)
  }
}

fn mixed_project(root: &Path, installed: Option<String>) -> PathBuf {
  let mut paths = vec![".".to_owned()];
  paths.extend(installed);
  let client = project(root, &paths);
  if paths.len() == 1 {
    // A local stub is enough to prove that torch.Tensor names a class.
    write(&client, "torch.pyi", "class Tensor: ...");
  }
  write(&client, "batches.py", mixed_example("python"));
  write(&client, "src/main.goo", loader_example("rust"));
  write(&client, "src/mixed.goo", mixed_example("rust"));
  client
}

#[test]
fn mixed_loader_infers_each_field_before_running_python() {
  let temp = tempdir().unwrap();
  let client = mixed_project(temp.path(), None);
  let source = mixed_example("rust");
  let output = check_without_python(&client);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  fails(&client, &["check", "-t", "wasm"], "Python import");
  for (from, to, message) in [
    (
      "report(source, labels, logits)",
      "report(labels, source, logits)",
      "expected str, found torch.Tensor | None",
    ),
    (
      "let source =",
      "let source: int =",
      "expected int, found str",
    ),
    (
      "let labels: Tensor | None",
      "let labels: str | None",
      "found torch.Tensor",
    ),
    (
      r#"batch["input_ids"]"#,
      r#"batch["source"]"#,
      "expected torch.Tensor, found str",
    ),
    (
      r#"batch["attention_mask"]"#,
      r#"batch["source"]"#,
      "expected torch.Tensor, found str",
    ),
  ] {
    write(&client, "src/mixed.goo", &source.replace(from, to));
    fails(&client, &["check"], message);
  }
}

#[test]
#[ignore = "requires installed PyTorch"]
fn torch_mixed_loader_keeps_labels_and_autograd() {
  let probe = r#"
use python::PyObject;
use python::builtins as py;
use python::collections::abc::Iterator;

multi fn inferred(_: [Tensor]) -> bool { true }
multi fn inferred(_: [MixedBatch]) -> bool { true }
multi fn inferred(_: [PyObject]) -> bool { false }

pub fn labels(batch: MixedBatch) -> Tensor | None { batch.get("labels") }

pub fn first_mixed(
  loader: Iterable<MixedBatch>, key: str
) -> (MixedBatch, PyObject, Iterator<MixedBatch>) | None {
  let cursor = py::iter(loader);
  let batch = py::next(cursor, None);
  if batch is None { return None; }
  assert(inferred([batch]));
  assert(inferred([batch["input_ids"]]) && inferred([batch["attention_mask"]]));
  if "labels" in batch { assert(inferred([batch["labels"]])); }
  let value = batch[key];
  assert(!inferred([value]));
  (batch, value, cursor)
}
"#;
  let source = format!("{}{probe}", mixed_example("rust"));
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}\n{}",
    mixed_example("script"),
    include_str!("../fixtures/predictor_mixed.py")
  );
  for installed in [None, Some(torch_type_path())] {
    let temp = tempdir().unwrap();
    let client = mixed_project(temp.path(), installed);
    write(&client, "src/mixed.goo", &source);
    for host in hosts() {
      let result = run_python_client(&client, host, "client", ".", &script);
      assert_eq!(result.stdout, mixed_example("text").as_bytes());
    }
  }
}
