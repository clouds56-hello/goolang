use std::{process::Command, sync::OnceLock};

/// Detect only the test runtime's ABI. Actual builds select the format explicitly.
pub fn python_version() -> &'static str {
  static VERSION: OnceLock<String> = OnceLock::new();
  VERSION.get_or_init(|| {
    let out = Command::new(goolang::python::interpreter())
      .args([
        "-I",
        "-S",
        "-c",
        "import sys\nprint('%d.%d' % sys.version_info[:2])",
      ])
      .output()
      .expect("set GOO_PYTHON to CPython 3.12, 3.13, or 3.14");
    let name = String::from_utf8(out.stdout).unwrap().trim().to_owned();
    name.parse::<goolang::python::Version>().unwrap();
    name
  })
}
