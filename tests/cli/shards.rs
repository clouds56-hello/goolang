use super::*;

const HOSTS: &[(&str, &str)] = &[
  ("wasm", "node"),
  ("wasm", "bun"),
  ("python", ""),
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  ("native", ""),
];

#[test]
fn ordered_shards_use_the_same_manifest_on_all_hosts() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let guide = include_str!("../../rfcs/0173-ordered-shards.md");
  let example = |fence: &str| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  let path = "workloads/byte_lm/train_shards.json";
  assert_eq!(
    fs::read_to_string(root.join(path)).unwrap(),
    example("```json\n")
  );
  for &(target, engine) in HOSTS {
    for (action, package) in [
      ("test", "packages/datasets"),
      ("run", "workloads/shard_plan"),
    ] {
      let mut cmd = Command::new(GOO);
      cmd.current_dir(root).args([
        action,
        package,
        "-t",
        target,
        "--python-version",
        support::python_version(),
      ]);
      if target == "wasm" {
        cmd.env("GOO_JS", engine);
      }
      if action == "run" {
        cmd.args(["--", path]);
      }
      let out = cmd.output().unwrap();
      assert!(
        out.status.success(),
        "{target} {engine}: {}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
      );
      if action == "run" {
        assert_eq!(String::from_utf8(out.stdout).unwrap(), example("```text\n"));
      }
    }
  }
}

#[test]
fn token_files_match_the_python_struct_guide_on_all_hosts() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let guide = include_str!("../../rfcs/0174-packed-token-ids.md");
  let producer = guide
    .split_once("```python\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let dir = tempdir().unwrap();
  let result = Command::new(goolang::python::interpreter())
    .current_dir(dir.path())
    .args(["-I", "-S", "-c", producer])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let expected = fs::read(dir.path().join("tokens.bin")).unwrap();
  assert_eq!(expected.len(), 128);
  for &(target, engine) in HOSTS {
    let file = dir.path().join(format!("tokens {target} {engine}.bin"));
    let mut cmd = Command::new(GOO);
    cmd
      .current_dir(root)
      .args([
        "run",
        "workloads/token_ids",
        "-t",
        target,
        "--python-version",
        support::python_version(),
        "--",
      ])
      .arg(&file);
    if target == "wasm" {
      cmd.env("GOO_JS", engine);
    }
    let out = cmd.output().unwrap();
    assert!(
      out.status.success(),
      "{target} {engine}: {}{}",
      String::from_utf8_lossy(&out.stderr),
      String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(fs::read(file).unwrap(), expected, "{target} {engine}");
  }
}
