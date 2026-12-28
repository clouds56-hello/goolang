//! A frame keeps Polars columns. Expressions and plans are immutable
//! descriptions of work and are evaluated only by collect.
use crate::{
  Array, DType, Error, Number, Result,
  array::{self, Buffer},
};
use polars::prelude::{
  AnyValue, DataFrame, DataType, Expr, IntoColumn, IntoLazy, LazyFrame, NamedFrom, NamedFromOwned,
  ParquetWriter, Series, SortMultipleOptions, col, len, lit,
};

#[derive(Debug, Clone)]
pub struct Frame(pub(crate) DataFrame);
#[derive(Debug, Clone)]
pub struct Column(pub(crate) Series);
#[derive(Clone)]
pub struct Plan(LazyFrame);
#[derive(Clone)]
pub struct Expression(pub(crate) Expr);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cell<'a> {
  Null,
  Boolean(bool),
  Text(&'a str),
  Number(Number),
}

fn data_type(name: &str) -> Result<DataType> {
  Ok(match name {
    "str" | "String" => DataType::String,
    "bool" | "Boolean" => DataType::Boolean,
    "Int64" => DataType::Int64,
    "Int128" => DataType::Int128,
    "UInt8" => DataType::UInt8,
    "UInt32" => DataType::UInt32,
    "UInt64" => DataType::UInt64,
    "Int32" => DataType::Int32,
    "Float64" => DataType::Float64,
    "Float32" => DataType::Float32,
    "Null" => DataType::Null,
    other => match DType::parse(other)? {
      DType::Bool => DataType::Boolean,
      DType::I32 => DataType::Int32,
      DType::I64 => DataType::Int64,
      DType::U8 => DataType::UInt8,
      DType::U32 => DataType::UInt32,
      DType::U64 => DataType::UInt64,
      DType::F32 => DataType::Float32,
      DType::F64 => DataType::Float64,
    },
  })
}

impl Column {
  pub fn from_cells(name: &str, cells: &[Cell<'_>], dtype: Option<&str>) -> Result<Self> {
    let has_text = cells.iter().any(|x| matches!(x, Cell::Text(_)));
    let has_float = cells
      .iter()
      .any(|x| matches!(x, Cell::Number(Number::Float(_))));
    let series = if has_text || matches!(dtype, Some("str" | "String")) {
      let data = cells
        .iter()
        .map(|cell| match cell {
          Cell::Text(s) => Ok(Some(*s)),
          Cell::Null => Ok(None),
          _ => Err(Error::Type("mixed numeric and text values")),
        })
        .collect::<Result<Vec<_>>>()?;
      Series::new(name.into(), data)
    } else if cells.iter().any(|x| matches!(x, Cell::Boolean(_))) {
      let data = cells
        .iter()
        .map(|x| match x {
          Cell::Boolean(v) => Ok(Some(*v)),
          Cell::Null => Ok(None),
          _ => Err(Error::Type("mixed boolean and numeric values")),
        })
        .collect::<Result<Vec<_>>>()?;
      Series::new(name.into(), data)
    } else if has_float {
      let data: Vec<_> = cells
        .iter()
        .map(|cell| match cell {
          Cell::Number(n) => Some(n.float()),
          _ => None,
        })
        .collect();
      Series::new(name.into(), data)
    } else if cells.iter().all(|x| *x == Cell::Null) {
      Series::full_null(name.into(), cells.len(), &DataType::Null)
    } else {
      let data: Vec<_> = cells
        .iter()
        .map(|cell| match cell {
          Cell::Number(n) => Some(n.int()),
          _ => None,
        })
        .collect();
      if data.iter().flatten().all(|&n| i64::try_from(n).is_ok()) {
        let values = data
          .into_iter()
          .map(|n| n.map(|v| v as i64))
          .collect::<Vec<_>>();
        Series::new(name.into(), values)
      } else {
        Series::new(name.into(), data)
      }
    };
    if let Some(dtype) = dtype {
      return Self(series).cast(dtype);
    }
    Ok(Self(series))
  }

  pub fn cast(&self, dtype: &str) -> Result<Self> {
    Ok(Self(self.0.strict_cast(&data_type(dtype)?)?))
  }

  pub fn subtract(&self, other: &Self) -> Result<Self> {
    Ok(Self((&self.0 - &other.0)?))
  }

  pub fn from_array(name: &str, array: &Array) -> Result<Self> {
    Self::from_array_with_nulls(name, array, false)
  }

  pub fn from_array_with_nulls(name: &str, array: &Array, nan_to_null: bool) -> Result<Self> {
    if array.ndim() != 1 {
      return Err(Error::Value("expected a vector"));
    }
    // The source may have writable aliases. Take one typed snapshot in
    // logical order and transfer that vector directly into Arrow.
    let guard = array.data.read().map_err(|_| Error::Internal)?;
    let values = array.values(guard.dense());
    Ok(Self(match array.dtype() {
      DType::Bool => Series::new(name.into(), values.map(Number::truth).collect::<Vec<_>>()),
      DType::I32 => Series::from_vec(
        name.into(),
        values.map(|n| n.int() as i32).collect::<Vec<_>>(),
      ),
      DType::I64 => Series::from_vec(
        name.into(),
        values.map(|n| n.int() as i64).collect::<Vec<_>>(),
      ),
      DType::U8 => Series::from_vec(
        name.into(),
        values.map(|n| n.int() as u8).collect::<Vec<_>>(),
      ),
      DType::U32 => Series::from_vec(
        name.into(),
        values.map(|n| n.int() as u32).collect::<Vec<_>>(),
      ),
      DType::U64 => Series::from_vec(
        name.into(),
        values.map(|n| n.int() as u64).collect::<Vec<_>>(),
      ),
      DType::F32 if nan_to_null => Series::new(
        name.into(),
        values
          .map(|n| (!n.float().is_nan()).then_some(n.float() as f32))
          .collect::<Vec<_>>(),
      ),
      DType::F64 if nan_to_null => Series::new(
        name.into(),
        values
          .map(|n| (!n.float().is_nan()).then_some(n.float()))
          .collect::<Vec<_>>(),
      ),
      DType::F32 => Series::from_vec(
        name.into(),
        values.map(|n| n.float() as f32).collect::<Vec<_>>(),
      ),
      DType::F64 => Series::from_vec(name.into(), values.map(|n| n.float()).collect::<Vec<_>>()),
    }))
  }

  pub fn renamed(&self, name: &str) -> Self {
    let mut s = self.0.clone();
    s.rename(name.into());
    Self(s)
  }
  pub fn dtype(&self) -> Result<&'static str> {
    Ok(match self.0.dtype() {
      DataType::String => "String",
      DataType::Boolean => "Boolean",
      DataType::Int32 => "Int32",
      DataType::Int64 => "Int64",
      DataType::Int128 => "Int128",
      DataType::UInt8 => "UInt8",
      DataType::UInt64 => "UInt64",
      DataType::UInt32 => "UInt32",
      DataType::Float32 => "Float32",
      DataType::Float64 => "Float64",
      DataType::Null => "Null",
      _ => return Err(Error::Unsupported("unsupported column dtype")),
    })
  }
  pub fn name(&self) -> &str {
    self.0.name().as_str()
  }
  pub fn len(&self) -> usize {
    self.0.len()
  }
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }
  pub fn null_count(&self) -> usize {
    self.0.null_count()
  }
  pub fn get(&self, key: i32) -> Result<Cell<'_>> {
    Ok(match self.0.get(array::index(self.len(), key)?)? {
      AnyValue::Null => Cell::Null,
      AnyValue::Boolean(x) => Cell::Boolean(x),
      AnyValue::Int32(x) => Cell::Number(Number::Int(x as i128)),
      AnyValue::Int64(x) => Cell::Number(Number::Int(x as i128)),
      AnyValue::Int128(x) => Cell::Number(Number::Int(x)),
      AnyValue::UInt8(x) => Cell::Number(Number::Int(x as i128)),
      AnyValue::UInt64(x) => Cell::Number(Number::Int(x as i128)),
      AnyValue::UInt32(x) => Cell::Number(Number::Int(x as i128)),
      AnyValue::Float32(x) => Cell::Number(Number::Float(x as f64)),
      AnyValue::Float64(x) => Cell::Number(Number::Float(x)),
      AnyValue::String(s) => Cell::Text(s),
      _ => return Err(Error::Unsupported("unsupported column type")),
    })
  }

  fn numpy_dtype(&self) -> Result<DType> {
    let missing = self.null_count() != 0;
    Ok(match self.0.dtype() {
      DataType::Boolean if !missing => DType::Bool,
      DataType::UInt8 if missing => DType::F32,
      DataType::UInt8 => DType::U8,
      DataType::Int32 if !missing => DType::I32,
      DataType::Int64 if !missing => DType::I64,
      DataType::UInt32 if !missing => DType::U32,
      DataType::UInt64 if !missing => DType::U64,
      DataType::Float32 | DataType::Null => DType::F32,
      DataType::Float64
      | DataType::Int32
      | DataType::Int64
      | DataType::UInt32
      | DataType::UInt64 => DType::F64,
      _ => return Err(Error::Type("a numeric column is required")),
    })
  }

  /// Traverse the Arrow chunks once, without rechunking or boxing each cell.
  fn numbers(&self) -> Result<Box<dyn Iterator<Item = Number> + '_>> {
    let missing = Number::Float(f64::NAN);
    macro_rules! values {
      ($accessor:ident, $convert:expr) => {
        Box::new(
          self
            .0
            .$accessor()?
            .iter()
            .map(move |n| n.map_or(missing, $convert)),
        )
      };
    }
    Ok(match self.0.dtype() {
      DataType::Boolean => values!(bool, Number::Bool),
      DataType::UInt8 => values!(u8, |x| Number::Int(x as i128)),
      DataType::UInt32 => values!(u32, |x| Number::Int(x as i128)),
      DataType::UInt64 => values!(u64, |x| Number::Int(x as i128)),
      DataType::Int32 => values!(i32, |x| Number::Int(x as i128)),
      DataType::Int64 => values!(i64, |x| Number::Int(x as i128)),
      DataType::Float32 => values!(f32, |x| Number::Float(x as f64)),
      DataType::Float64 => values!(f64, Number::Float),
      DataType::Null => Box::new(std::iter::repeat_n(missing, self.len())),
      _ => return Err(Error::Type("a numeric column is required")),
    })
  }

  pub fn to_numpy(&self, writable: bool, allow_copy: bool) -> Result<Array> {
    let dtype = self.numpy_dtype()?;
    let dense = self.null_count() == 0
      && self.0.n_chunks() == 1
      && !matches!(self.0.dtype(), DataType::Null | DataType::Boolean);
    if dense && !writable {
      return Ok(Array::owned(
        vec![self.len()],
        dtype,
        Buffer::Column(self.0.clone()),
      ));
    }
    if !allow_copy && !self.is_empty() {
      return Err(Error::CopyRequired(
        "cannot create a shared array from this column",
      ));
    }
    Array::from_numbers(vec![self.len()], dtype, self.numbers()?)
  }
}

impl Frame {
  pub fn new(columns: &[&Column]) -> Result<Self> {
    let columns = columns.iter().map(|s| s.0.clone().into_column()).collect();
    Ok(Self(DataFrame::new_infer_height(columns)?))
  }
  pub fn with_schema(columns: &[&Column], names: Option<&[&str]>, keyed: bool) -> Result<Self> {
    let Some(names) = names else {
      return Self::new(columns);
    };
    if columns.is_empty() {
      let empty = names
        .iter()
        .map(|name| Column::from_cells(name, &[], None))
        .collect::<Result<Vec<_>>>()?;
      return Self::new(&empty.iter().collect::<Vec<_>>());
    }
    if names.len() != columns.len() {
      return Err(Error::Value("schema does not match the number of columns"));
    }
    // A dictionary with matching keys follows schema order. Column
    // sequences and schemas that rename the fields follow input order.
    if keyed {
      let by_name: std::collections::HashMap<_, _> =
        columns.iter().map(|&col| (col.name(), col)).collect();
      let ordered = names
        .iter()
        .map(|name| by_name.get(name).copied())
        .collect::<Option<Vec<_>>>();
      if let Some(ordered) = ordered {
        return Self::new(&ordered);
      }
    }
    let named = names
      .iter()
      .zip(columns)
      .map(|(name, col)| col.renamed(name))
      .collect::<Vec<_>>();
    Self::new(&named.iter().collect::<Vec<_>>())
  }

  pub fn equals(&self, other: &Self, null_equal: bool) -> bool {
    if null_equal {
      self.0.equals_missing(&other.0)
    } else {
      self.0.equals(&other.0)
    }
  }

  pub fn shape(&self) -> (usize, usize) {
    self.0.shape()
  }
  pub fn column(&self, name: &str) -> Result<Column> {
    Ok(Column(
      self.0.column(name)?.as_materialized_series().clone(),
    ))
  }
  pub fn name(&self, i: i32) -> Result<&str> {
    Ok(
      self
        .0
        .select_at_idx(array::index(self.0.width(), i)?)
        .ok_or(Error::Index)?
        .name()
        .as_str(),
    )
  }
  pub fn concat(frames: &[&Self], rechunk: bool) -> Result<Self> {
    let (first, others) = frames
      .split_first()
      .ok_or(Error::Value("need at least one frame"))?;
    let mut out = first.0.clone();
    for frame in others {
      out.vstack_mut(&frame.0)?;
    }
    if rechunk {
      out.rechunk_mut();
    }
    Ok(Self(out))
  }
  pub fn slice(&self, offset: i32, len: usize) -> Self {
    Self(self.0.slice(offset as i64, len))
  }
  pub fn clear(&self) -> Self {
    Self(self.0.clear())
  }

  pub fn lazy(&self) -> Plan {
    Plan(self.0.clone().lazy())
  }
  pub fn write_parquet(&self, path: &str) -> Result<()> {
    let file =
      std::fs::File::create(path).map_err(|_| Error::Value("could not open parquet output"))?;
    ParquetWriter::new(file).finish(&mut self.0.clone())?;
    Ok(())
  }
  pub fn to_numpy(&self, order: &str, writable: bool, allow_copy: bool) -> Result<Array> {
    let (rows, cols) = self.shape();
    let fortran = match order {
      "fortran" => true,
      "c" => false,
      _ => return Err(Error::Value("expected c or fortran order")),
    };
    if cols == 0 {
      return Array::from_numbers(vec![rows, 0], DType::F64, []);
    }
    if cols == 1 {
      return self
        .column(self.name(0)?)?
        .to_numpy(writable, allow_copy)?
        .reshape(&[rows as i32, 1], "C");
    }
    if !allow_copy && rows != 0 {
      return Err(Error::CopyRequired("columns require a combined allocation"));
    }
    let columns = (0..cols)
      .map(|j| self.column(self.name(j as i32)?))
      .collect::<Result<Vec<_>>>()?;
    let mut dtype = columns[0].numpy_dtype()?;
    for col in &columns[1..] {
      dtype = dtype.promote(col.numpy_dtype()?);
    }
    // Write directly into the requested layout. Do not allocate temporary
    // arrays for every column or transpose a second copy of the data.
    let shape = vec![rows, cols];
    let count = array::size(&shape)?;
    let mut streams = columns
      .iter()
      .map(Column::numbers)
      .collect::<Result<Vec<_>>>()?;
    let values = (0..count).map(|pos| {
      let j = if fortran { pos / rows } else { pos % cols };
      streams[j]
        .next()
        .expect("all frame columns have the same length")
    });
    let mut out = Array::from_numbers(shape, dtype, values)?;
    out.strides = array::strides(&out.shape, fortran);
    Ok(out)
  }
}

impl Expression {
  pub fn column(name: &str) -> Self {
    Self(col(name))
  }
  pub fn columns(names: &[String]) -> Self {
    Self(polars::prelude::cols(names.iter().map(String::as_str)).as_expr())
  }
  pub fn cast(&self, dtype: &str) -> Result<Self> {
    Ok(Self(self.0.clone().strict_cast(data_type(dtype)?)))
  }
  pub fn count() -> Self {
    Self(len())
  }
  pub fn from_series(series: &Column) -> Self {
    Self(lit(series.0.clone()))
  }
  pub fn boolean(b: bool) -> Self {
    Self(lit(b))
  }
  pub fn text(s: &str) -> Self {
    Self(lit(s.to_owned()))
  }

  pub fn number(n: Number) -> Self {
    Self(match n {
      Number::Bool(v) => lit(v),
      Number::Int(x) => lit(x),
      Number::Float(x) => lit(x),
    })
  }
  pub fn alias(&self, name: &str) -> Self {
    Self(self.0.clone().alias(name))
  }

  /// Attach an adapter-supplied operation to the lazy plan. The output
  /// type is declared up front so query planning never calls user code.
  pub fn map_batches<E: std::error::Error + Send + Sync + 'static>(
    &self,
    dtype: &str,
    elementwise: bool,
    callback: impl Fn(Column) -> std::result::Result<Column, E> + Send + Sync + 'static,
  ) -> Result<Self> {
    use polars::prelude::{Column as Batch, Field, PolarsError, Schema};
    let dtype = data_type(dtype)?;
    let expected = dtype.clone();
    let output =
      move |_: &Schema, field: &Field| Ok(Field::new(field.name().clone(), dtype.clone()));
    let apply = move |batch: Batch| {
      let name = batch.name().clone();
      let len = batch.len();
      let column = Column(batch.take_materialized_series());
      // Preserve host exceptions across Polars workers, without a global
      // error slot or a dependency on the host in the native archive.
      let mut result = callback(column).map_err(std::io::Error::other)?.0;
      if elementwise && len != result.len() {
        return Err(PolarsError::ShapeMismatch(
          "a batch must preserve its length".into(),
        ));
      }
      if result.dtype() != &expected {
        return Err(PolarsError::SchemaMismatch(
          "the batch dtype differs from return_dtype".into(),
        ));
      }
      result.rename(name);
      Ok(result.into_column())
    };
    let expr = self.0.clone();
    Ok(Self(if elementwise {
      expr.map(apply, output)
    } else {
      expr.apply(apply, output)
    }))
  }

  pub fn unary(&self, op: &str) -> Result<Self> {
    let x = self.0.clone();
    Ok(Self(match op {
      "is_finite" => x.is_finite(),
      "is_nan" => x.is_nan(),
      "is_infinite" => x.is_infinite(),
      "not" => x.not(),
      "is_not_null" => x.is_not_null(),
      "is_null" => x.is_null(),
      "sum" => x.sum(),
      "mean" => x.mean(),
      "median" => x.median(),
      "min" => x.min(),
      "max" => x.max(),
      "count" => x.count(),
      _ => return Err(Error::Unsupported("unknown aggregation")),
    }))
  }
  pub fn binary(&self, op: &str, other: &Self) -> Result<Self> {
    let (a, b) = (self.0.clone(), other.0.clone());
    Ok(Self(match op {
      "gt" => a.gt(b),
      "ge" => a.gt_eq(b),
      "lt" => a.lt(b),
      "le" => a.lt_eq(b),
      "eq" => a.eq(b),
      "ne" => a.neq(b),
      "add" => a + b,
      "sub" => a - b,
      "mul" => a * b,
      "div" => a / b,
      "and" => a.and(b),
      "or" => a.or(b),
      _ => return Err(Error::Unsupported("unknown binary operation")),
    }))
  }
}

fn exprs(exprs: &[&Expression]) -> Vec<Expr> {
  exprs.iter().map(|x| x.0.clone()).collect()
}

impl Plan {
  pub fn scan_parquet(path: &str) -> Result<Self> {
    Ok(Self(LazyFrame::scan_parquet(
      path.into(),
      Default::default(),
    )?))
  }
  pub fn select(&self, columns: &[&Expression]) -> Self {
    Self(self.0.clone().select(exprs(columns)))
  }
  pub fn with_columns(&self, columns: &[&Expression]) -> Self {
    Self(self.0.clone().with_columns(exprs(columns)))
  }
  pub fn filter(&self, predicate: &Expression) -> Self {
    Self(self.0.clone().filter(predicate.0.clone()))
  }
  pub fn sort(&self, by: &[&str], descending: bool) -> Self {
    Self(self.0.clone().sort(
      by.to_vec(),
      SortMultipleOptions::default().with_order_descending(descending),
    ))
  }
  pub fn head(&self, n: i32) -> Result<Self> {
    let n = usize::try_from(n).map_err(|_| Error::Value("head requires a nonnegative count"))?;
    Ok(Self(self.0.clone().slice(0, n as u32)))
  }
  pub fn join(&self, other: &Self, on: &[&str], how: &str) -> Result<Self> {
    use polars::prelude::{JoinArgs, JoinType};
    if on.is_empty() {
      return Err(Error::Value("at least one join key is required"));
    }
    let keys: Vec<_> = on.iter().map(|&name| col(name)).collect();
    let kind = match how {
      "inner" => JoinType::Inner,
      "left" => JoinType::Left,
      "right" => JoinType::Right,
      "full" => JoinType::Full,
      _ => return Err(Error::Unsupported("unsupported join type")),
    };
    Ok(Self(self.0.clone().join(
      other.0.clone(),
      &keys,
      &keys,
      JoinArgs::new(kind),
    )))
  }

  pub fn aggregate(&self, by: &[&Expression], columns: &[&Expression]) -> Self {
    Self(self.0.clone().group_by(exprs(by)).agg(exprs(columns)))
  }
  pub fn collect(&self, engine: &str) -> Result<Frame> {
    let engine = match engine {
      "auto" | "in-memory" | "streaming" => {
        engine.parse().map_err(|_| Error::Value("invalid engine"))?
      }
      _ => return Err(Error::Value("unknown query engine")),
    };
    Ok(Frame(
      self.0.clone().collect_with_engine(engine)?.unwrap_single(),
    ))
  }
}
