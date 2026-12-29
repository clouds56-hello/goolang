use std::{
  fs,
  path::{Path, PathBuf},
  process::{Command, Output},
};
use tempfile::tempdir;
#[path = "cli/ascription.rs"]
mod ascription;
#[path = "cli/bpe.rs"]
mod bpe;
#[path = "cli/contexts.rs"]
mod contexts;
#[path = "cli/dependencies.rs"]
mod dependencies;
#[path = "cli/exceptions.rs"]
mod exceptions;
#[path = "cli/files.rs"]
mod files;
#[path = "cli/function_targets.rs"]
mod function_targets;
#[path = "cli/hir.rs"]
mod hir;
#[path = "cli/interfaces.rs"]
mod interfaces;
#[path = "cli/json.rs"]
mod json;
#[path = "support/layout.rs"]
mod layout;
#[path = "cli/lines.rs"]
mod lines;
#[path = "cli/macros.rs"]
mod macros;
#[path = "cli/mir.rs"]
mod mir;
#[path = "cli/modules.rs"]
mod modules;
#[cfg(bundled_native_runtime)]
#[path = "cli/native_bindings.rs"]
mod native_bindings;
#[path = "cli/numpy_polars.rs"]
mod numpy_polars;
#[path = "cli/process.rs"]
mod process;
#[path = "cli/protocols.rs"]
mod protocols;
#[path = "cli/public_overloads.rs"]
mod public_overloads;
#[path = "cli/pyi.rs"]
mod pyi;
#[path = "cli/python_callable.rs"]
mod python_callable;
#[path = "cli/python_classes.rs"]
mod python_classes;
#[path = "cli/python_comparisons.rs"]
mod python_comparisons;
#[path = "cli/python_defaults.rs"]
mod python_defaults;
#[path = "cli/python_expansion.rs"]
mod python_expansion;
#[path = "cli/python_iteration.rs"]
mod python_iteration;
#[path = "cli/python_keyword_callbacks.rs"]
mod python_keyword_callbacks;
#[path = "cli/python_keywords.rs"]
mod python_keywords;
#[path = "cli/python_membership.rs"]
mod python_membership;
#[path = "cli/python_methods.rs"]
mod python_methods;
#[path = "cli/python_multi.rs"]
mod python_multi;
#[path = "cli/python_operators.rs"]
mod python_operators;
#[path = "cli/python_raises.rs"]
mod python_raises;
#[path = "cli/python_sequences.rs"]
mod python_sequences;
#[path = "cli/python_slices.rs"]
mod python_slices;
#[path = "cli/python_stubs.rs"]
mod python_stubs;
#[path = "cli/python_subclasses.rs"]
mod python_subclasses;
#[path = "cli/python_temporaries.rs"]
mod python_temporaries;
#[path = "cli/python_types.rs"]
mod python_types;
#[path = "cli/python_unpack.rs"]
mod python_unpack;
#[path = "cli/python_writes.rs"]
mod python_writes;
#[path = "cli/random.rs"]
mod random;
#[path = "cli/shards.rs"]
mod shards;
#[cfg(bundled_native_runtime)]
#[path = "cli/standalone.rs"]
mod standalone;
mod support;
#[path = "cli/tensors.rs"]
mod tensors;
#[path = "cli/tilelang.rs"]
mod tilelang;
#[path = "cli/wasm_distribution.rs"]
mod wasm_distribution;
#[path = "cli/wheels.rs"]
mod wheels;

const GOO: &str = env!("CARGO_BIN_EXE_goo");

fn write(root: &Path, file: &str, source: &str) {
  let path = root.join(file);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, source).unwrap();
}

fn command(dir: &Path, args: &[&str]) -> Output {
  Command::new(GOO)
    .args(["--python-version", support::python_version()])
    .current_dir(dir)
    .args(args)
    .output()
    .unwrap()
}

fn success(dir: &Path, args: &[&str]) -> String {
  let output = command(dir, args);
  assert!(
    output.status.success(),
    "{args:?}: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).unwrap()
}

fn fails(dir: &Path, args: &[&str], needle: &str) {
  let output = command(dir, args);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    !output.status.success() && stderr.contains(needle),
    "{args:?}: {stderr}"
  );
}

fn python_client(target: &str, module: &str, source: &str, script: &str) {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let file = format!("{module}.goo");
  write(root, &file, source);
  run_python_client(root, target, module, &file, script);
}

fn run_python_client(root: &Path, target: &str, module: &str, input: &str, script: &str) -> Output {
  let suffix = if target == "python" { "pyc" } else { "so" };
  let output = format!("{module}.{suffix}");
  success(root, &["build", input, "-t", target, "-o", &output]);
  let checked = format!(
    r#"{script}
import pathlib
import sys
loaded = pathlib.Path(sys.modules[{module:?}].__file__)
assert loaded.samefile({output:?}), loaded
"#
  );
  let result = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args(["-I", "-X", "dev", "-c", &checked])
    .output()
    .unwrap();
  // Some tests reuse a project with different type paths. An older
  // extension would win over the next build of the bytecode module.
  fs::remove_file(root.join(output)).unwrap();
  assert!(
    result.status.success(),
    "{}\n{}",
    String::from_utf8_lossy(&result.stdout),
    String::from_utf8_lossy(&result.stderr)
  );
  result
}

fn rfc_sample<'a>(rfc: &'a str, language: &str) -> &'a str {
  rfc
    .split_once(&format!("```{language}\n"))
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0
}

fn both(dir: &Path, input: &str, expected: &str) {
  for target in ["python", "wasm"] {
    assert_eq!(
      success(dir, &["run", "-t", target, input]),
      expected,
      "{target} {input}"
    );
  }
}

#[test]
fn example_comparison_reports_different_artifacts_tests_and_missing_inputs() {
  let dir = tempdir().unwrap();
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reproduce.ts");
  let result = Command::new("bun")
    .arg(script)
    .arg(GOO)
    .arg(goolang::python::interpreter())
    .arg(dir.path())
    .env("TMPDIR", dir.path())
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}{}",
    String::from_utf8_lossy(&result.stdout),
    String::from_utf8_lossy(&result.stderr),
  );
}

#[test]
fn create_check_build_run_and_inspect() {
  let temp = tempdir().unwrap();
  let dir = temp.path();
  success(dir, &["new", "app"]);
  fails(dir, &["new", "app"], "cannot create");
  let app = dir.join("app");
  success(&app, &["check"]);
  success(&app, &["check", "-t", "both"]);
  let ir: serde_json::Value = serde_json::from_str(&success(&app, &["ir"])).unwrap();
  assert_eq!(ir["functions"][0]["name"], "main");
  both(&app, "src/main.goo", "Hello, Goolang!\n");
  assert!(!app.join("build").exists());
  success(&app, &["build"]);
  let bytecode = fs::read(app.join("build/app.pyc")).unwrap();
  assert!(!app.join("build/app.wasm").exists());
  success(&app, &["build", "-o", "custom.pyc"]);
  assert_eq!(fs::read(app.join("custom.pyc")).unwrap(), bytecode);
  success(&app, &["build", "-t", "both", "--out-dir", "alternate dir"]);
  for file in ["app.wasm", "app.pyc"] {
    assert!(app.join("alternate dir").join(file).is_file());
  }
  assert_eq!(
    fs::read(app.join("alternate dir/app.pyc")).unwrap(),
    bytecode
  );
  success(&app, &["build", "-t", "wasm", "-o", "custom.wasm"]);
  assert!(app.join("custom.wasm").is_file());
  fails(&app, &["build", "-t", "both", "-o", "bad"], "use -o");
  fails(
    &app,
    &["build", "-t", "python", "-o", "src/main.goo"],
    "refusing",
  );
  success(dir, &["new", "library", "--lib"]);
  success(dir, &["build", "library/Goo.toml"]);
  fails(dir, &["run", "library"], "no main");
  fails(dir, &["check", "missing.goo"], "missing.goo");
}

#[test]
fn bundled_programs() {
  let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
  both(&root, "hello.goo", "Hello, Goolang!\n");
  both(
    &root,
    "canteen",
    "Lunch 12\nWith a voucher 9\nWith tea 15\nPickup 12 Delivered 14\n",
  );
  both(
    &root,
    "judges.goo",
    "Mei 25/30\nAli 27/30\nLou check marks\n",
  );
  both(
    &root,
    "kiosk.goo",
    "EAST COUNTER\n- 07 TEA -> + 07 TEA\n- 08 SOUP\n",
  );
  both(
    &root,
    "line_map",
    "R2  Quay → Museum → Hill\nHill → Museum → Quay\nR·2\nR2|open|East\n",
  );
  both(
    &root,
    "packing",
    "Lamp  480 g\nCable  35 g\nPacked  575 g\n",
  );
  both(
    &root,
    "subnet",
    "192.0.2.0/24\n192.0.2.1 3221225985\n192.0.2.42 3221226026\n192.0.2.254 3221226238\n",
  );
  both(
    &root,
    "graymap.goo",
    "P5\n6 2\n255\n00 33 66 99 cc ff\nff cc 99 66 33 00\n",
  );
  both(&root, "labels.goo", "Zuerich/Cafe\nHauptstrasse/Tor-West\n");
  both(
    &root,
    "stops.goo",
    "Market  08:05, 08:15\nMuseum  08:10\nHill  no service\n",
  );
  both(
    &root,
    "revisions.goo",
    "tea and toast, please.\ntea, please.\n茶, please.\n",
  );
  both(
    &root,
    "varints.goo",
    concat!(
      "                     0  00\n",
      "                   127  7f\n",
      "                   128  80 01\n",
      "                   300  ac 02\n",
      "1180591620717411303424  80 80 80 80 80 80 80 80 80 80 01\n",
    ),
  );
  both(
    &root,
    "field_log.goo",
    r#"0001 "Caf\xe9"
0002 "\u6771\u4eac"
0003 "Moon \U0001f319"
0004 "First line\nSecond line"
"#,
  );
  both(
    &root,
    "repair.goo",
    r#"original[first..=last]=[99, 98, 97]
[4, 5, 0, 0, 0, 6]
[4, 5, 99]
"#,
  );
  both(
    &root,
    "serials.goo",
    "Missing device 002B\nMissing device FF01\n",
  );
  both(
    &root,
    "transcript.goo",
    "Words per line 2, 1, 3\n6 words, longest line 3\n",
  );
  both(
    &root,
    "turnstile.goo",
    r#"stop=Quay aboard=00 entering=8 leaving=0 aboard + entering - leaving=08
stop=Hill aboard=08 entering=5 leaving=2 aboard + entering - leaving=11
stop=Park aboard=11 entering=0 leaving=11 aboard + entering - leaving=00
"#,
  );
  both(
    &root,
    "temperatures.goo",
    "-5.0 °C, 0.0 °C, 20.0 °C\n23.0 °F, 32.0 °F, 68.0 °F\n268.15 K, 273.15 K, 293.15 K\n",
  );
  both(
    &root,
    "tally.goo",
    concat!(
      "Mina       1\n",
      "Jose       0\n",
      "Li         3\n",
      "Ari        2  write-in\n",
      "Zoe        1  write-in\n",
    ),
  );
  both(
    &root,
    "phasors.goo",
    concat!(
      "Signals               Sum  Amplitude\n",
      "single        +3.00+4.00j      5.000\n",
      "in phase      +6.00+8.00j     10.000\n",
      "opposed       +0.00+0.00j      0.000\n",
      "residual      +0.12+0.00j      0.125\n",
    ),
  );
  both(
    &root,
    "batches.goo",
    concat!(
      "Pass rate against a 95% target\n",
      "Batch        Total    Rate    Delta\n",
      "Willow       1,000   97.1%   +2.10 pp\n",
      "Oak        100,000   95.0%   +0.00 pp\n",
      "Cedar            8   87.5%   -7.50 pp\n",
      "Maple            0    no samples\n",
    ),
  );
  both(
    &root,
    "dump.goo",
    concat!(
      "0000  47 4f 4f 00 74 65 73 74  |GOO.test|\n",
      "0008  0a 62 79 74 65 73 3a 7f  |.bytes:.|\n",
      "0010  fe ff                    |..|\n",
    ),
  );
  both(
    &root,
    "grades.goo",
    concat!(
      "Paper 1  B\nPaper 2  absent\nPaper 3  F\nPaper 4  A\n",
      "Paper 5  invalid\nPaper 6  C\nRecorded scores [83, 57, 100, 79]\n",
    ),
  );
  both(
    &root,
    "headers.goo",
    "{\"city\": 1, \"平均\": 2, \"wind_speed\": 4, \"_id\": 7}\n",
  );
  both(
    &root,
    "headings.goo",
    "2 Straße\n3 Post Code\n4 Δείγμα\n1 ID\n",
  );
  both(&root, "closures.goo", "42\nsun s\n星 星\n");
  both(&root, "parity/src/math", "true\n");
  both(
    &root,
    "festival",
    concat!(
      "Time   River          Garden\n",
      "18:00  Paper Kites    Early Bloom\n",
      "19:00  Fireflies      Break\n",
      "20:00  Night Ferry    Silver Moss\n",
    ),
  );
  both(
    &root,
    "panel",
    "Rae  raw 42  judged 25\n岚  raw 43  judged 26\n",
  );
  both(
    &root,
    "columns.goo",
    "A (1) STRASSE\nZ (26) 東京\nAA (27) ΚΌΣΜΟΣ\n",
  );
  both(
    &root,
    "laps.goo",
    concat!(
      "Lina 1:00 (-0.38 s from target)\nNoah 1:02 (2.5 s from target)\n",
      "Mei 1:04 (3.5 s from target)\n",
    ),
  );
  both(
    &root,
    "leaderboard.goo",
    "1. 梅 — 9\n2. Ada — 9\n3. Jo — 8\n",
  );
  both(
    &root,
    "tides.goo",
    "06:00  123 cm\n09:00  131 cm\n12:00  67 cm\n15:00  56 cm\n18:00  119 cm\n",
  );
  both(
    &root,
    "timetable.goo",
    "Lima.... 09:05–10:15\nOslo.... 12:00–13:30\n",
  );
  both(
    &root,
    "traffic.goo",
    concat!(
      "north — 2500000000 bytes (steady)\nwest — 25 bytes (intermittent)\n",
      "south — 0 bytes (idle)\neast — invalid\n",
    ),
  );
  both(
    &root,
    "rotation.goo",
    "slot 0 at stop 0\nslot 1 at stop 8\nslot 5 at stop 1\nslot 12 at stop 5\n",
  );
  both(
    &root,
    "routes.goo",
    "home\nuser 梅\nnotes.md in root\nbuild.md in docs / howto\nno route\n",
  );
  both(
    &root,
    "history.goo",
    "#5 Publish · #4 Review\n#3 Notes · #2 Sketch\n#1 Draft\n",
  );
  both(
    &root,
    "bibs.goo",
    concat!(
      "Bib 102 · River\nBib 150 · River\nBib 151 · Hill\n",
      "Bib 201 · unassigned\n100 runners\n",
    ),
  );
  both(
    &root,
    "bookings.goo",
    concat!(
      "matinee/A7 matinee seat C12\nevening/A7 evening seat G5\nmatinee/F9 waitlist\n",
      "evening/F9 unknown booking\ngala/F9 unknown event\nA7 expected event/booking\n",
    ),
  );
  both(
    &root,
    "departures.goo",
    "Port in 3 min on platform 4\nPark in 13 min on platform 3\n",
  );
  both(
    &root,
    "seats.goo",
    "2 seats in row 1, starting at seat 2\n3 seats in row 2, starting at seat 3\nno group of 4\n",
  );
  both(
    &root,
    "settings.goo",
    "theme = dark\nlanguage = zh\nfont = system\ntheme sources user > defaults\n",
  );
  both(
    &root,
    "minutes.goo",
    concat!(
      "-1441 min = day -2, 23:59\n-1 min = day -1, 23:59\n0 min = day 0, 00:00\n",
      "725 min = day 0, 12:05\n1505 min = day 1, 01:05\n",
    ),
  );
  both(
    &root,
    "modes.goo",
    "0o755 rwxr-xr-x 0b111101101\n0o640 rw-r----- 0b110100000\n0o404 r-----r-- 0b100000100\n",
  );
  both(&root, "legs.goo", "(2, 1) to (-3, 4) takes 8 blocks\n");
  both(&root, "frames.goo", "7e 03 45 67 6f 6f\nReceived goo\n");
  both(
    &root,
    "pickup.goo",
    "Blue before [403, 404]\nBlue after []\nGreen [403, 405]\nAwaiting pickup [406]\n",
  );
  both(
    &root,
    "rehearsal.goo",
    "Choir Loft\nVocals Hall, Booth\nBand Hall\n",
  );
  both(
    &root,
    "rainfall.goo",
    "Rainy days Mon, Wed, Thu\nTotal 20 mm\nWettest Wed\n",
  );
  both(
    &root,
    "mailroom.goo",
    "B2 Sam\nA3 empty\nA1 Aya, Paz\nReturn Jo\n",
  );
  both(
    &root,
    "locate.goo",
    "19 at index 1\ninsert 22 at index 2\ninsert 50 at index 4\n",
  );
  both(
    &root,
    "caret.goo",
    "    let answer = mystery(7);\n                 ^~~~~~~\n",
  );
  both(
    &root,
    "receipt.goo",
    concat!(
      "------- Sale -------\nTea.........    4.50\nCake........    6.05\n",
      "Voucher.....   -1.00\n--------------------\nTotal.......    9.55\n",
    ),
  );
  both(&root, "records.goo", "茶 / pear / plum ff0080\n");
  both(
    &root,
    "roster.goo",
    "passed [\"Ada (91)\", \"Lin (88)\"]\nmissing [\"Sam\"]\n",
  );
  both(
    &root,
    "playlist.goo",
    "1. First Light (172s)\n3. 月夜 (204s)\n",
  );
  both(
    &root,
    "stamps.goo",
    "morning 4101 410a 41ff\nevening 4201 420a 42ff\n",
  );
  both(
    &root,
    "badges.goo",
    "N-008 N-009 N-010 N-011\nS-099 S-100 S-101\n",
  );
  both(&root, "invoice", "lime 3\npear 2\ntotal cents 825\n");
  both(
    &root,
    "seat_labels",
    "Entrance Door 1 / Door 2\nCapacity A (3), B (2)\nRow A A1 A2 A3\nRow B B1 B2\n",
  );
  both(
    &root,
    "radio",
    "Text 47 4f 07 03 e6 b5 b7\nBoth\n47 4f 07 03 e6 b5 b7\n47 4f 07 02 00 ff\n",
  );
  both(
    &root,
    "trail",
    "Cedar Lake\nWalking 85 min\nWith a break 95 min\nLeave 09:15, arrive 10:50\nWith a longer break 11:05\n",
  );
  both(
    &root,
    "decimal",
    "[2048] 2048\n[12x] invalid digit x\n[] missing number\n[2147483648] out of range\n",
  );
  both(
    &root,
    "checkout",
    "subtotal 400\nwith SAVE10 360\nwith credit 325\n",
  );
  success(&root, &["check", "numbers"]);
}

#[test]
fn moving_items_between_files_preserves_behavior() {
  let temp = tempdir().unwrap();
  success(temp.path(), &["new", "shuffle"]);
  let root = temp.path().join("shuffle");
  let src = root.join("src");
  let items = [
    "fn main() { println(odd(top), prize(base), prize(true), wrap(Boxed { n: 7 })); }",
    "pub const top: Count = base + 1;",
    "fn odd(n: Count) -> bool { n != 0 && even(n - 1) }",
    "type Count = i32;",
    "multi fn prize(b: bool) -> Count { if b { 7 } else { 3 } }
    multi fn prize(n: Count) -> Count { n * 2 }",
    "fn wrap(item: Boxed) -> Count { item.n }",
    "fn even(n: Count) -> bool { n == 0 || odd(n - 1) }",
    "const base: i32 = 40;",
    "pub const title: str = \"shuffle 🃏\";",
    "struct Boxed { n: Count }",
  ];
  let mut first = None;
  for permutation in 0..4 {
    let mut items = items.to_vec();
    items.rotate_left(permutation * 2);
    if permutation % 2 == 1 {
      items.reverse();
    }
    let mut files = [
      goolang::Source {
        path: "src/main.goo".into(),
        text: items[..5].join("\n"),
      },
      goolang::Source {
        path: "src/other.goo".into(),
        text: items[5..].join("\n"),
      },
    ];
    layout::connect(&mut files);
    for file in files {
      fs::write(root.join(file.path), file.text).unwrap();
    }
    both(&src, "other.goo", "true 80 7 7\n");
    success(&src, &["build", "-t", "both"]);
    let binary = (
      fs::read(root.join("build/shuffle.wasm")).unwrap(),
      fs::read(root.join("build/shuffle.pyc")).unwrap(),
    );
    assert_eq!(first.get_or_insert_with(|| binary.clone()), &binary);
  }
}

#[test]
fn a_failed_build_preserves_previous_artifacts() {
  let temp = tempdir().unwrap();
  success(temp.path(), &["new", "app"]);
  let root = temp.path().join("app");
  success(&root, &["build", "-t", "both"]);
  let wasm = root.join("build/app.wasm");
  let pyc = root.join("build/app.pyc");
  let before = (fs::read(&wasm).unwrap(), fs::read(&pyc).unwrap());
  let bad = root.join("src/bad.goo");
  fs::write(&bad, "fn oops() -> i32 {\n  true\n}").unwrap();
  fails(
    &root,
    &["build", "src/main.goo", "-t", "both"],
    "bad.goo:2:3",
  );
  fs::write(&bad, "fn main() {}").unwrap();
  fails(&root, &["check"], "duplicate package name");
  assert_eq!(before, (fs::read(wasm).unwrap(), fs::read(pyc).unwrap()));
}

#[test]
fn both_targets_compile_without_interpreters_or_external_tools() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let inputs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/checkout");
  let output = Command::new(GOO)
    .args(["--python-version", support::python_version()])
    .current_dir(root)
    .arg("build")
    .arg(inputs)
    .args(["-t", "both", "--out-dir", "artifacts"])
    .env("PATH", root)
    .env("GOO_PYTHON", root.join("no-interpreter"))
    .env("GOO_JS", root.join("no-engine"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let artifacts = root.join("artifacts");
  assert!(artifacts.join("checkout.pyc").is_file());
  assert!(artifacts.join("checkout.wasm").is_file());
  assert_eq!(fs::read_dir(&artifacts).unwrap().count(), 2);
  let run = Command::new(goolang::python::interpreter())
    .current_dir(artifacts)
    .args(["-I", "-S", "checkout.pyc"])
    .output()
    .unwrap();
  assert!(run.status.success());
  assert_eq!(
    run.stdout,
    b"subtotal 400\nwith SAVE10 360\nwith credit 325\n"
  );
}

#[test]
fn run_tests_across_members_without_replacing_the_application() {
  let temp = tempdir().unwrap();
  success(temp.path(), &["new", "calc"]);
  let root = temp.path().join("calc");
  let src = root.join("src");
  fs::write(
    src.join("main.goo"),
    "fn main() { assert(false); }
    fn double(x: i32) -> i32 { x * 2 }",
  )
  .unwrap();
  success(&root, &["build", "-t", "both"]);
  let app = || {
    (
      fs::read(root.join("build/calc.wasm")).unwrap(),
      fs::read(root.join("build/calc.pyc")).unwrap(),
    )
  };
  let before = app();
  assert_eq!(success(&root, &["test"]), "0 passed, 0 failed\n");
  fs::write(
    src.join("checks.goo"),
    r#"#[test] fn works() { println("two ✨"); assert(main::double(2) == 4); }
    #[test] fn broken() { println("before failure"); assert(false); }"#,
  )
  .unwrap();
  let list = Command::new(GOO)
    .current_dir(&root)
    .args(["test", "--list"])
    .env("PATH", &root)
    .env("GOO_JS", "absent")
    .env("GOO_PYTHON", "absent")
    .output()
    .unwrap();
  assert!(list.status.success());
  assert_eq!(list.stdout, b"broken\nworks\n");
  for target in ["both", "python", "wasm"] {
    assert_eq!(
      success(
        &src,
        &["test", "main.goo", "--filter", "work", "-t", target]
      ),
      "test works ... ok\n1 passed, 0 failed\n"
    );
  }
  fails(&root, &["test", "--filter", "none"], "no tests matched");
  // Stand in for a successful but silent WebAssembly host.
  #[cfg(unix)]
  {
    let mismatch = Command::new(GOO)
      .current_dir(&root)
      .args([
        "test",
        "-t",
        "both",
        "--filter",
        "works",
        "--python-version",
        support::python_version(),
      ])
      .env("GOO_JS", "true")
      .output()
      .unwrap();
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("different output"));
  }
  let output = command(&root, &["test"]);
  assert!(!output.status.success());
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(stderr.contains("broken [python] failed"), "{stderr}");
  assert!(!stderr.contains("[wasm]"), "{stderr}");
  let output = command(&root, &["test", "-t", "both"]);
  assert!(!output.status.success());
  let stderr = String::from_utf8_lossy(&output.stderr);
  for message in [
    "before failure",
    "broken [wasm] failed",
    "broken [python] failed",
  ] {
    assert!(stderr.contains(message), "{stderr}");
  }
  assert_eq!(
    output.stdout,
    b"test broken ... FAILED\ntest works ... ok\n1 passed, 1 failed\n"
  );
  assert_eq!(app(), before);
  success(&root, &["build", "-t", "both"]);
  assert_eq!(app(), before);
}

#[test]
fn library_and_rfc_tests() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  success(root, &["new", "math", "--lib"]);
  assert_eq!(
    success(root, &["test", "math"]),
    "test adds_two_numbers ... ok\n1 passed, 0 failed\n"
  );
  let example = include_str!("../rfcs/0005-package-tests.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  fs::write(root.join("rfc.goo"), example).unwrap();
  assert_eq!(
    success(root, &["test", "rfc.goo", "-t", "both"]),
    "test doubles_negative_values ... ok\n1 passed, 0 failed\n"
  );
  assert!(!root.join("build").exists());
  let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
  for (package, count) in [
    ("badges.goo", 2),
    ("batches.goo", 2),
    ("bibs.goo", 2),
    ("bookings.goo", 2),
    ("canteen", 3),
    ("caret.goo", 2),
    ("collections.goo", 3),
    ("columns.goo", 2),
    ("decimal", 3),
    ("departures.goo", 2),
    ("dump.goo", 2),
    ("festival", 2),
    ("field_log.goo", 2),
    ("grades.goo", 2),
    ("graymap.goo", 2),
    ("headers.goo", 2),
    ("headings.goo", 2),
    ("history.goo", 2),
    ("invoice", 2),
    ("invoice/packages/billing", 1),
    ("judges.goo", 2),
    ("kiosk.goo", 2),
    ("labels.goo", 2),
    ("laps.goo", 2),
    ("leaderboard.goo", 2),
    ("legs.goo", 2),
    ("line_map", 3),
    ("locate.goo", 2),
    ("mailroom.goo", 2),
    ("rainfall.goo", 2),
    ("rehearsal.goo", 2),
    ("repair.goo", 2),
    ("pickup.goo", 2),
    ("frames.goo", 2),
    ("minutes.goo", 2),
    ("modes.goo", 2),
    ("numbers", 2),
    ("palette.goo", 2),
    ("panel", 3),
    ("pantry.goo", 1),
    ("patterns.goo", 2),
    ("phasors.goo", 2),
    ("playlist.goo", 2),
    ("primitives.goo", 2),
    ("priority_queue.goo", 1),
    ("radio", 1),
    ("radio/packages/wire", 3),
    ("receipt.goo", 2),
    ("records.goo", 3),
    ("roster.goo", 2),
    ("rotation.goo", 2),
    ("routes.goo", 2),
    ("sampling.goo", 3),
    ("sensor.goo", 2),
    ("subnet", 3),
    ("packing", 3),
    ("seat_labels", 1),
    ("seat_labels/packages/theater", 2),
    ("seats.goo", 2),
    ("sequences.goo", 3),
    ("serials.goo", 2),
    ("settings.goo", 2),
    ("stamps.goo", 2),
    ("standings.goo", 1),
    ("stops.goo", 2),
    ("swatches.goo", 1),
    ("rhythm.goo", 1),
    ("stopovers.goo", 1),
    ("meeting_times.goo", 1),
    ("balances.goo", 2),
    ("preamble.goo", 1),
    ("coordinates.goo", 1),
    ("elevation.goo", 2),
    ("checkpoints.goo", 2),
    ("scoreboard.goo", 2),
    ("readings.goo", 3),
    ("workshop.goo", 3),
    ("greenhouse.goo", 2),
    ("sheets.goo", 3),
    ("shifts.goo", 2),
    ("parcels.goo", 2),
    ("tally.goo", 2),
    ("temperatures.goo", 2),
    ("tickets.goo", 2),
    ("tides.goo", 2),
    ("timetable.goo", 1),
    ("trace_training.goo", 2),
    ("traffic.goo", 2),
    ("trail", 1),
    ("trail/packages/hikes", 1),
    ("trail/packages/tracks", 1),
    ("transcript.goo", 2),
    ("turnstile.goo", 2),
    ("varints.goo", 2),
  ] {
    let output = success(&examples, &["test", package, "-t", "both"]);
    let expected = format!("{count} passed, 0 failed");
    assert_eq!(output.lines().last(), Some(expected.as_str()), "{package}");
  }
  both(
    &examples,
    "pantry.goo",
    "left [\"tea\", \"cocoa\"]\nmissing [\"juice\"]\n",
  );
  both(&examples, "patterns.goo", "readings 2 total 42\n");
  both(
    &examples,
    "priority_queue.goo",
    "1. invoices\n2. tickets\n3. poster\n",
  );
  both(
    &examples,
    "rhythm.goo",
    "1 kick  90\n2 hat   40\n3 kick  90\n4 hat   40\n5 kick  90\n6 hat   40\n7 snare 85\n8 hat   60\n",
  );
  both(
    &examples,
    "stopovers.goo",
    "York → Lancaster via Leeds / Preston (2h 23m)\nExeter → Bath via Taunton / Bristol (1h 29m)\n",
  );
  both(
    &examples,
    "meeting_times.goo",
    "10:30, 11:00\nNo common time\nNo replies\n",
  );
  both(
    &examples,
    "balances.goo",
    "Opening 100\n+45 -> 145\n-70 -> 75\n+30 -> 105\n",
  );
  both(
    &examples,
    "preamble.goo",
    "Notes 2\n12:00 23\n# check probe\n12:05 24\n",
  );
  both(
    &examples,
    "checkpoints.goo",
    "(true, true, false)\n(true, false, true)\n",
  );
  both(
    &examples,
    "scoreboard.goo",
    "Ada trails by 2\nLin leads\nSam trails by 1\n",
  );
  both(
    &examples,
    "shifts.goo",
    "North at 9:00\nNorth at 10:00\nSouth at 14:00\n",
  );
  both(
    &examples,
    "training_report.goo",
    concat!(
      "<training>\n",
      "  <step>\n    <loss>\n      1.250\n    </loss>\n  </step>\n",
      "  <step>\n    <loss>\n    </loss>\n  </step>\n",
      "  <step>\n    <loss>\n      0.750\n    </loss>\n  </step>\n",
      "</training>\n",
    ),
  );
  both(
    &examples,
    "readings.goo",
    "[20, 18, 16]\n[false, true, false]\n",
  );
  both(
    &examples,
    "workshop.goo",
    "Full program 85 min\nTalks only 65 min\n",
  );
  both(
    &examples,
    "greenhouse.goo",
    "Gate too cold\nNorth offline\nSouth 21 °C\nRoof too warm\n",
  );
  both(&examples, "sheets.goo", "Plum 1–4\nPlum 5–8\nPlum 9–10\n");
  both(&examples, "tickets.goo", "Dawn · seat 8\nDusk · sold out\n");
  both(&examples, "parcels.goo", "BX-8, BX-1, BX-6\n14 kg\n");
  both(&examples, "elevation.goo", "[5, 2, 1] 8\n");
  both(&examples, "coordinates.goo", "[7, 3, 2] 12\n");
  both(&examples, "sequences.goo", "goo Goo\n30 00010203\n");
  both(
    &examples,
    "standings.goo",
    "Comets 2 11\nJets 0 0\nSkates 1 5\n",
  );
  both(
    &examples,
    "swatches.goo",
    "leaf #266c4fff\nshade #266c4f80\n",
  );
  both(
    &examples,
    "collections.goo",
    "pear 3\nlime 1\napple 1\nmissing fig\n",
  );
  both(
    &examples,
    "primitives.goo",
    "1267650600228229401496703205376 1267650600228229401496703205377\n(3+4j) 5.0 (3-4j)\n00ffe6b5b7 255 5\nmissing 42\n",
  );
}

#[test]
fn readme_and_language_guide_examples() {
  let dir = tempdir().unwrap();
  let expected = [
    "15\n",
    "true\n",
    "2 海 🌙\n",
    "\"tea\" × 3 = 375 cents\n{tags} [\"green\", \"tea\"]\n",
    "0042 |Cedar...| 0x002a\n1,234,567 -00012 茶\n|  海🌙  |   [2, 4]\n",
    "37.5% 12,500.00 1.25e+04\n-0.00 +0.00 12.00\n",
    "    2j | 0.00+2.00j\n1.25-0.00j | +1.25+0.00j\n",
    "0X000A\n[\"0X000A\", \"0X0014\", \"0X001E\"]\nQueue... 62.5%\n",
    "true false\n28\n[12, 13, 14]\n",
    "123 1\n[39, 41] 0\n[86, 78, 82]\n2 final 43\n",
    "true false false\ntrue true [true]\nfalse\nfalse true\n",
    "north 20 24\n66 (20, 24)\n",
    "(\"tap\", 2, \"tap\", 2, \"tap\", 2) 2\n((\"tap\", 2), (\"tap\", 2))\n",
    "N-042 42\n",
    "2 8\nblue\ngreen\n",
    "Blue 0\nRed 10\n",
    "true\ntrue\nfalse\n",
    "[] [\"Jo\"]\n{1, 2} {1, 2} true\n",
    "[3, 0, 7] 12 Wed\n[] [[], []]\n",
    "[12] None Full\n",
    "0 -1\nNone 2\nPier End\n",
    "[\"Ada\", \"Lin\"] 16\n[(\"Ada\", 7), (\"Lin\", 9)]\n([], [])\n",
    "[4, 7, 2, 8, 3] 24\n[[1], [2], [3]]\n",
    "[(4, 9), (9, 7), (7, 11)]\n[5, -2, 4]\n[]\n",
    concat!(
      "[(3, \"Review\"), (2, \"Sketch\")]\n",
      "(3, \"Review\") (2, \"Sketch\")\n",
      "[2147483646, 2147483645, 2147483644]\n7\n",
    ),
    "123 B7\n1237\n[4, 5, 6]\n",
    "[(1, \"A\"), (3, \"C\"), (5, \"E\")]\n[\"B\", \"D\", \"F\"]\n[\"A\", \"B\"]\n",
    "{\"west\": 4} [4]\n[1, 2, 3, 2, 4, 6]\n",
    "25 positive\n",
    "begin train\nend train\n5\n",
    "<step>\n  <loss>\n    0.25\n  </loss>\n</step>\n",
    "commit Result::Ok(\"next\")\nskip Result::Ok(\"next\")\nResult::Err(\"invalid size -1\")\n",
    "4\ncommit\nResult::Ok(None)\nResult::Err(\"negative\")\nResult::Err(\"failed with ZeroDivisionError\")\n",
    "15\n",
    "38\n[8, 10]\n",
    "Ada (3, 5, 2) 10 true\n3 2\n",
    "[0, 2] [3, 2] {\"tea\": 3, \"pear\": 3}\n",
    "goo gold!\n[\"east\", \"west\", \"south\"]\n",
    "64 8\n",
    "12\n",
    "7\n14\n",
    "(4, 5)\n(5, 6)\n(4, 6)\n",
    "[\"Sketch\", \"Review\"]\n[\"Publish\"]\n[\"Draft\"]\n",
    "Next stop Red 7\nNext stop Red\nNext stop Gate 3\n",
    "4\nGOO\n",
    "6\n[4]\n",
    "4660 1 32768\n",
    "true true\nfalse true\n",
    "3 0 16\n",
    "guest Lin #7\n",
    "2 tea\nunknown item\nempty order\nexpected code and quantity\n",
    "(3, 4) 25\n[6] 6\n[1, 2] 3\nother\n",
    "negative\ndigit 7\ntwo digits\nlarger\n",
    "3 0\n0\n",
    "room 18 room 20\nroom 19\n",
    "room 18 17\n",
    "room 21\n",
    "red blue 3\n",
    "[\"A-1\", \"A-2\"]\nB-3\n",
    "empty\nonly 8\n2 to 3 with 0 between\n4 to 7 with 2 between\n",
    "tea 15\ncup unavailable\ncake unavailable\npear unavailable\n",
    "anonymous anonymous ADA\nfalse false true\n",
    "7 10\n",
    "12 15\n",
    "10 10\n11 11\n",
    "12 true\n",
    "[0, 0, 8]\n",
    "Row C Row C\nC (2) C (2)\nDoor 1 / Door 2\n",
    "[19, 26] 26\n[4, 6]\n",
    "[17, 260]\n[[0, 17], [1, 4]]\n",
    "{\"Wed\",}\nNone\n13\n4\n",
    "[0, 3, 4, 9]\n[(\"Goo\", 3), (\"☕\", 4), (\"ready\", 9)]\n[0]\n",
    "[\"C\", \"D\", \"E\", \"F\"]\nKeys ABCD Keys ABCD!\n",
    "[\"Ace\", \"Queen\", \"King\"] [\"Ace\", \"King\"]\n[\"Jack\", \"Ace\", \"King\"] [\"Ace\", \"King\", \"Ten\"]\ngoo\n",
    "[\"tea\", \"juice\", \"tea\"] [\"juice\", \"tea\"]\n[\"juice\", \"tea\"]\neg\n",
    "2 1 3\n1 3\n",
    "Bo\n1\n0\n[0, 5]\n",
    "[3, 5, 3]\nNone\n11\n[0, 2]\n",
    "Ticket { title: \"梨\", count: 3 }\nfirst = Ticket { title: \"梨\", count: 3 }\nNone\n",
    "too short\n5\n",
    "[7] [4, 2] 1\n",
    "2\n",
    "[\"Ada\", \"Lin\"] 3 4\n",
    "MINA None\ntrue true true\n",
    "count must be a number\nport is missing\n",
    "value 7\nnegative\n",
    "finished reading\nResult::Ok(3)\nfinished reading\nResult::Err(\"missing draft\")\n",
    "80\n0\n0\n",
    "north 3 12\n",
    "12 0\n",
    "test doubles_negative_values ... ok\n1 passed, 0 failed\n",
    "4000000000 1267650600228229401496703205376\n-2 -3.5 -3 2\n3.0 4.0 (3-4j) 5.0\n",
    "2 4 -2\n2.0 2.67\n1200 1400\n",
    "1\n8 1\n-5\n",
    "-1 23 59\n(-3, 2) (-3, -2)\n(3.0, 1.5)\n",
    "3602879701896397 36028797018963968\ntrue false\n(-15, 4) 7 1\n",
    "0x1.999999999999ap-4 true\n0.125 -0x0.0p+0\n",
    "493 0o755 0b111101101\n-0xff -255 35\n",
    "02 01 513\n85 ff -123\n10 2\n",
    "2 7 海🦀\n01e6b5b7f09fa68000ff 1 255\n",
    "GOO ZOO\nsea id\n",
    "good Good food\n",
    "AB OK\n16706 20299\n03020100 ff\n",
    "[goo] [Goo]\n+---- Name goo\n",
    "00-0102-03ff 0001-0203-ff\nGoo 47 6f 6f\n",
    "[\"tower_2\", \"茶\", \"é\", \"class\"]\ntrue\n",
    "Tea... 005 -009\n-茶-- --ab-\nb'007' 41000000\n",
    "A   Qty Item\n12  3   Tea\nxy\n782020ff 5a09ff\n",
    "abss\nmoonlight\nbc a-b\n",
    "3 4 茶|pear||plum\nname 00ff\n",
    "Quay → Museum → Hill\n0 / 4 / 9\nR·2\nR3|open|East\n",
    "missing 0 9\nfalse true false false\n",
  ];
  let snippets = [
    include_str!("../README.md"),
    include_str!("../docs/language.md"),
    include_str!("../docs/primitives.md"),
  ]
  .iter()
  .flat_map(|doc| doc.split("```rust\n").skip(1))
  .map(|code| code.split_once("```").unwrap().0)
  .collect::<Vec<_>>();
  assert_eq!(snippets.len(), expected.len());
  for (i, (src, output)) in snippets.iter().zip(expected).enumerate() {
    let file = format!("guide{i}.goo");
    fs::write(dir.path().join(&file), src).unwrap();
    if src.contains("#[test]") {
      assert_eq!(success(dir.path(), &["test", &file, "-t", "both"]), output);
    } else {
      both(dir.path(), &file, output);
    }
  }
}

#[test]
fn library_host_samples_receive_only_binary_artifacts() {
  let temp = tempdir().unwrap();
  let lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/numbers");
  success(
    temp.path(),
    &[
      "build",
      lib.to_str().unwrap(),
      "-t",
      "both",
      "--out-dir",
      ".",
    ],
  );
  for sample in ["host.mjs", "host.py"] {
    fs::copy(lib.join(sample), temp.path().join(sample)).unwrap();
  }
  for (mut host, sample, binary) in [
    (Command::new("bun"), "host.mjs", "numbers.wasm"),
    (Command::new("node"), "host.mjs", "numbers.wasm"),
    (
      Command::new(goolang::python::interpreter()),
      "host.py",
      "numbers.pyc",
    ),
  ] {
    let output = host
      .current_dir(temp.path())
      .args([sample, binary])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{sample}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"gcd 6\n2 is prime\n97 is prime\n");
  }
}

#[path = "cli/python_attempt.rs"]
mod python_attempt;
#[path = "cli/python_bindings.rs"]
mod python_bindings;
#[path = "cli/python_identity.rs"]
mod python_identity;
#[path = "cli/python_imports.rs"]
mod python_imports;
#[path = "cli/python_names.rs"]
mod python_names;
