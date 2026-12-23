use super::*;

const GUIDE: &str = include_str!("../../rfcs/0305-shared-python-dictionaries.md");

#[test]
fn shared_dictionary_guide() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "worker.py", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    check_python_guide(root, host, "1\n");
  }
}

#[test]
fn python_edits_and_goo_reads_share_a_checked_dictionary() {
  for host in hosts() {
    python_client(
      host,
      "shared_api",
      include_str!("../fixtures/shared_dictionaries.goo"),
      include_str!("../fixtures/shared_dictionaries.py"),
    );
  }
}

#[test]
fn bytecode_exports_accept_their_own_scalar_key_tables_without_narrowing() {
  python_client(
    "python",
    "keys",
    r#"
use python::PyObject;

pub fn table() -> dict<i32, str> { {1: "one"} }
pub fn lookup(d: dict<i32, str>, change: PyObject) -> str {
  change(d);
  d[1]
}
"#,
    r#"
import sys
sys.path.insert(0, ".")
import keys

d = keys.table()
assert keys.lookup(d, lambda x: x.update({1: "ok"})) == d[1] == "ok"
try:
  keys.lookup({1: "a", 2**32 + 1: "b"}, lambda x: None)
except OverflowError:
  pass
else:
  raise AssertionError("narrowed a dictionary key")
"#,
  );
}
