use super::*;

const GUIDE: &str = include_str!("../../rfcs/0188-byte-pair-encoding.md");
const STREAM: &str = include_str!("../../rfcs/0190-streaming-byte-pairs.md");

fn verify_module(target: &str, suffix: &str) {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let project = Path::new(env!("CARGO_MANIFEST_DIR"));
  let file = root.join(format!("goo_bpe.{suffix}"));
  success(
    project,
    &[
      "build",
      "packages/bpe",
      "-t",
      target,
      "-o",
      file.to_str().unwrap(),
    ],
  );
  let python = goolang::python::interpreter();
  let result = Command::new(&python)
    .current_dir(root)
    .args(["-I", "-S", "-X", "dev"])
    .arg(project.join("tests/bpe.py"))
    .arg(root)
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  for (doc, expected) in [
    (include_str!("../../README.md"), "[257, 256]\n"),
    (GUIDE, ""),
    (STREAM, ""),
  ] {
    let sample = rfc_sample(doc, "python");
    let script = format!("import sys\nsys.path.insert(0, '.')\n{sample}");
    let result = Command::new(&python)
      .current_dir(root)
      .args(["-I", "-S", "-c", &script])
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{sample}\n{}",
      String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
      String::from_utf8(result.stdout).unwrap(),
      expected,
      "{sample}"
    );
  }
}

#[test]
fn bytecode_matches_reference() {
  verify_module("python", "pyc");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension_matches_reference() {
  verify_module("extension", "so");
}

#[test]
fn portable_binary_data_and_failures() {
  let project = Path::new(env!("CARGO_MANIFEST_DIR"));
  let dir = tempdir().unwrap();
  let root = dir.path();
  let path = project.join("packages/bpe");
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname = 'sample'\n[dependencies]\nbpe = {{path = '{}'}}",
      path.display()
    ),
  );
  for sample in [GUIDE, STREAM] {
    write(root, "src/main.goo", rfc_sample(sample, "rust"));
    both(root, ".", "");
  }
  let source = project.join("workloads/prepare_tokens");
  fs::write(root.join("train"), b"ababab").unwrap();
  fs::write(root.join("empty"), []).unwrap();
  fs::write(root.join("content"), b"ababababa\xff\x00\xe6\xb5\xb7").unwrap();
  fs::write(root.join("held_out"), b"\xffaba\x00").unwrap();
  let mut targets = vec![("wasm", "node"), ("wasm", "bun"), ("python", "")];
  if cfg!(all(target_os = "linux", target_endian = "little")) {
    targets.push(("native", ""));
  }
  for (target, engine) in targets {
    let run = |arguments: &[&str], ok: bool, message: &str| {
      let out = Command::new(GOO)
        .current_dir(root)
        .env("GOO_JS", engine)
        .args([
          "run",
          "-t",
          target,
          "--python-version",
          support::python_version(),
        ])
        .arg(&source)
        .arg("--")
        .args(arguments)
        .output()
        .unwrap();
      let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
      );
      assert!(
        out.status.success() == ok && text.contains(message),
        "{target} {engine} {arguments:?} {text}"
      );
    };
    let model = format!("{target}{engine}.bpe");
    let ids = format!("{target}{engine}.bin");
    run(
      &["fit", "train", "258", &model],
      true,
      "vocabulary size 258",
    );
    assert_eq!(
      fs::read(root.join(&model)).unwrap(),
      b"GBPE\x01a\x00b\x00\x00\x01\x00\x01"
    );
    run(
      &["encode", &model, "held_out", &ids],
      true,
      "5 bytes, 4 tokens",
    );
    assert_eq!(
      fs::read(root.join(&ids)).unwrap(),
      [255, 0, 0, 1, 97, 0, 0, 0]
    );
    run(&["fit", "train", "256", &ids], false, "already exists");
    run(&["encode", "train", "held_out", "unused"], false, "GBPE");
    assert_eq!(
      fs::read(root.join(&ids)).unwrap(),
      [255, 0, 0, 1, 97, 0, 0, 0]
    );
    let tiny = format!("{ids}.tiny");
    run(
      &["encode", &model, "content", &tiny, "1"],
      true,
      "14 bytes, 8 tokens",
    );
    assert_eq!(
      fs::read(root.join(&tiny)).unwrap(),
      [1, 1, 1, 1, 97, 0, 255, 0, 0, 0, 0xe6, 0, 0xb5, 0, 0xb7, 0]
    );
    let empty = format!("{ids}.empty");
    run(
      &["encode", &model, "empty", &empty, "3"],
      true,
      "0 bytes, 0 tokens",
    );
    assert!(fs::read(root.join(empty)).unwrap().is_empty());
    for size in ["0", "262145", "-1", "4.0", ""] {
      run(
        &["encode", &model, "train", "unused", size],
        false,
        "read size",
      );
    }
    run(&["encode", &model, "missing", "unused"], false, "missing");
    run(
      &["encode", &model, "train", "train"],
      false,
      "already exists",
    );
    run(
      &["encode", &model, "train", &model],
      false,
      "already exists",
    );
    run(
      &["encode", &model, "train", "missing/file"],
      false,
      "missing/file",
    );
    assert_eq!(fs::read(root.join("train")).unwrap(), b"ababab");
    assert!(!root.join("unused").exists());
    success(project, &["test", "packages/bpe", "-t", target]);
  }
}

#[test]
#[cfg(all(target_os = "linux", target_endian = "little"))]
#[ignore = "requires PyTorch, Node, Clang and matching CPython headers"]
fn large_file_and_restart() {
  let result = Command::new(goolang::python::interpreter())
    .args(["-I", "-u", "tests/token_stream.py", GOO])
    .status()
    .unwrap();
  assert!(result.success());
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn learn_prompt_completions() {
  let project = Path::new(env!("CARGO_MANIFEST_DIR"));
  for target in ["python", "native"] {
    if target == "native" && std::env::var_os("GOO_TEST_NATIVE").is_none() {
      continue;
    }
    let output = success(project, &["run", "workloads/learn_records", "-t", target]);
    let (loss, samples) = output.trim().split_once('\n').unwrap();
    let (initial, last) = loss
      .strip_prefix("completion loss ")
      .unwrap()
      .split_once(" -> ")
      .unwrap();
    assert!(initial.parse::<f64>().unwrap() > 1.0, "{output}");
    assert!(last.parse::<f64>().unwrap() < 0.1, "{output}");
    assert_eq!(samples, "sky: blue\ngrass: green\nfire: red\nsnow: white");
  }
}
