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

#[cfg(bundled_native_runtime)]
#[test]
fn extension() {
  check("extension");
}
