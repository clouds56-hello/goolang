//! Rust adapters to NumPy's C API. Goo passes live arrays with the GIL held.
use numpy::{Ix1, Ix2, PyArray, PyArray2, ndarray::Dimension};
use pyo3::{
  exceptions::{PyRuntimeError, PyTypeError},
  ffi::PyObject,
  prelude::*,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

// Restore the original exception before returning to Goo. A Rust panic
// must never unwind across the C ABI.
fn checked<T: Default>(f: impl FnOnce(Python<'_>) -> PyResult<T>) -> T {
  Python::attach(|py| {
    match catch_unwind(AssertUnwindSafe(|| f(py))) {
      Ok(Ok(value)) => return value,
      Ok(Err(error)) => error.restore(py),
      Err(_) => PyRuntimeError::new_err("native NumPy adapter panicked").restore(py),
    }
    T::default()
  })
}

fn array<'a, 'py, D: Dimension>(
  value: &'a Bound<'py, PyAny>,
  name: &str,
) -> PyResult<&'a Bound<'py, PyArray<f64, D>>> {
  value.cast().map_err(|_| {
    let ndim = D::NDIM.expect("fixed rank");
    PyTypeError::new_err(format!(
      "{name} must be a {ndim}D NumPy array with native float64 dtype"
    ))
  })
}

/// Dot product of two float64 vectors.
///
/// # Safety
/// Both arguments must be live, borrowed Python references. The caller
/// must hold the GIL and check for a Python exception on return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn numpy_dot_f64(a: *mut PyObject, b: *mut PyObject) -> f64 {
  checked(|py| {
    // SAFETY: The caller keeps both objects rooted for this call.
    let (a, b) = unsafe {
      (
        Bound::from_borrowed_ptr(py, a),
        Bound::from_borrowed_ptr(py, b),
      )
    };
    numpy::dot(array::<Ix1>(&a, "a")?, array::<Ix1>(&b, "b")?)
  })
}

/// Matrix product of two float64 matrices. Return a new reference or NULL.
///
/// # Safety
/// Both arguments must be live, borrowed Python references. The caller
/// must hold the GIL and consume the result or the pending exception.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn numpy_matrix_product_f64(
  a: *mut PyObject,
  b: *mut PyObject,
) -> *mut PyObject {
  checked(|py| {
    // SAFETY: The caller keeps both objects rooted for this call.
    let (a, b) = unsafe {
      (
        Bound::from_borrowed_ptr(py, a),
        Bound::from_borrowed_ptr(py, b),
      )
    };
    let product: Bound<'_, PyArray2<f64>> =
      numpy::dot(array::<Ix2>(&a, "a")?, array::<Ix2>(&b, "b")?)?;
    Ok(product.into_ptr())
  })
}
