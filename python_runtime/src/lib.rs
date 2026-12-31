//! Optional accelerators called by the CPython bytecode emitter.

mod tile;

use pyo3::{
  exceptions::{PyOverflowError, PyTypeError},
  prelude::*,
  types::PyInt,
};

fn word(value: &Bound<'_, PyAny>) -> PyResult<i32> {
  if !value.is_exact_instance_of::<PyInt>() {
    return Err(PyTypeError::new_err("expected i32"));
  }
  match value.extract::<i64>() {
    Ok(n) => Ok(n as i32),
    // Python callers can supply integers of any width. Keep their low bits
    // without converting the entire magnitude to a Rust big integer.
    Err(e) if e.is_instance_of::<PyOverflowError>(value.py()) => {
      Ok(value.bitand(u32::MAX)?.extract::<u32>()? as i32)
    }
    Err(e) => Err(e),
  }
}

#[pyfunction(signature = (a, b, /))]
fn add_i32(a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<i32> {
  Ok(word(a)?.wrapping_add(word(b)?))
}

#[pymodule]
fn _goo_runtime(module: &Bound<'_, PyModule>) -> PyResult<()> {
  module.add_function(wrap_pyfunction!(add_i32, module)?)?;
  module.add_function(wrap_pyfunction!(tile::tile_cache_v1, module)?)
}
