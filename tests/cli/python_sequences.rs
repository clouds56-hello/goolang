use super::*;

fn check(target: &str) {
  let rfc = include_str!("../../rfcs/0189-python-sequence-inputs.md");
  let sample = include_str!("../fixtures/python_sequences.goo");
  let script = include_str!("../fixtures/python_sequences.py");
  let guide = rfc_sample(rfc, "rust");
  let client = rfc_sample(rfc, "python");
  python_client(
    target,
    "rows",
    &format!("{sample}\n{guide}"),
    &format!("{script}\n{client}"),
  );
}

#[test]
fn bytecode() {
  check("python");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension");
}

#[test]
fn many_fields_do_not_change_checker_order() {
  let fields = vec!["i32"; 300].join(", ");
  let source = format!("pub fn wide(a: ({fields})) -> i32 {{ a.299 }}");
  let script = r#"
import sys
sys.path.insert(0, ".")
import rows

assert rows.wide(tuple(range(300))) == 299
assert rows.wide((0,) * 299 + (2**33 - 1,)) == -1
try:
  rows.wide((0,) * 299 + (True,))
except TypeError:
  pass
else:
  raise AssertionError("unchecked last element")
"#;
  python_client("python", "rows", &source, script);
}
