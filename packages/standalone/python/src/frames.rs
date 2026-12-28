use crate::{ColumnNotFoundError, PolarsError, arrays::NdArray, error, number, scalar, submodule};
use goo_science::{Cell, Column, Expression, Frame, Plan};
use pyo3::{
  IntoPyObjectExt,
  exceptions::{PyAssertionError, PyValueError},
  prelude::*,
  types::{PyBool, PyDict, PyList, PySlice, PyString, PyTuple},
};
use std::path::PathBuf;

mod expressions;
use expressions::{Expr, expressions, names};

#[pyclass(name = "Series", module = "polars", frozen)]
struct Series(Column);

#[derive(PartialEq, Eq, Hash)]
#[pyclass(module = "polars", frozen, eq, hash)]
struct DataType(&'static str);

#[pymethods]
impl DataType {
  fn __repr__(&self) -> &'static str {
    self.0
  }
  fn is_integer(&self) -> bool {
    self.0.starts_with("Int") || self.0.starts_with("UInt")
  }
  fn is_float(&self) -> bool {
    self.0.starts_with("Float")
  }
  fn is_numeric(&self) -> bool {
    self.is_integer() || self.is_float()
  }
}

fn dtype_name<'a>(name: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
  if let Ok(ty) = name.cast::<DataType>() {
    Ok(ty.get().0)
  } else {
    name.extract()
  }
}

fn value(py: Python<'_>, item: Cell<'_>) -> PyResult<Py<PyAny>> {
  match item {
    Cell::Null => Ok(py.None()),
    Cell::Boolean(b) => b.into_py_any(py),
    Cell::Text(s) => s.into_py_any(py),
    Cell::Number(n) => scalar(py, n),
  }
}

fn column(name: &str, values: &[Bound<'_, PyAny>], dtype: Option<&str>) -> PyResult<Column> {
  let cells = values
    .iter()
    .map(|v| {
      if v.is_none() {
        Ok(Cell::Null)
      } else if v.is_instance_of::<PyString>() {
        Ok(Cell::Text(v.extract()?))
      } else if v.is_instance_of::<PyBool>() {
        Ok(Cell::Boolean(v.extract()?))
      } else {
        number(v).map(Cell::Number)
      }
    })
    .collect::<PyResult<Vec<_>>>()?;
  Column::from_cells(name, &cells, dtype).map_err(error)
}

fn from_values(
  name: &str,
  values: &Bound<'_, PyAny>,
  dtype: Option<&str>,
  nan_to_null: bool,
) -> PyResult<Column> {
  let source = if let Ok(s) = values.cast::<Series>() {
    s.get().0.renamed(name)
  } else if let Ok(a) = values.cast::<NdArray>() {
    Column::from_array_with_nulls(name, &a.get().array, nan_to_null).map_err(error)?
  } else {
    let values = values.try_iter()?.collect::<PyResult<Vec<_>>>()?;
    return column(name, &values, dtype);
  };
  match dtype {
    Some(ty) => source.cast(ty).map_err(error),
    None => Ok(source),
  }
}

#[pymethods]
impl Series {
  #[new]
  #[pyo3(signature=(name=None,values=None,*,dtype=None,nan_to_null=false))]
  fn new(
    name: Option<&Bound<'_, PyAny>>,
    values: Option<&Bound<'_, PyAny>>,
    dtype: Option<&Bound<'_, PyAny>>,
    nan_to_null: bool,
  ) -> PyResult<Self> {
    let dtype = dtype.map(dtype_name).transpose()?;
    let (name, values) = match (name, values) {
      (Some(n), None) if !n.is_instance_of::<PyString>() => ("", Some(n)),
      (Some(n), values) => (n.extract::<&str>()?, values),
      (None, values) => ("", values),
    };
    match values {
      Some(v) => from_values(name, v, dtype, nan_to_null).map(Self),
      None => column(name, &[], dtype).map(Self),
    }
  }

  #[getter]
  fn name(&self) -> &str {
    self.0.name()
  }
  #[getter]
  fn dtype(&self) -> PyResult<DataType> {
    self.0.dtype().map(DataType).map_err(error)
  }
  fn cast(&self, dtype: &Bound<'_, PyAny>) -> PyResult<Self> {
    self.0.cast(dtype_name(dtype)?).map(Self).map_err(error)
  }
  fn __sub__(&self, other: &Self) -> PyResult<Self> {
    self.0.subtract(&other.0).map(Self).map_err(error)
  }
  fn __len__(&self) -> usize {
    self.0.len()
  }
  fn len(&self) -> usize {
    self.0.len()
  }
  fn null_count(&self) -> usize {
    self.0.null_count()
  }
  fn __getitem__(&self, py: Python<'_>, index: i32) -> PyResult<Py<PyAny>> {
    value(py, self.0.get(index).map_err(error)?)
  }

  fn to_list(&self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
    (0..self.0.len())
      .map(|i| self.__getitem__(py, i as i32))
      .collect()
  }

  #[pyo3(signature=(*,writable=false,allow_copy=true))]
  fn to_numpy(&self, writable: bool, allow_copy: bool) -> PyResult<NdArray> {
    self
      .0
      .to_numpy(writable, allow_copy)
      .map(NdArray::from)
      .map_err(error)
  }
}

#[pyclass(module = "polars", frozen)]
struct DataFrame(Frame);

fn columns(
  data: &Bound<'_, PyAny>,
  schema: Option<&[String]>,
  orient: Option<&str>,
) -> PyResult<Vec<Column>> {
  if let Ok(dict) = data.cast::<PyDict>() {
    return dict
      .iter()
      .map(|(key, values)| from_values(key.extract()?, &values, None, false))
      .collect();
  }
  let values = data.try_iter()?.collect::<PyResult<Vec<_>>>()?;
  if !values.is_empty() && values.iter().all(|v| v.is_instance_of::<Series>()) {
    return values
      .iter()
      .map(|v| Ok(v.cast::<Series>()?.get().0.clone()))
      .collect();
  }
  let rows = values
    .iter()
    .map(|row| row.try_iter()?.collect::<PyResult<Vec<_>>>())
    .collect::<PyResult<Vec<_>>>()?;
  let width = rows
    .first()
    .map_or_else(|| schema.map_or(0, <[String]>::len), Vec::len);
  if rows.iter().any(|row| row.len() != width) {
    return Err(PyValueError::new_err("unequal row widths"));
  }
  let by_row = match orient {
    None => {
      rows.is_empty()
        || schema
          .as_ref()
          .is_some_and(|s| s.len() == width && s.len() != rows.len())
    }
    Some("row") => true,
    Some("col") => false,
    Some(_) => return Err(PyValueError::new_err("orient must be row or col")),
  };
  let count = if by_row { width } else { rows.len() };
  (0..count)
    .map(|j| {
      let name = &format!("column_{j}");
      if by_row {
        let values = rows.iter().map(|row| row[j].clone()).collect::<Vec<_>>();
        column(name, &values, None)
      } else {
        column(name, &rows[j], None)
      }
    })
    .collect()
}

fn refs<T>(items: &[T]) -> Vec<&T> {
  items.iter().collect()
}

fn path(file: &std::path::Path) -> PyResult<&str> {
  file
    .to_str()
    .ok_or_else(|| PyValueError::new_err("expected a UTF-8 path"))
}

#[pymethods]
impl DataFrame {
  #[new]
  #[pyo3(signature=(data=None,schema=None,*,orient=None))]
  fn new(
    data: Option<&Bound<'_, PyAny>>,
    schema: Option<Vec<String>>,
    orient: Option<&str>,
  ) -> PyResult<Self> {
    if !matches!(orient, None | Some("row" | "col")) {
      return Err(PyValueError::new_err("orient must be row or col"));
    }
    let keyed = data.is_some_and(|d| d.is_instance_of::<PyDict>());
    let cols = match data {
      Some(data) => columns(data, schema.as_deref(), orient)?,
      None => Vec::new(),
    };
    let names = schema
      .as_ref()
      .map(|names| names.iter().map(String::as_str).collect::<Vec<_>>());
    Frame::with_schema(&refs(&cols), names.as_deref(), keyed)
      .map(Self)
      .map_err(error)
  }
  #[getter]
  fn shape(&self) -> (usize, usize) {
    self.0.shape()
  }
  #[getter]
  fn height(&self) -> usize {
    self.shape().0
  }
  #[getter]
  fn width(&self) -> usize {
    self.shape().1
  }
  #[getter]
  fn columns(&self) -> PyResult<Vec<&str>> {
    (0..self.width())
      .map(|i| self.0.name(i as i32).map_err(error))
      .collect()
  }
  #[getter]
  fn dtypes(&self) -> PyResult<Vec<DataType>> {
    self
      .columns()?
      .iter()
      .map(|name| self.get_column(name)?.dtype())
      .collect()
  }
  fn __len__(&self) -> usize {
    self.height()
  }
  fn is_empty(&self) -> bool {
    self.height() == 0
  }
  fn __getitem__(&self, key: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    if let Ok(slice) = key.cast::<PySlice>() {
      let indices = slice.indices(self.height() as isize)?;
      if indices.step != 1 {
        return Err(PyValueError::new_err("frame slicing requires step one"));
      }
      return Self(self.0.slice(indices.start as i32, indices.slicelength)).into_py_any(key.py());
    }
    self.get_column(key.extract()?)?.into_py_any(key.py())
  }
  fn clear(&self) -> Self {
    Self(self.0.clear())
  }
  #[pyo3(signature=(index,*,named=false))]
  fn row(&self, py: Python<'_>, index: i32, named: bool) -> PyResult<Py<PyAny>> {
    if i64::from(index) >= self.height() as i64 || i64::from(index) < -(self.height() as i64) {
      return Err(pyo3::exceptions::PyIndexError::new_err(
        "row index out of bounds",
      ));
    }
    Ok(
      Self(self.0.slice(index, 1))
        .rows(py, named)?
        .get_item(0)?
        .unbind(),
    )
  }
  #[pyo3(signature=(*,named=false))]
  fn iter_rows(&self, py: Python<'_>, named: bool) -> PyResult<Py<PyAny>> {
    Ok(self.rows(py, named)?.try_iter()?.into_any().unbind())
  }
  fn get_column(&self, name: &str) -> PyResult<Series> {
    self.0.column(name).map(Series).map_err(error)
  }
  fn lazy(&self) -> LazyFrame {
    LazyFrame(self.0.lazy())
  }

  #[pyo3(signature=(n=5))]
  fn head(&self, py: Python<'_>, n: i32) -> PyResult<Self> {
    self.lazy().head(n)?.collect(py, "auto")
  }
  #[pyo3(signature=(*exprs))]
  fn select(&self, py: Python<'_>, exprs: &Bound<'_, PyTuple>) -> PyResult<Self> {
    self.lazy().select(exprs)?.collect(py, "auto")
  }
  #[pyo3(signature=(*exprs))]
  fn with_columns(&self, py: Python<'_>, exprs: &Bound<'_, PyTuple>) -> PyResult<Self> {
    self.lazy().with_columns(exprs)?.collect(py, "auto")
  }
  #[pyo3(signature=(*predicates))]
  fn filter(&self, py: Python<'_>, predicates: &Bound<'_, PyTuple>) -> PyResult<Self> {
    self.lazy().filter(predicates)?.collect(py, "auto")
  }

  #[pyo3(signature=(by,*,descending=false))]
  fn sort(&self, py: Python<'_>, by: &Bound<'_, PyAny>, descending: bool) -> PyResult<Self> {
    self.lazy().sort(by, descending)?.collect(py, "auto")
  }

  #[pyo3(signature=(*by))]
  fn group_by(&self, by: &Bound<'_, PyTuple>) -> PyResult<GroupBy> {
    self.lazy().group_by(by).map(GroupBy)
  }
  #[pyo3(signature=(other,on,how="inner"))]
  fn join(&self, py: Python<'_>, other: &Self, on: &Bound<'_, PyAny>, how: &str) -> PyResult<Self> {
    self
      .lazy()
      .join(&other.lazy(), on, how)?
      .collect(py, "auto")
  }

  #[pyo3(signature=(other,*,null_equal=true))]
  fn equals(&self, other: &Self, null_equal: bool) -> bool {
    self.0.equals(&other.0, null_equal)
  }

  #[pyo3(signature=(*,order="fortran",writable=false,allow_copy=true))]
  fn to_numpy(&self, order: &str, writable: bool, allow_copy: bool) -> PyResult<NdArray> {
    self
      .0
      .to_numpy(order, writable, allow_copy)
      .map(NdArray::from)
      .map_err(error)
  }

  #[pyo3(signature=(*,as_series=true))]
  fn to_dict<'py>(&self, py: Python<'py>, as_series: bool) -> PyResult<Bound<'py, PyDict>> {
    let output = PyDict::new(py);
    for key in self.columns()? {
      let s = self.get_column(key)?;
      if as_series {
        output.set_item(key, s)?;
      } else {
        output.set_item(key, s.to_list(py)?)?;
      }
    }
    Ok(output)
  }

  #[pyo3(signature=(*,named=false))]
  fn rows<'py>(&self, py: Python<'py>, named: bool) -> PyResult<Bound<'py, PyList>> {
    let columns = self
      .columns()?
      .iter()
      .map(|name| self.get_column(name))
      .collect::<PyResult<Vec<_>>>()?;
    let output = PyList::empty(py);
    for i in 0..self.height() as i32 {
      if named {
        let row = PyDict::new(py);
        for s in &columns {
          row.set_item(s.name(), s.__getitem__(py, i)?)?;
        }
        output.append(row)?;
      } else {
        let row = columns
          .iter()
          .map(|s| s.__getitem__(py, i))
          .collect::<PyResult<Vec<_>>>()?;
        output.append(PyTuple::new(py, row)?)?;
      }
    }
    Ok(output)
  }

  fn write_parquet(&self, py: Python<'_>, file: PathBuf) -> PyResult<()> {
    let file = path(&file)?;
    py.detach(|| self.0.write_parquet(file)).map_err(error)
  }
}

#[pyclass(module = "polars", frozen)]
struct LazyFrame(Plan);

#[pymethods]
impl LazyFrame {
  #[new]
  #[pyo3(signature=(data=None,schema=None,*,orient=None))]
  fn new(
    data: Option<&Bound<'_, PyAny>>,
    schema: Option<Vec<String>>,
    orient: Option<&str>,
  ) -> PyResult<Self> {
    Ok(DataFrame::new(data, schema, orient)?.lazy())
  }
  #[pyo3(signature=(n=5))]
  fn head(&self, n: i32) -> PyResult<Self> {
    self.0.head(n).map(Self).map_err(error)
  }
  #[pyo3(signature=(*exprs))]
  fn select(&self, exprs: &Bound<'_, PyTuple>) -> PyResult<Self> {
    Ok(Self(self.0.select(&refs(&expressions(exprs)?))))
  }
  #[pyo3(signature=(*exprs))]
  fn with_columns(&self, exprs: &Bound<'_, PyTuple>) -> PyResult<Self> {
    Ok(Self(self.0.with_columns(&refs(&expressions(exprs)?))))
  }
  #[pyo3(signature=(*predicates))]
  fn filter(&self, predicates: &Bound<'_, PyTuple>) -> PyResult<Self> {
    let mut plan = self.0.clone();
    for p in predicates {
      plan = plan.filter(&p.cast::<Expr>()?.get().0);
    }
    Ok(Self(plan))
  }

  #[pyo3(signature=(by,*,descending=false))]
  fn sort(&self, by: &Bound<'_, PyAny>, descending: bool) -> PyResult<Self> {
    let names = names(by)?;
    Ok(Self(self.0.sort(
      &names.iter().map(String::as_str).collect::<Vec<_>>(),
      descending,
    )))
  }
  #[pyo3(signature=(*by))]
  fn group_by(&self, by: &Bound<'_, PyTuple>) -> PyResult<LazyGroupBy> {
    Ok(LazyGroupBy(self.0.clone(), expressions(by)?))
  }
  #[pyo3(signature=(other,on,how="inner"))]
  fn join(&self, other: &Self, on: &Bound<'_, PyAny>, how: &str) -> PyResult<Self> {
    let keys = names(on)?;
    self
      .0
      .join(
        &other.0,
        &keys.iter().map(String::as_str).collect::<Vec<_>>(),
        how,
      )
      .map(Self)
      .map_err(error)
  }
  #[pyo3(signature=(*,engine="auto"))]
  fn collect(&self, py: Python<'_>, engine: &str) -> PyResult<DataFrame> {
    py.detach(|| self.0.collect(engine))
      .map(DataFrame)
      .map_err(error)
  }
}

#[pyclass(module = "polars", frozen)]
struct LazyGroupBy(Plan, Vec<Expression>);
#[pymethods]
impl LazyGroupBy {
  #[pyo3(signature=(*exprs))]
  fn agg(&self, exprs: &Bound<'_, PyTuple>) -> PyResult<LazyFrame> {
    Ok(LazyFrame(
      self
        .0
        .aggregate(&refs(&self.1), &refs(&expressions(exprs)?)),
    ))
  }
}

#[pyclass(module = "polars", frozen)]
struct GroupBy(LazyGroupBy);
#[pymethods]
impl GroupBy {
  #[pyo3(signature=(*exprs))]
  fn agg(&self, py: Python<'_>, exprs: &Bound<'_, PyTuple>) -> PyResult<DataFrame> {
    self.0.agg(exprs)?.collect(py, "auto")
  }
}

#[pyfunction]
#[pyo3(signature=(items,*,rechunk=false))]
fn concat(items: &Bound<'_, PyAny>, rechunk: bool) -> PyResult<DataFrame> {
  let frames = items
    .try_iter()?
    .map(|item| Ok(item?.cast::<DataFrame>()?.get().0.clone()))
    .collect::<PyResult<Vec<_>>>()?;
  Frame::concat(&refs(&frames), rechunk)
    .map(DataFrame)
    .map_err(error)
}

#[pyfunction]
#[pyo3(signature=(lazy_frames, *, engine="auto"))]
fn collect_all(
  py: Python<'_>,
  lazy_frames: &Bound<'_, PyAny>,
  engine: &str,
) -> PyResult<Vec<DataFrame>> {
  lazy_frames
    .try_iter()?
    .map(|item| item?.cast::<LazyFrame>()?.get().collect(py, engine))
    .collect()
}

#[pyfunction]
fn scan_parquet(source: PathBuf) -> PyResult<LazyFrame> {
  Plan::scan_parquet(path(&source)?)
    .map(LazyFrame)
    .map_err(error)
}
#[pyfunction]
fn read_parquet(py: Python<'_>, source: PathBuf) -> PyResult<DataFrame> {
  scan_parquet(source)?.collect(py, "auto")
}
#[pyfunction]
fn assert_frame_equal(left: &DataFrame, right: &DataFrame) -> PyResult<()> {
  if left.dtypes()? != right.dtypes()? || !left.equals(right, true) {
    return Err(PyAssertionError::new_err(
      "data frame columns, dtypes or values differ",
    ));
  }
  Ok(())
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
  module.add_class::<Series>()?;
  module.add_class::<DataType>()?;
  module.add_function(wrap_pyfunction!(concat, module)?)?;
  module.add_function(wrap_pyfunction!(collect_all, module)?)?;
  module.add_class::<DataFrame>()?;
  module.add_class::<LazyFrame>()?;
  expressions::register(module)?;
  module.add_function(wrap_pyfunction!(scan_parquet, module)?)?;
  module.add_function(wrap_pyfunction!(read_parquet, module)?)?;
  for name in [
    "String", "Boolean", "Int32", "Int64", "Int128", "UInt8", "UInt32", "UInt64", "Float32",
    "Float64", "Null",
  ] {
    module.add(name, DataType(name))?;
  }
  let testing = submodule(module, "testing")?;
  testing.add_function(wrap_pyfunction!(assert_frame_equal, &testing)?)?;
  let exceptions = submodule(module, "exceptions")?;
  exceptions.add("PolarsError", module.py().get_type::<PolarsError>())?;
  exceptions.add(
    "ColumnNotFoundError",
    module.py().get_type::<ColumnNotFoundError>(),
  )?;
  Ok(())
}
