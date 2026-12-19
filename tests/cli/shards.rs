use super::*;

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
  for (target, engine) in [
    ("wasm", "node"),
    ("wasm", "bun"),
    ("python", ""),
    #[cfg(all(target_os = "linux", target_endian = "little"))]
    ("native", ""),
  ] {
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
