use crate::{error, number, scalar};
use goo_science::{Array, Binary, Compare, DType, Number, Reduction, Unary};
use pyo3::{
  IntoPyObjectExt,
  basic::CompareOp,
  exceptions::{PyIndexError, PyTypeError, PyValueError},
  prelude::*,
  types::{PyBool, PyEllipsis, PyFloat, PyInt, PyList, PySlice, PyTuple, PyType},
};
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
};

#[pyclass(name = "dtype", module = "numpy", frozen)]
pub(crate) struct Dtype(pub DType);

pub(crate) fn parse_dtype(value: &Bound<'_, PyAny>) -> PyResult<DType> {
  if let Ok(d) = value.cast::<Dtype>() {
    Ok(d.get().0)
  } else if value.is(value.py().get_type::<PyBool>()) {
    Ok(DType::Bool)
  } else if value.is(value.py().get_type::<PyInt>()) {
    Ok(DType::I64)
  } else if value.is(value.py().get_type::<PyFloat>()) {
    Ok(DType::F64)
  } else {
    DType::parse(&value.extract::<String>()?).map_err(error)
  }
}

#[pymethods]
impl Dtype {
  #[new]
  fn new(dtype: &Bound<'_, PyAny>) -> PyResult<Self> {
    parse_dtype(dtype).map(Self)
  }

  #[getter]
  fn name(&self) -> &'static str {
    self.0.name()
  }

  #[getter]
  fn itemsize(&self) -> usize {
    self.0.itemsize()
  }

  #[getter]
  fn kind(&self) -> &'static str {
    match self.0 {
      DType::Bool => "b",
      DType::U8 | DType::U32 | DType::U64 => "u",
      DType::I32 | DType::I64 => "i",
      _ => "f",
    }
  }

  fn __str__(&self) -> &'static str {
    self.name()
  }
  fn __repr__(&self) -> String {
    format!("dtype('{}')", self.name())
  }

  fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
    parse_dtype(other).is_ok_and(|d| d == self.0)
  }

  fn __call__(&self, x: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let a = Array::full(&[], number(x)?, self.0).map_err(error)?;
    scalar(x.py(), a.get(&[]).map_err(error)?)
  }
}

#[pyclass(name = "flagsobj", module = "numpy", frozen)]
struct Flags {
  array: Array,
  writable: Arc<AtomicBool>,
  may_write: bool,
}

#[pymethods]
impl Flags {
  #[getter]
  fn writeable(&self) -> bool {
    self.writable.load(Ordering::Relaxed)
  }

  #[setter]
  fn set_writeable(&self, value: bool) -> PyResult<()> {
    if value && !self.may_write {
      return Err(PyValueError::new_err("cannot make this view writeable"));
    }
    self.writable.store(value, Ordering::Relaxed);
    Ok(())
  }

  #[getter]
  fn c_contiguous(&self) -> bool {
    self.array.contiguous(false)
  }
  #[getter]
  fn f_contiguous(&self) -> bool {
    self.array.contiguous(true)
  }
}

#[pyclass(name = "ndarray", module = "numpy", frozen, subclass)]
pub(crate) struct NdArray {
  pub array: Array,
  writable: Arc<AtomicBool>,
  may_write: bool,
}

impl From<Array> for NdArray {
  fn from(array: Array) -> Self {
    let may_write = array.writable();
    Self {
      array,
      writable: Arc::new(AtomicBool::new(may_write)),
      may_write,
    }
  }
}

impl NdArray {
  pub(crate) fn view_of(&self, array: Array) -> Self {
    let mut view = Self::from(array);
    if self.array.shares_storage(&view.array) && !self.writable.load(Ordering::Relaxed) {
      view.may_write = false;
      view.writable.store(false, Ordering::Relaxed);
    }
    view
  }

  fn require_writable(&self) -> PyResult<()> {
    if self.writable.load(Ordering::Relaxed) {
      Ok(())
    } else {
      Err(PyValueError::new_err("assignment destination is read-only"))
    }
  }

  pub fn result(py: Python<'_>, array: Array) -> PyResult<Py<PyAny>> {
    if array.ndim() == 0 {
      scalar(py, array.get(&[]).map_err(error)?)
    } else {
      Self::from(array).into_py_any(py)
    }
  }

  fn mask(key: &Bound<'_, PyAny>) -> PyResult<Option<Array>> {
    if let Ok(keys) = key.cast::<PyTuple>()
      && keys.len() == 1
    {
      return Self::mask(&keys.get_item(0)?);
    }
    if key.is_instance_of::<PyBool>()
      || key.is_instance_of::<PyList>()
      || key.is_instance_of::<Self>()
    {
      let mask = input(key, None)?;
      if mask.dtype() != DType::Bool {
        return Err(PyIndexError::new_err(
          "only boolean index arrays are supported",
        ));
      }
      return Ok(Some(mask));
    }
    Ok(None)
  }

  fn select(&self, key: &Bound<'_, PyAny>) -> PyResult<(Array, bool)> {
    let mut view = self.array.clone();
    let keys = if let Ok(k) = key.cast::<PyTuple>() {
      k.iter().collect::<Vec<_>>()
    } else {
      vec![key.clone()]
    };
    let mut axis = 0;
    let consumed = keys
      .iter()
      .filter(|k| !k.is_none() && !k.is_instance_of::<PyEllipsis>())
      .count();
    let spare = view
      .ndim()
      .checked_sub(consumed)
      .ok_or_else(|| PyIndexError::new_err("too many indices for array"))?;
    let mut ellipsis = false;
    for k in keys {
      if k.is_none() {
        view = view.new_axis(axis as usize).map_err(error)?;
        axis += 1;
      } else if k.is_instance_of::<PyEllipsis>() {
        if ellipsis {
          return Err(PyIndexError::new_err("only one ellipsis is allowed"));
        }
        ellipsis = true;
        axis += spare as i32;
      } else if k.is_instance_of::<PySlice>() {
        let start = k.getattr("start")?.extract()?;
        let stop = k.getattr("stop")?.extract()?;
        let step = k.getattr("step")?.extract::<Option<i32>>()?.unwrap_or(1);
        view = view.slice(axis, start, stop, step).map_err(error)?;
        axis += 1;
      } else {
        if k.is_instance_of::<PyBool>() {
          return Err(PyIndexError::new_err(
            "boolean and basic indices cannot be combined",
          ));
        }
        let index = k
          .extract()
          .map_err(|_| PyIndexError::new_err("expected an integer or slice"))?;
        view = view.select(axis, index).map_err(error)?;
      }
    }
    Ok((view, ellipsis))
  }

  fn combine(&self, other: &Bound<'_, PyAny>, op: Compare) -> PyResult<Self> {
    let b = input(other, None)?;
    if self.array.dtype() != DType::Bool || b.dtype() != DType::Bool {
      return Err(PyTypeError::new_err("expected boolean masks"));
    }
    self
      .array
      .binary(&b, Binary::Compare(op))
      .map(Self::from)
      .map_err(error)
  }

  pub(crate) fn binary(
    &self,
    other: &Bound<'_, PyAny>,
    op: Binary,
    reverse: bool,
  ) -> PyResult<Self> {
    let name = match op {
      Binary::Add => "add",
      Binary::Subtract => "subtract",
      Binary::Multiply => "multiply",
      Binary::Divide => "divide",
      Binary::Hypot => "hypot",
      Binary::Compare(_) => "comparison",
    };
    if let Ok(n) = number(other) {
      return crate::errstate::apply(
        other.py(),
        self.array.scalar_with_status(n, op, reverse),
        name,
      )
      .map(Self::from);
    }
    let b = input(other, None)?;
    let (x, y) = if reverse {
      (&b, &self.array)
    } else {
      (&self.array, &b)
    };
    crate::errstate::apply(other.py(), x.binary_with_status(y, op), name).map(Self::from)
  }

  fn reduce(&self, py: Python<'_>, op: Reduction, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    Self::result(py, self.array.reduce(op, axis).map_err(error)?)
  }
}

pub(crate) fn dims(shape: &Bound<'_, PyAny>) -> PyResult<Vec<i32>> {
  if shape.is_instance_of::<PyInt>() {
    Ok(vec![shape.extract()?])
  } else {
    shape.extract()
  }
}

fn flatten(data: &Bound<'_, PyAny>, out: &mut Vec<Number>, depth: usize) -> PyResult<Vec<usize>> {
  if depth > 64 {
    return Err(PyValueError::new_err("too many dimensions"));
  }
  if let Ok(a) = data.cast::<NdArray>() {
    out.extend(a.get().array.numbers());
    return Ok(a.get().array.shape().to_vec());
  }
  if !data.is_instance_of::<PyList>() && !data.is_instance_of::<PyTuple>() {
    out.push(number(data)?);
    return Ok(vec![]);
  }
  let mut inner = None;
  for value in data.try_iter()? {
    let shape = flatten(&value?, out, depth + 1)?;
    if inner.as_ref().is_some_and(|dims| dims != &shape) {
      return Err(PyValueError::new_err(
        "ragged nested sequences require an object array",
      ));
    }
    inner = Some(shape);
  }
  let mut shape = vec![data.len()?];
  shape.extend(inner.unwrap_or_default());
  Ok(shape)
}

pub(crate) fn input(data: &Bound<'_, PyAny>, dtype: Option<DType>) -> PyResult<Array> {
  if let Ok(a) = data.cast::<NdArray>() {
    let array = &a.get().array;
    return array
      .astype(dtype.unwrap_or(array.dtype()), false)
      .map_err(error);
  }
  let mut numbers = Vec::new();
  let shape = flatten(data, &mut numbers, 0)?;
  Array::from_input(shape, dtype, numbers).map_err(error)
}

fn list(py: Python<'_>, array: &Array) -> PyResult<Py<PyAny>> {
  if array.ndim() == 0 {
    return scalar(py, array.get(&[]).map_err(error)?);
  }
  let result = PyList::empty(py);
  if array.ndim() == 1 {
    for n in array.numbers() {
      result.append(scalar(py, n)?)?;
    }
  } else {
    for i in 0..array.shape()[0] {
      result.append(list(py, &array.row(i as i32).map_err(error)?)?)?;
    }
  }
  Ok(result.into_any().unbind())
}

#[pymethods]
impl NdArray {
  #[new]
  #[pyo3(signature=(shape,dtype=None))]
  fn new(shape: &Bound<'_, PyAny>, dtype: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
    if let Ok(base) = shape.cast::<Self>() {
      let a = base.get();
      return Ok(a.view_of(a.array.clone()));
    }
    let dtype = dtype.map(parse_dtype).transpose()?.unwrap_or(DType::F64);
    Array::full(&dims(shape)?, Number::Int(0), dtype)
      .map(Self::from)
      .map_err(error)
  }

  #[getter]
  fn shape<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(py, self.array.shape())
  }

  #[getter]
  fn strides<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(py, self.array.byte_strides().map_err(error)?)
  }

  #[getter]
  fn ndim(&self) -> usize {
    self.array.ndim()
  }
  #[getter]
  fn size(&self) -> usize {
    self.array.size()
  }
  #[getter]
  fn dtype(&self) -> Dtype {
    Dtype(self.array.dtype())
  }
  #[getter]
  fn itemsize(&self) -> usize {
    self.array.dtype().itemsize()
  }
  #[getter]
  fn nbytes(&self) -> usize {
    self.itemsize() * self.size()
  }
  #[getter(T)]
  fn transposed(&self) -> Self {
    self.view_of(self.array.transpose())
  }
  #[getter]
  fn flags(&self) -> Flags {
    Flags {
      array: self.array.clone(),
      writable: self.writable.clone(),
      may_write: self.may_write,
    }
  }

  fn __len__(&self) -> PyResult<usize> {
    self
      .array
      .shape()
      .first()
      .copied()
      .ok_or_else(|| PyTypeError::new_err("len() of unsized object"))
  }

  fn __getitem__(&self, key: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    if let Some(mask) = Self::mask(key)? {
      return Self::from(self.array.masked(&mask).map_err(error)?).into_py_any(key.py());
    }
    let (view, ellipsis) = self.select(key)?;
    if view.ndim() == 0 && !ellipsis {
      scalar(key.py(), view.get(&[]).map_err(error)?)
    } else {
      self.view_of(view).into_py_any(key.py())
    }
  }

  fn __setitem__(&self, key: &Bound<'_, PyAny>, value: &Bound<'_, PyAny>) -> PyResult<()> {
    self.require_writable()?;
    if let Some(mask) = Self::mask(key)? {
      if let Ok(n) = number(value) {
        return self.array.fill_masked(&mask, n).map_err(error);
      }
      return self
        .array
        .assign_masked(&mask, &input(value, None)?)
        .map_err(error);
    }
    let (dst, _) = self.select(key)?;
    if let Ok(n) = number(value) {
      dst.fill(n).map_err(error)
    } else {
      dst.assign(&input(value, None)?).map_err(error)
    }
  }

  fn fill(&self, value: &Bound<'_, PyAny>) -> PyResult<()> {
    self.require_writable()?;
    self.array.fill(number(value)?).map_err(error)
  }

  #[pyo3(signature=(order="C"))]
  fn copy(&self, order: &str) -> PyResult<Self> {
    self.array.copy(order).map(Self::from).map_err(error)
  }

  #[pyo3(signature=(dtype=None))]
  fn view(slf: &Bound<'_, Self>, dtype: Option<&Bound<'_, PyAny>>) -> PyResult<Py<PyAny>> {
    if let Some(class) = dtype {
      if let Ok(ty) = class.cast::<PyType>()
        && ty.is_subclass_of::<Self>()?
      {
        return Ok(ty.call1((slf,))?.unbind());
      }
      if parse_dtype(class)? != slf.get().array.dtype() {
        return Err(pyo3::exceptions::PyNotImplementedError::new_err(
          "reinterpreting bytes is unsupported",
        ));
      }
    }
    slf
      .get()
      .view_of(slf.get().array.clone())
      .into_py_any(slf.py())
  }

  #[pyo3(signature=(dtype, *, copy=true))]
  fn astype(slf: &Bound<'_, Self>, dtype: &Bound<'_, PyAny>, copy: bool) -> PyResult<Py<PyAny>> {
    let dtype = parse_dtype(dtype)?;
    if !copy && dtype == slf.get().array.dtype() {
      return Ok(slf.clone().into_any().unbind());
    }
    let array = slf.get().array.astype(dtype, true).map_err(error)?;
    Self::from(array).into_py_any(slf.py())
  }

  #[pyo3(signature=(*shape, order="C", copy=None))]
  fn reshape(&self, shape: &Bound<'_, PyTuple>, order: &str, copy: Option<bool>) -> PyResult<Self> {
    if shape.is_empty() {
      return Err(PyTypeError::new_err("reshape requires a shape"));
    }
    let dims = if shape.len() == 1 {
      dims(&shape.get_item(0)?)?
    } else {
      shape.extract()?
    };
    let out = self.array.reshape(&dims, order).map_err(error)?;
    match copy {
      Some(false) if !out.shares_storage(&self.array) => {
        Err(PyValueError::new_err("reshape requires a copy"))
      }
      Some(true) if out.shares_storage(&self.array) => out.copy("K").map(Self::from).map_err(error),
      _ => Ok(self.view_of(out)),
    }
  }

  #[pyo3(signature=(*axes))]
  fn transpose(&self, axes: &Bound<'_, PyTuple>) -> PyResult<Self> {
    if axes.is_empty() || (axes.len() == 1 && axes.get_item(0)?.is_none()) {
      return Ok(self.transposed());
    }
    let axes = if axes.len() == 1 {
      dims(&axes.get_item(0)?)?
    } else {
      axes.extract()?
    };
    Ok(self.view_of(self.array.permute(&axes).map_err(error)?))
  }

  #[pyo3(signature=(order="C"))]
  fn ravel(&self, order: &str) -> PyResult<Self> {
    Ok(self.view_of(self.array.ravel(order).map_err(error)?))
  }

  #[pyo3(signature=(order="C"))]
  fn flatten(&self, order: &str) -> PyResult<Self> {
    let flat = self.ravel(order)?;
    if flat.array.shares_storage(&self.array) {
      flat.copy("C")
    } else {
      Ok(flat)
    }
  }

  fn tolist(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
    list(py, &self.array)
  }

  fn item(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
    if self.size() != 1 {
      return Err(PyValueError::new_err(
        "only a size-one array can be converted to a scalar",
      ));
    }
    scalar(py, self.array.numbers()[0])
  }

  fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
    Ok(format!(
      "array({}, dtype={})",
      self.tolist(py)?.bind(py).repr()?,
      self.dtype().name()
    ))
  }

  fn __bool__(&self) -> PyResult<bool> {
    if self.size() != 1 {
      return Err(PyValueError::new_err(
        "ambiguous array truth value, use any() or all()",
      ));
    }
    Ok(self.array.numbers()[0].truth())
  }
  fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<Py<PyAny>> {
    let op = match op {
      CompareOp::Eq => Compare::Eq,
      CompareOp::Ne => Compare::Ne,
      CompareOp::Gt => Compare::Gt,
      CompareOp::Ge => Compare::Ge,
      CompareOp::Lt => Compare::Lt,
      CompareOp::Le => Compare::Le,
    };
    Self::result(
      other.py(),
      self.binary(other, Binary::Compare(op), false)?.array,
    )
  }
  fn __and__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.combine(other, Compare::And)
  }
  fn __or__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.combine(other, Compare::Or)
  }
  fn __xor__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.combine(other, Compare::Xor)
  }
  fn __invert__(&self) -> PyResult<Self> {
    if self.array.dtype() != DType::Bool {
      return Err(PyTypeError::new_err("expected a boolean mask"));
    }
    self
      .array
      .unary(Unary::LogicalNot)
      .map(Self::from)
      .map_err(error)
  }
  fn __neg__(&self) -> PyResult<Self> {
    self
      .array
      .unary(Unary::Negate)
      .map(Self::from)
      .map_err(error)
  }
  fn __abs__(&self) -> PyResult<Self> {
    self.array.unary(Unary::Abs).map(Self::from).map_err(error)
  }
  fn __add__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Add, false)
  }
  fn __radd__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Add, true)
  }
  fn __sub__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Subtract, false)
  }
  fn __rsub__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Subtract, true)
  }
  fn __mul__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Multiply, false)
  }
  fn __rmul__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Multiply, true)
  }
  fn __truediv__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Divide, false)
  }
  fn __rtruediv__(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.binary(other, Binary::Divide, true)
  }
  fn __matmul__(&self, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    self.dot(other)
  }
  fn dot(&self, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let b = input(other, None)?;
    Self::result(other.py(), self.array.product(&b).map_err(error)?)
  }
  #[pyo3(signature=(axis=None))]
  fn any(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::Any, axis)
  }
  #[pyo3(signature=(axis=None))]
  fn all(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::All, axis)
  }
  #[pyo3(signature=(axis=None))]
  fn sum(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::Sum, axis)
  }
  #[pyo3(signature=(axis=None))]
  fn mean(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::Mean, axis)
  }
  #[pyo3(signature=(axis=None))]
  fn min(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::Min, axis)
  }
  #[pyo3(signature=(axis=None))]
  fn max(&self, py: Python<'_>, axis: Option<i32>) -> PyResult<Py<PyAny>> {
    self.reduce(py, Reduction::Max, axis)
  }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
  m.add_class::<NdArray>()?;
  m.add_class::<Dtype>()?;
  m.add("integer", m.py().get_type::<PyInt>())?;
  m.add("floating", m.py().get_type::<PyFloat>())?;
  m.add("newaxis", m.py().None())?;
  m.add("bool_", Dtype(DType::Bool))?;
  for dtype in [
    DType::Bool,
    DType::U8,
    DType::U32,
    DType::U64,
    DType::I32,
    DType::I64,
    DType::F32,
    DType::F64,
  ] {
    m.add(dtype.name(), Dtype(dtype))?;
  }
  Ok(())
}
