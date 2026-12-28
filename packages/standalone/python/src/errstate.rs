//! Apply one numerical error policy per Python context. The Rust kernels
//! never call Python while holding a read guard on user-visible storage.
use goo_science::{Array, FloatingPoint};
use pyo3::{
  exceptions::{PyFloatingPointError, PyRuntimeError, PyRuntimeWarning, PyValueError},
  prelude::*,
  types::PyDict,
};
use std::ffi::CString;

const KEYS: [&str; 4] = ["divide", "over", "under", "invalid"];
const LABELS: [&str; 4] = ["divide by zero", "overflow", "underflow", "invalid value"];

fn context(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
  py.import("numpy")?.getattr("_error_state")
}

#[pyfunction]
fn geterr(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
  context(py)?
    .call_method0("get")?
    .cast_into::<PyDict>()?
    .copy()
}

#[pyclass(name = "errstate", module = "numpy")]
struct ErrState {
  changes: [Option<String>; 4],
  token: Option<Py<PyAny>>,
}

impl ErrState {
  fn next<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
    let state = geterr(py)?;
    for (key, value) in KEYS.iter().zip(&self.changes) {
      if let Some(mode) = value {
        state.set_item(key, mode)?;
      }
    }
    Ok(state)
  }
}

#[pymethods]
impl ErrState {
  #[new]
  #[pyo3(signature=(*,all=None,divide=None,over=None,under=None,invalid=None))]
  fn new(
    all: Option<&str>,
    divide: Option<&str>,
    over: Option<&str>,
    under: Option<&str>,
    invalid: Option<&str>,
  ) -> PyResult<Self> {
    let changes = [divide, over, under, invalid].map(|choice| choice.or(all).map(str::to_owned));
    for mode in changes.iter().flatten() {
      if !matches!(mode.as_str(), "ignore" | "raise" | "warn") {
        return Err(PyValueError::new_err(
          "supported modes are ignore, warn and raise",
        ));
      }
    }
    Ok(Self {
      changes,
      token: None,
    })
  }

  fn __enter__(&mut self, py: Python<'_>) -> PyResult<()> {
    if self.token.is_some() {
      return Err(PyRuntimeError::new_err("errstate is already active"));
    }
    self.token = Some(
      context(py)?
        .call_method1("set", (self.next(py)?,))?
        .unbind(),
    );
    Ok(())
  }
  fn __exit__(
    &mut self,
    py: Python<'_>,
    _ty: &Bound<'_, PyAny>,
    _err: &Bound<'_, PyAny>,
    _trace: &Bound<'_, PyAny>,
  ) -> PyResult<()> {
    let token = self
      .token
      .take()
      .ok_or_else(|| PyRuntimeError::new_err("errstate was not entered"))?;
    context(py)?.call_method1("reset", (token,))?;
    Ok(())
  }
}

pub(crate) fn apply(
  py: Python<'_>,
  result: goo_science::Result<(Array, FloatingPoint)>,
  name: &str,
) -> PyResult<Array> {
  let (out, s) = result.map_err(crate::error)?;
  let raised = [s.divide, s.over, s.under, s.invalid];
  if raised.contains(&true) {
    let state = geterr(py)?;
    for i in 0..KEYS.len() {
      if !raised[i] {
        continue;
      }
      let msg = format!("{} encountered in {name}", LABELS[i]);
      match state.get_item(KEYS[i])?.unwrap().extract::<&str>()? {
        "raise" => return Err(PyFloatingPointError::new_err(msg)),
        "warn" => PyErr::warn(
          py,
          &py.get_type::<PyRuntimeWarning>(),
          &CString::new(msg).unwrap(),
          1,
        )?,
        _ => {}
      }
    }
  }
  Ok(out)
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
  let py = module.py();
  let defaults = PyDict::new(py);
  for key in KEYS {
    defaults.set_item(key, if key == "under" { "ignore" } else { "warn" })?;
  }
  let options = PyDict::new(py);
  options.set_item("default", defaults)?;
  let state = py
    .import("contextvars")?
    .getattr("ContextVar")?
    .call(("numpy.errstate",), Some(&options))?;
  module.add("_error_state", state)?;
  module.add_class::<ErrState>()?;
  module.add_function(wrap_pyfunction!(geterr, module)?)?;
  Ok(())
}
