use super::*;

fn check(target: &str) {
  python_client(
    target,
    "pressure",
    include_str!("../fixtures/python_temporaries.goo"),
    include_str!("../fixtures/python_temporaries.py"),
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
