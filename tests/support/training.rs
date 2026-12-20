//! Build each training package once for the selected interpreter.
use goolang::{Package, ir::Program, native, python};
use std::{fs, path::Path};

pub fn module(root: &Path, name: &str, extension: bool) -> Program {
  let package = Package::load(format!("workloads/{name}")).unwrap();
  let program = package
    .check()
    .unwrap_or_else(|err| panic!("{}", package.render(&err)));
  let version = super::support::python_version().parse().unwrap();
  let bytes = python::emit_for(&program, version).unwrap();
  fs::write(root.join(format!("{name}.pyc")), bytes).unwrap();
  if extension {
    let ext = root.join("ext");
    fs::create_dir_all(&ext).unwrap();
    let bytes = native::emit_extension(&program, name).unwrap();
    fs::write(ext.join(format!("{name}.so")), bytes).unwrap();
  }
  program
}
