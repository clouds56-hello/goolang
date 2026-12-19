use super::*;
use std::io::{Seek, SeekFrom, Write};

pub(super) fn file_hosts(source: &str, args: &[&str], setup: impl Fn(&Path), expected: &str) {
  for (target, engine) in [
    ("wasm", "node"),
    ("wasm", "bun"),
    ("python", ""),
    #[cfg(all(target_os = "linux", target_endian = "little"))]
    ("native", ""),
  ] {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "app.goo", source);
    setup(root);
    let mut run = match target {
      "python" => {
        success(root, &["build", "-t", "python", "app.goo"]);
        let mut cmd = Command::new(goolang::python::interpreter());
        cmd.args(["-I", "-S", "build/app.pyc"]);
        cmd
      }
      "native" => {
        success(root, &["build", "-t", "native", "app.goo"]);
        let binary = root.join("build/app");
        assert!(
          !fs::read(&binary)
            .unwrap()
            .windows(9)
            .any(|s| s == b"libpython")
        );
        let mut cmd = Command::new(binary);
        cmd.env_clear();
        cmd
      }
      _ => {
        let mut cmd = Command::new(GOO);
        cmd
          .args(["run", "app.goo", "-t", "wasm", "--"])
          .env("GOO_JS", engine);
        cmd
      }
    };
    let out = run.args(args).current_dir(root).output().unwrap();
    assert!(
      out.status.success(),
      "{target} {engine} {} {}",
      String::from_utf8_lossy(&out.stderr),
      String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(
      String::from_utf8(out.stdout).unwrap(),
      expected,
      "{target} {engine}"
    );
  }
}

#[test]
fn bounded_files_are_binary_safe_and_seek_past_four_gibibytes() {
  file_hosts(
    include_str!("../fixtures/files.goo"),
    &[],
    |root| {
      let mut sparse = fs::File::create(root.join("sparse")).unwrap();
      sparse.seek(SeekFrom::Start((1 << 32) + 15)).unwrap();
      sparse.write_all(b"tail").unwrap();
      fs::File::create(root.join("exact"))
        .unwrap()
        .set_len(goo_runtime::MAX_SCALAR_BYTES as u64)
        .unwrap();
    },
    "passed\n",
  );
}

#[test]
fn file_guide_and_corpus_stats_cross_chunk_boundaries() {
  let guide = include_str!("../../rfcs/0159-file-io.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  file_hosts(
    section("```rust\n"),
    &["sample.txt"],
    |root| write(root, "sample.txt", "abcde"),
    section("```text\n"),
  );
  file_hosts(
    include_str!("../../examples/corpus_stats.goo"),
    &["shard 一.txt", "empty", "missing", "train.txt"],
    |root| {
      write(root, "shard 一.txt", &("a".repeat(65535) + "中\n\nx"));
      write(root, "empty", "");
      write(root, "train.txt", &("x".repeat(65535) + "\r\n\r"));
    },
    concat!(
      "shard 一.txt bytes=65541 lines=3 windows=65525\n",
      "empty bytes=0 lines=0 windows=0\n",
      "missing IoError::NotFound\n",
      "train.txt bytes=65537 lines=2 windows=65521\n",
    ),
  );
}

#[test]
fn file_bindings_require_the_exact_signature() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for (src, error) in [
    (
      "fn a(p: str, n: i32, len: i32) -> Result<bytes, i32> = host::read_file;",
      "fn(str, int, i32) -> Result<bytes, i32>",
    ),
    (
      "fn a(p: str, d: str, a: bool) -> i32 = host::write_file;",
      "fn(str, bytes, bool) -> i32",
    ),
    (
      "fn a(p: str, d: bytes, a: bool) -> bool = host::write_file;",
      "fn(str, bytes, bool) -> i32",
    ),
    (
      "fn a(p: str, n: int, len: i32) -> Option<bytes> = host::read_file;",
      "fn(str, int, i32) -> Result<bytes, i32>",
    ),
  ] {
    write(root, "bad.goo", src);
    fails(root, &["check", "bad.goo"], error);
  }
}
