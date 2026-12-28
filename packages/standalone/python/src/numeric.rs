use crate::{
  LinAlgError,
  arrays::{NdArray, dims, input, parse_dtype},
  error, number, submodule,
};
use goo_science::{Array, Binary, Compare, DType, Join, Number, Reduction, Unary};
use pyo3::{
  IntoPyObjectExt,
  exceptions::{PyAssertionError, PyTypeError, PyValueError},
  prelude::*,
};

fn dtype_or(dtype: Option<&Bound<'_, PyAny>>, default: DType) -> PyResult<DType> {
  Ok(dtype.map(parse_dtype).transpose()?.unwrap_or(default))
}

#[pyfunction]
#[pyo3(signature=(a,dtype=None,order=None,*,copy=None))]
fn asarray(
  a: &Bound<'_, PyAny>,
  dtype: Option<&Bound<'_, PyAny>>,
  order: Option<&str>,
  copy: Option<bool>,
) -> PyResult<Py<PyAny>> {
  let dtype = dtype.map(parse_dtype).transpose()?;
  let order = order.unwrap_or("K");
  let matches = |x: &Array| match order {
    "C" => Ok(x.contiguous(false)),
    "F" => Ok(x.contiguous(true)),
    "A" => Ok(x.contiguous(false) || x.contiguous(true)),
    "K" => Ok(true),
    _ => Err(PyValueError::new_err("order must be C, F, A or K")),
  };
  if let Ok(old) = a.cast::<NdArray>() {
    let arr = &old.get().array;
    if matches(arr)? && dtype.unwrap_or(arr.dtype()) == arr.dtype() {
      if copy != Some(true) {
        if a.is_exact_instance_of::<NdArray>() {
          return Ok(a.clone().unbind());
        }
        return old.get().view_of(arr.clone()).into_py_any(a.py());
      }
      return NdArray::from(arr.copy(order).map_err(error)?).into_py_any(a.py());
    }
  }
  if copy == Some(false) {
    return Err(PyValueError::new_err(
      "cannot create an array without copying",
    ));
  }
  let mut arr = input(a, dtype)?;
  if !matches(&arr)? {
    arr = arr.copy(order).map_err(error)?;
  }
  NdArray::from(arr).into_py_any(a.py())
}

#[pyfunction]
#[pyo3(signature=(object,dtype=None,*,copy=Some(true),order="K"))]
fn array(
  object: &Bound<'_, PyAny>,
  dtype: Option<&Bound<'_, PyAny>>,
  copy: Option<bool>,
  order: &str,
) -> PyResult<Py<PyAny>> {
  asarray(object, dtype, Some(order), copy)
}

#[pyfunction]
#[pyo3(signature=(start=None,stop=None,step=1,dtype=None))]
fn arange(
  start: Option<i32>,
  stop: Option<i32>,
  step: i32,
  dtype: Option<&Bound<'_, PyAny>>,
) -> PyResult<NdArray> {
  let (start, stop) = match (start, stop) {
    (None, None) => return Err(PyTypeError::new_err("arange requires a stop value")),
    (Some(n), None) => (0, n),
    (start, Some(stop)) => (start.unwrap_or(0), stop),
  };
  Array::arange(start, stop, step, dtype_or(dtype, DType::I64)?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(x,xp,fp,left=None,right=None))]
fn interp(
  x: &Bound<'_, PyAny>,
  xp: &Bound<'_, PyAny>,
  fp: &Bound<'_, PyAny>,
  left: Option<f64>,
  right: Option<f64>,
) -> PyResult<Py<PyAny>> {
  let values = input(x, None)?;
  let result = values
    .interp(&input(xp, None)?, &input(fp, None)?, left, right)
    .map_err(error)?;
  NdArray::result(x.py(), result)
}

#[pyfunction]
#[pyo3(signature=(start,stop,num=50,endpoint=true,*,dtype=None))]
fn linspace(
  start: f64,
  stop: f64,
  num: i32,
  endpoint: bool,
  dtype: Option<&Bound<'_, PyAny>>,
) -> PyResult<NdArray> {
  Array::linspace(start, stop, num, endpoint, dtype_or(dtype, DType::F64)?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(n,m=None,k=0,dtype=None))]
fn eye(n: i32, m: Option<i32>, k: i32, dtype: Option<&Bound<'_, PyAny>>) -> PyResult<NdArray> {
  Array::eye(n, m.unwrap_or(n), k, dtype_or(dtype, DType::F64)?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(shape,fill_value,dtype=None))]
fn full(
  shape: &Bound<'_, PyAny>,
  fill_value: &Bound<'_, PyAny>,
  dtype: Option<&Bound<'_, PyAny>>,
) -> PyResult<NdArray> {
  let n = number(fill_value)?;
  Array::full(&dims(shape)?, n, dtype_or(dtype, n.dtype())?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(shape,dtype=None))]
fn zeros(shape: &Bound<'_, PyAny>, dtype: Option<&Bound<'_, PyAny>>) -> PyResult<NdArray> {
  Array::full(&dims(shape)?, Number::Int(0), dtype_or(dtype, DType::F64)?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(shape,dtype=None))]
fn ones(shape: &Bound<'_, PyAny>, dtype: Option<&Bound<'_, PyAny>>) -> PyResult<NdArray> {
  Array::full(&dims(shape)?, Number::Int(1), dtype_or(dtype, DType::F64)?)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
fn shares_memory(a: &NdArray, b: &NdArray) -> bool {
  a.array.shares_memory(&b.array)
}

#[pyfunction]
#[pyo3(signature=(a,shape,order="C",*,copy=None))]
fn reshape(
  a: &Bound<'_, PyAny>,
  shape: &Bound<'_, PyAny>,
  order: &str,
  copy: Option<bool>,
) -> PyResult<Py<PyAny>> {
  let a = asarray(a, None, None, None)?;
  let kw = pyo3::types::PyDict::new(shape.py());
  kw.set_item("order", order)?;
  kw.set_item("copy", copy)?;
  Ok(
    a.bind(shape.py())
      .call_method("reshape", (shape,), Some(&kw))?
      .unbind(),
  )
}

#[pyfunction]
#[pyo3(signature=(a,axes=None))]
fn transpose(a: &Bound<'_, PyAny>, axes: Option<&Bound<'_, PyAny>>) -> PyResult<Py<PyAny>> {
  asarray(a, None, None, None)?.call_method1(a.py(), "transpose", (axes,))
}

#[pyfunction]
#[pyo3(signature=(a,order="C"))]
fn ravel(a: &Bound<'_, PyAny>, order: &str) -> PyResult<Py<PyAny>> {
  asarray(a, None, None, None)?.call_method1(a.py(), "ravel", (order,))
}

fn join(arrays: &Bound<'_, PyAny>, mode: Join, axis: Option<i32>) -> PyResult<NdArray> {
  let values = arrays
    .try_iter()?
    .map(|x| input(&x?, None))
    .collect::<PyResult<Vec<_>>>()?;
  Array::join(&values.iter().collect::<Vec<_>>(), mode, axis)
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(arrays,axis=0))]
fn stack(arrays: &Bound<'_, PyAny>, axis: i32) -> PyResult<NdArray> {
  join(arrays, Join::Stack, Some(axis))
}

#[pyfunction]
#[pyo3(signature=(arrays,axis=Some(0)))]
fn concatenate(arrays: &Bound<'_, PyAny>, axis: Option<i32>) -> PyResult<NdArray> {
  join(arrays, Join::Concatenate, axis)
}

#[pyfunction]
fn column_stack(tup: &Bound<'_, PyAny>) -> PyResult<NdArray> {
  join(tup, Join::Columns, Some(1))
}

#[pyfunction]
fn dot(a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
  let x = input(a, None)?;
  let y = input(b, None)?;
  let out = if x.ndim() == 0 || y.ndim() == 0 {
    x.binary(&y, Binary::Multiply)
  } else {
    a.py().detach(|| x.product(&y))
  };
  NdArray::result(a.py(), out.map_err(error)?)
}

#[pyfunction]
fn matmul(a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
  let x = input(a, None)?;
  let y = input(b, None)?;
  NdArray::result(a.py(), a.py().detach(|| x.product(&y)).map_err(error)?)
}

#[pyfunction]
fn solve(a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<NdArray> {
  let x = input(a, None)?;
  let y = input(b, None)?;
  a.py()
    .detach(|| goo_science::solve(&x, &y))
    .map(NdArray::from)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(a,b,rcond=None))]
fn lstsq(
  a: &Bound<'_, PyAny>,
  b: &Bound<'_, PyAny>,
  rcond: Option<f64>,
) -> PyResult<(NdArray, NdArray, usize, NdArray)> {
  let x = input(a, None)?;
  let y = input(b, None)?;
  let fit = a
    .py()
    .detach(|| goo_science::lstsq(&x, &y, rcond))
    .map_err(error)?;
  Ok((
    fit.coefficients.into(),
    fit.residuals.into(),
    fit.rank,
    fit.singular.into(),
  ))
}

#[pyfunction]
#[pyo3(signature=(a,b,rtol=1e-5,atol=1e-8,equal_nan=false))]
fn allclose(
  a: &Bound<'_, PyAny>,
  b: &Bound<'_, PyAny>,
  rtol: f64,
  atol: f64,
  equal_nan: bool,
) -> PyResult<bool> {
  input(a, None)?
    .allclose(&input(b, None)?, rtol, atol, equal_nan)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(a1,a2,equal_nan=false))]
fn array_equal(a1: &Bound<'_, PyAny>, a2: &Bound<'_, PyAny>, equal_nan: bool) -> PyResult<bool> {
  let a = input(a1, None)?;
  let b = input(a2, None)?;
  Ok(a.shape() == b.shape() && a.allclose(&b, 0.0, 0.0, equal_nan).map_err(error)?)
}

#[pyfunction]
#[pyo3(signature=(actual,desired,rtol=1e-7,atol=0.0,equal_nan=true))]
fn assert_allclose(
  actual: &Bound<'_, PyAny>,
  desired: &Bound<'_, PyAny>,
  rtol: f64,
  atol: f64,
  equal_nan: bool,
) -> PyResult<()> {
  let a = input(actual, None)?;
  let b = input(desired, None)?;
  if (a.shape() == b.shape() || a.ndim() == 0 || b.ndim() == 0)
    && a.allclose(&b, rtol, atol, equal_nan).map_err(error)?
  {
    Ok(())
  } else {
    Err(PyAssertionError::new_err(format!(
      "arrays differ (rtol={rtol}, atol={atol}): {actual} and {desired}"
    )))
  }
}

#[pyfunction]
fn assert_array_equal(x: &Bound<'_, PyAny>, y: &Bound<'_, PyAny>) -> PyResult<()> {
  assert_allclose(x, y, 0.0, 0.0, true)
}

macro_rules! unary {
  ($name:ident,$op:ident) => {
    #[pyfunction]
    fn $name(x: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
      let out = crate::errstate::apply(
        x.py(),
        input(x, None)?.unary_with_status(Unary::$op),
        stringify!($name),
      )?;
      NdArray::result(x.py(), out)
    }
  };
}
macro_rules! binary {
  ($name:ident,$op:ident) => {
    #[pyfunction]
    #[pyo3(signature=(x1,x2,*,dtype=None))]
    fn $name(
      x1: &Bound<'_, PyAny>,
      x2: &Bound<'_, PyAny>,
      dtype: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
      let dtype = dtype.map(parse_dtype).transpose()?;
      let x = NdArray::from(input(x1, dtype)?);
      if dtype.is_some() {
        let y = input(x2, dtype)?;
        let out = crate::errstate::apply(
          x1.py(),
          x.array.binary_with_status(&y, Binary::$op),
          stringify!($name),
        )?;
        return NdArray::result(x1.py(), out);
      }
      NdArray::result(x1.py(), x.binary(x2, Binary::$op, false)?.array)
    }
  };
}
macro_rules! compare {
  ($name:ident, $op:ident) => {
    #[pyfunction]
    fn $name(x1: &Bound<'_, PyAny>, x2: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
      let a = input(x1, None)?;
      let b = input(x2, None)?;
      NdArray::result(
        x1.py(),
        a.binary(&b, Binary::Compare(Compare::$op)).map_err(error)?,
      )
    }
  };
}

macro_rules! reduction {
  ($name:ident,$op:ident) => {
    #[pyfunction]
    #[pyo3(signature=(a,axis=None))]
    fn $name(a: &Bound<'_, PyAny>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
      NdArray::result(
        a.py(),
        input(a, None)?
          .reduce(Reduction::$op, axis)
          .map_err(error)?,
      )
    }
  };
}

unary!(abs, Abs);
unary!(negative, Negate);
unary!(square, Square);
unary!(sqrt, Sqrt);
unary!(exp, Exp);
unary!(log, Log);
unary!(sin, Sin);
unary!(cos, Cos);
unary!(tanh, Tanh);
unary!(isfinite, IsFinite);
unary!(isnan, IsNan);
unary!(isinf, IsInf);
unary!(logical_not, LogicalNot);
compare!(equal, Eq);
compare!(not_equal, Ne);
compare!(less, Lt);
compare!(less_equal, Le);
compare!(greater, Gt);
compare!(greater_equal, Ge);
compare!(logical_and, And);
compare!(logical_or, Or);
compare!(logical_xor, Xor);
binary!(add, Add);
binary!(subtract, Subtract);
binary!(multiply, Multiply);
binary!(divide, Divide);
binary!(hypot, Hypot);
reduction!(sum, Sum);
reduction!(mean, Mean);
reduction!(min, Min);
reduction!(max, Max);
reduction!(any, Any);
reduction!(all, All);

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
  module.add("nan", f64::NAN)?;
  module.add("inf", f64::INFINITY)?;
  module.add("pi", std::f64::consts::PI)?;
  macro_rules! register_functions {
    ($m:ident, $($fn:ident),+) => { $($m.add_function(wrap_pyfunction!($fn,&$m)?)?;)+ };
  }
  let m = module.clone();
  register_functions!(
    m,
    array,
    asarray,
    arange,
    linspace,
    interp,
    eye,
    full,
    zeros,
    ones,
    shares_memory,
    reshape,
    ravel,
    transpose,
    stack,
    concatenate,
    column_stack,
    dot,
    matmul,
    abs,
    negative,
    square,
    sqrt,
    exp,
    log,
    sin,
    cos,
    tanh,
    isfinite,
    isinf,
    isnan,
    logical_not,
    equal,
    not_equal,
    less,
    less_equal,
    greater,
    greater_equal,
    logical_and,
    logical_or,
    logical_xor,
    any,
    all,
    add,
    subtract,
    multiply,
    divide,
    hypot,
    sum,
    mean,
    min,
    max,
    allclose,
    array_equal
  );
  let linalg = submodule(module, "linalg")?;
  linalg.add("LinAlgError", module.py().get_type::<LinAlgError>())?;
  register_functions!(linalg, solve, lstsq);
  let testing = submodule(module, "testing")?;
  register_functions!(testing, assert_array_equal, assert_allclose);
  Ok(())
}
