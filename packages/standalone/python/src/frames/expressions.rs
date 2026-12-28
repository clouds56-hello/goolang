use super::{Series, error, number};
use goo_science::Expression;
use pyo3::{
  basic::CompareOp,
  exceptions::PyTypeError,
  prelude::*,
  types::{PyBool, PyList, PyString, PyTuple},
};

#[pyclass(module = "polars", frozen)]
pub(super) struct Expr(pub Expression);

fn operand(value: &Bound<'_, PyAny>) -> PyResult<Expression> {
  if let Ok(e) = value.cast::<Expr>() {
    Ok(e.get().0.clone())
  } else if let Ok(s) = value.cast::<Series>() {
    Ok(Expression::from_series(&s.get().0))
  } else if value.is_instance_of::<PyString>() {
    Ok(Expression::text(value.extract()?))
  } else if value.is_instance_of::<PyBool>() {
    Ok(Expression::boolean(value.extract()?))
  } else {
    Ok(Expression::number(number(value)?))
  }
}

pub(super) fn names(value: &Bound<'_, PyAny>) -> PyResult<Vec<String>> {
  if value.is_instance_of::<PyString>() {
    Ok(vec![value.extract()?])
  } else {
    value.extract()
  }
}

// A string in a projection selects a column. A string compared to a
// column is a literal. A list or several arguments are equivalent.
pub(super) fn expressions(args: &Bound<'_, PyTuple>) -> PyResult<Vec<Expression>> {
  let mut out = Vec::new();
  let add = |item: Bound<'_, PyAny>| {
    if item.is_instance_of::<PyString>() {
      Ok(Expression::column(item.extract()?))
    } else {
      operand(&item)
    }
  };
  for arg in args {
    if arg.is_instance_of::<PyList>() || arg.is_instance_of::<PyTuple>() {
      for v in arg.try_iter()? {
        out.push(add(v?)?);
      }
    } else {
      out.push(add(arg)?);
    }
  }
  Ok(out)
}

#[pyfunction]
#[pyo3(signature=(name,*more_names))]
fn col(name: &Bound<'_, PyAny>, more_names: &Bound<'_, PyTuple>) -> PyResult<Expr> {
  let mut names = names(name)?;
  names.extend(more_names.extract::<Vec<String>>()?);
  Ok(Expr(if names.len() == 1 {
    Expression::column(&names[0])
  } else {
    Expression::columns(&names)
  }))
}
#[pyfunction]
fn lit(value: &Bound<'_, PyAny>) -> PyResult<Expr> {
  operand(value).map(Expr)
}
#[pyfunction]
fn len() -> Expr {
  Expr(Expression::count())
}

impl Expr {
  fn binary(&self, op: &str, b: &Bound<'_, PyAny>, reverse: bool) -> PyResult<Self> {
    let other = operand(b)?;
    let (x, y) = if reverse {
      (&other, &self.0)
    } else {
      (&self.0, &other)
    };
    x.binary(op, y).map(Self).map_err(error)
  }
}

#[pymethods]
impl Expr {
  #[pyo3(signature=(function,return_dtype,*,is_elementwise=false))]
  fn map_batches(
    &self,
    function: &Bound<'_, PyAny>,
    return_dtype: &Bound<'_, PyAny>,
    is_elementwise: bool,
  ) -> PyResult<Self> {
    if !function.is_callable() {
      return Err(PyTypeError::new_err("expected a callable"));
    }
    let function = function.clone().unbind();
    let dtype = super::dtype_name(return_dtype)?;
    let expr = self
      .0
      .map_batches(dtype, is_elementwise, move |batch| {
        Python::attach(|py| {
          let value = function.bind(py).call1((Series(batch),))?;
          Ok::<_, PyErr>(value.cast::<Series>()?.get().0.clone())
        })
      })
      .map_err(error)?;
    Ok(Self(expr))
  }

  fn cast(&self, dtype: &Bound<'_, PyAny>) -> PyResult<Self> {
    self
      .0
      .cast(super::dtype_name(dtype)?)
      .map(Self)
      .map_err(error)
  }
  fn alias(&self, name: &str) -> Self {
    Self(self.0.alias(name))
  }
  fn __bool__(&self) -> PyResult<bool> {
    Err(PyTypeError::new_err(
      "the truth value of a Polars expression is ambiguous",
    ))
  }
  fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<Self> {
    self.binary(
      match op {
        CompareOp::Eq => "eq",
        CompareOp::Ne => "ne",
        CompareOp::Gt => "gt",
        CompareOp::Ge => "ge",
        CompareOp::Lt => "lt",
        CompareOp::Le => "le",
      },
      other,
      false,
    )
  }
  fn is_finite(&self) -> PyResult<Self> {
    self.0.unary("is_finite").map(Self).map_err(error)
  }
  fn is_null(&self) -> PyResult<Self> {
    self.0.unary("is_null").map(Self).map_err(error)
  }
  fn is_not_null(&self) -> PyResult<Self> {
    self.0.unary("is_not_null").map(Self).map_err(error)
  }
  fn is_infinite(&self) -> PyResult<Self> {
    self.0.unary("is_infinite").map(Self).map_err(error)
  }
  fn is_nan(&self) -> PyResult<Self> {
    self.0.unary("is_nan").map(Self).map_err(error)
  }
  fn sum(&self) -> PyResult<Self> {
    self.0.unary("sum").map(Self).map_err(error)
  }
  fn mean(&self) -> PyResult<Self> {
    self.0.unary("mean").map(Self).map_err(error)
  }
  fn median(&self) -> PyResult<Self> {
    self.0.unary("median").map(Self).map_err(error)
  }
  fn min(&self) -> PyResult<Self> {
    self.0.unary("min").map(Self).map_err(error)
  }
  fn max(&self) -> PyResult<Self> {
    self.0.unary("max").map(Self).map_err(error)
  }
  fn count(&self) -> PyResult<Self> {
    self.0.unary("count").map(Self).map_err(error)
  }
  fn __invert__(&self) -> PyResult<Self> {
    self.0.unary("not").map(Self).map_err(error)
  }
  fn __add__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("add", other, false)
  }
  fn __radd__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("add", other, true)
  }
  fn __sub__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("sub", other, false)
  }
  fn __rsub__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("sub", other, true)
  }
  fn __mul__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("mul", other, false)
  }
  fn __rmul__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("mul", other, true)
  }
  fn __truediv__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("div", other, false)
  }
  fn __rtruediv__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("div", other, true)
  }
  fn __and__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("and", other, false)
  }
  fn __rand__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("and", other, true)
  }
  fn __or__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("or", other, false)
  }
  fn __ror__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary("or", other, true)
  }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
  module.add_class::<Expr>()?;
  module.add_function(wrap_pyfunction!(col, module)?)?;
  module.add_function(wrap_pyfunction!(lit, module)?)?;
  module.add_function(wrap_pyfunction!(len, module)?)?;
  Ok(())
}
