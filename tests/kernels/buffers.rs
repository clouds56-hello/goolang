use super::*;

const BUFFERS: &str = include_str!("../../rfcs/0169-python-kernel-buffers.md");

#[test]
fn cpu_buffers_use_the_compiled_loop_without_torch() {
  let dir = tempdir().unwrap();
  let path = extension(dir.path(), "workloads/train_ops", "train_ops", false);
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}\nassert 'torch' not in sys.modules",
    section(BUFFERS, "```python\n")
  );
  let output = Command::new(goolang::python::interpreter())
    .current_dir(dir.path())
    .args(["-I", "-S", "-c", &script])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(output.stdout, section(BUFFERS, "```text\n").as_bytes());
  assert!(
    Command::new(goolang::python::interpreter())
      .args(["-I", "-S", "-X", "dev", "tests/fixtures/kernel_buffers.py"])
      .arg(path)
      .status()
      .unwrap()
      .success()
  );
  for target in ["python", "native"] {
    let result = Command::new(GOO)
      .args([
        "run",
        "workloads/buffer_step.goo",
        "-t",
        target,
        "--python-version",
        support::python_version(),
      ])
      .env("PYTHONPATH", dir.path())
      .env("GOO_TIMING", "0")
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, b"[0.5, 1.75, 3.5, 4.0625]\n");
  }
}

#[test]
fn buffer_entry_points_follow_kernel_order_and_arity() {
  let low = "#[kernel(sum)] pub fn square(x: float) -> float { x * x }";
  let names = (0..16).map(|i| format!("n{i}")).collect::<Vec<_>>();
  let params = names
    .iter()
    .map(|n| format!("{n}: float"))
    .collect::<Vec<_>>();
  let high = format!(
    "#[kernel] pub fn total({}) -> float {{ {} }}",
    params.join(", "),
    names.join(" + ")
  );
  let binary = |source| {
    let program = Package::single(source).check().unwrap();
    native::emit_extension(&program, "wide").unwrap()
  };
  let first = binary(format!("{low}\n{high}"));
  assert!(first == binary(format!("{high}\n{low}")));
  let dir = tempdir().unwrap();
  fs::write(dir.path().join("wide.so"), first).unwrap();
  let script = r#"
import sys
sys.path.insert(0, ".")
import wide
from array import array

row = array("d", [-0.5, 2.0])
output = array("d", [0, 0])
assert wide.total(*([row] * 16), out=output) is output
assert output.tolist() == [-8.0, 32.0]
wide.total(*([1] * 15 + [row]), out=output)
assert output.tolist() == [14.5, 17.0]
assert wide.total(*range(16)) == 120
row.append(2)
output.append(3)
"#;
  assert!(
    Command::new(goolang::python::interpreter())
      .current_dir(dir.path())
      .args(["-I", "-S", "-c", script])
      .status()
      .unwrap()
      .success()
  );
}

#[test]
#[ignore = "requires NumPy"]
fn numpy_kernel_buffers_match_native_storage() {
  let dir = tempdir().unwrap();
  let path = extension(dir.path(), "workloads/train_ops", "train_ops", false);
  assert!(
    Command::new(goolang::python::interpreter())
      .args(["-I", "tests/fixtures/numpy_buffers.py"])
      .arg(path)
      .status()
      .unwrap()
      .success()
  );
}
