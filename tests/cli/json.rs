use super::{files::file_hosts, *};

#[test]
fn json_matches_independent_python_documents_on_all_hosts() {
  let samples = Command::new(goolang::python::interpreter())
    .args([
      "-I",
      "-S",
      "-c",
      include_str!("../fixtures/json_samples.py"),
    ])
    .output()
    .unwrap();
  assert!(
    samples.status.success(),
    "{}",
    String::from_utf8_lossy(&samples.stderr)
  );
  let samples = String::from_utf8(samples.stdout).unwrap();
  file_hosts(
    r#"
    use std::fs::read_text;
    use std::json::{loads, dumps, JsonError};

    fn normalize(row: str) -> Result<str, JsonError> { dumps(loads(row)?) }

    fn main() {
      let rows = read_text("samples").unwrap_or("").split("\n");
      let mut checked = 0;
      for row in rows {
        if row == "" { continue; }
        let columns = row.split("\t");
        let got = normalize(columns[0]);
        if got != Result::Ok(columns[1]) {
          println(checked, row, got);
          assert(false);
        }
        checked += 1;
      }
      println(checked);
    }
    "#,
    &[],
    |root| write(root, "samples", &samples),
    &format!("{}\n", samples.lines().count()),
  );
}

#[test]
fn json_files_preserve_existing_output_on_encoding_error() {
  file_hosts(
    r#"
    use std::json::{load, dump, JsonError, Value};
    use std::fs::{read_text, IoError};
    fn main() {
      let doc = Value::Object({"name": Value::String("河"), "sizes": Value::Array([])});
      assert(dump(doc, "file.json").is_ok());
      assert(load("file.json") == Result::Ok(doc));
      assert(dump(Value::Float(float("inf")), "file.json") == Result::Err(JsonError::NonFinite));
      assert(read_text("file.json").unwrap_or("") == "{\"name\":\"河\",\"sizes\":[]}");
      assert(load("missing") == Result::Err(JsonError::Io(IoError::NotFound)));
      assert(load("invalid") == Result::Err(JsonError::Io(IoError::InvalidUtf8)));
      assert(dump(doc, "missing/new") == Result::Err(JsonError::Io(IoError::NotFound)));
    }
    "#,
    &[],
    |root| fs::write(root.join("invalid"), [0xff]).unwrap(),
    "",
  );
}

#[test]
fn training_budget_example_reads_json_settings() {
  file_hosts(
    include_str!("../../examples/training_plan.goo"),
    &["run.json"],
    |root| {
      write(
        root,
        "run.json",
        r#"{"steps": 1000000, "context": 2048, "batch_size": 64, "accumulate": 4, "replicas": 8}"#,
      )
    },
    "{\"steps\":1000000,\"tokens_per_step\":4194304,\"total_tokens\":4194304000000}\n",
  );
}

#[test]
fn json_rfc_guide() {
  let guide = include_str!("../../rfcs/0160-json.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  file_hosts(section("```rust\n"), &[], |_| {}, section("```text\n"));
}
