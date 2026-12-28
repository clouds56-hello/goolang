//! Optional CPython entry points. Both import names load the same shared
//! object, so a column returns exactly the ndarray class registered by numpy.
//! The Goo archive and the numerical implementation have no Python dependency.
mod arrays;
mod errstate;
mod frames;
mod numeric;

use goo_science::{Error, Number};
use pyo3::{
  IntoPyObjectExt,
  exceptions::{
    PyException, PyIndexError, PyNotImplementedError, PyOverflowError, PyRuntimeError, PyTypeError,
    PyValueError,
  },
  prelude::*,
  types::{PyBool, PyInt, PyModule},
};

pyo3::create_exception!(polars, PolarsError, PyException);
pyo3::create_exception!(polars, ColumnNotFoundError, PolarsError);
pyo3::create_exception!(numpy, LinAlgError, PyValueError);

fn error(e: Error) -> PyErr {
  if let Some(err) = e.callback_error::<PyErr>() {
    return Python::attach(|py| err.clone_ref(py));
  }
  let message = e.to_string();
  match e {
    Error::Value(_) => PyValueError::new_err(message),
    Error::LinearAlgebra(_) => LinAlgError::new_err(message),
    Error::CopyRequired(_) => PyRuntimeError::new_err(message),
    Error::Index => PyIndexError::new_err(message),
    Error::Key(_) => ColumnNotFoundError::new_err(message),
    Error::Overflow => PyOverflowError::new_err(message),
    Error::Type(_) => PyTypeError::new_err(message),
    Error::Unsupported(_) => PyNotImplementedError::new_err(message),
    Error::Table(_) => PolarsError::new_err(message),
    Error::Internal => PyRuntimeError::new_err(message),
  }
}

// CPython integers outside i128 must fail instead of silently becoming floats.
fn number(value: &Bound<'_, PyAny>) -> PyResult<Number> {
  if value.is_instance_of::<PyBool>() {
    value.extract().map(Number::Bool)
  } else if value.is_instance_of::<PyInt>() {
    value.extract().map(Number::Int)
  } else {
    value.extract().map(Number::Float)
  }
}

fn scalar(py: Python<'_>, n: Number) -> PyResult<Py<PyAny>> {
  match n {
    Number::Bool(v) => v.into_py_any(py),
    Number::Int(n) => n.into_py_any(py),
    Number::Float(n) => n.into_py_any(py),
  }
}

fn submodule<'py>(module: &Bound<'py, PyModule>, name: &str) -> PyResult<Bound<'py, PyModule>> {
  let full = format!("{}.{name}", module.name()?);
  let child = PyModule::new(module.py(), &full)?;
  module.add(name, &child)?;
  module
    .py()
    .import("sys")?
    .getattr("modules")?
    .set_item(full, &child)?;
  Ok(child)
}

#[pymodule]
fn numpy(module: &Bound<'_, PyModule>) -> PyResult<()> {
  arrays::register(module)?;
  errstate::register(module)?;
  numeric::register(module)
}

#[pymodule]
fn polars(module: &Bound<'_, PyModule>) -> PyResult<()> {
  frames::register(module)
}
