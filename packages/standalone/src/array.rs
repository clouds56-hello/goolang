//! An array is a view. Shape, strides and offset belong to the view,
//! while writers see a single typed allocation shared by all its aliases.
use crate::{Error, Result};
use polars::prelude::{DataType, Series};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DType {
  Bool,
  U8,
  U32,
  U64,
  I32,
  I64,
  F32,
  F64,
}

impl DType {
  pub fn parse(value: &str) -> Result<Self> {
    Ok(match value {
      "bool" | "bool_" | "?" | "|b1" | "b1" => Self::Bool,
      "uint8" | "u1" | "|u1" => Self::U8,
      "uint32" | "u4" | "<u4" => Self::U32,
      "uint64" | "u8" | "<u8" => Self::U64,
      "int32" | "i4" | "<i4" => Self::I32,
      "int64" | "int" | "i8" | "<i8" => Self::I64,
      "float32" | "f4" | "<f4" => Self::F32,
      "float64" | "float" | "double" | "f8" | "<f8" => Self::F64,
      _ => return Err(Error::Type("unsupported numeric dtype")),
    })
  }

  pub fn name(self) -> &'static str {
    match self {
      Self::Bool => "bool",
      Self::U8 => "uint8",
      Self::U32 => "uint32",
      Self::U64 => "uint64",
      Self::I32 => "int32",
      Self::I64 => "int64",
      Self::F32 => "float32",
      Self::F64 => "float64",
    }
  }

  pub fn itemsize(self) -> usize {
    match self {
      Self::Bool | Self::U8 => 1,
      Self::I32 | Self::U32 | Self::F32 => 4,
      Self::I64 | Self::U64 | Self::F64 => 8,
    }
  }

  pub fn is_integer(self) -> bool {
    !matches!(self, Self::Bool | Self::F32 | Self::F64)
  }

  pub fn validate(self, n: Number) -> Result<()> {
    if let Number::Int(i) = n {
      let valid = match self {
        Self::Bool => true,
        Self::U8 => u8::try_from(i).is_ok(),
        Self::U32 => u32::try_from(i).is_ok(),
        Self::U64 => u64::try_from(i).is_ok(),
        Self::I32 => i32::try_from(i).is_ok(),
        Self::I64 => i64::try_from(i).is_ok(),
        Self::F32 | Self::F64 => true,
      };
      if !valid {
        return Err(Error::Overflow);
      }
    }
    Ok(())
  }

  pub fn promote(self, other: Self) -> Self {
    match (self, other) {
      (a, b) if a == b => a,
      (Self::Bool, b) | (b, Self::Bool) => b,
      (Self::U8, b) | (b, Self::U8) => b,
      (Self::U32, Self::U64) | (Self::U64, Self::U32) => Self::U64,
      (Self::U32, Self::I32 | Self::I64) | (Self::I32 | Self::I64, Self::U32) => Self::I64,
      (Self::I32, Self::I64) | (Self::I64, Self::I32) => Self::I64,
      _ => Self::F64,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
  Bool(bool),
  // One exact temporary can hold either signed or unsigned storage.
  Int(i128),
  Float(f64),
}

impl Number {
  pub fn truth(self) -> bool {
    match self {
      Self::Bool(v) => v,
      Self::Int(n) => n != 0,
      Self::Float(n) => n != 0.,
    }
  }
  pub fn float(self) -> f64 {
    match self {
      Self::Bool(v) => f64::from(v),
      Self::Int(n) => n as f64,
      Self::Float(n) => n,
    }
  }

  pub fn int(self) -> i128 {
    match self {
      Self::Bool(v) => i128::from(v),
      Self::Int(n) => n,
      Self::Float(n) => n as i128,
    }
  }

  pub(crate) fn less(self, other: Self) -> bool {
    match (self, other) {
      (Self::Int(x), Self::Int(y)) => x < y,
      _ => self.float() < other.float(),
    }
  }

  pub fn dtype(self) -> DType {
    match self {
      Self::Bool(_) => DType::Bool,
      Self::Int(n) if n > i64::MAX as i128 => DType::U64,
      Self::Int(_) => DType::I64,
      Self::Float(_) => DType::F64,
    }
  }
}

#[derive(Debug)]
pub(crate) enum Buffer {
  Bool(Vec<bool>),
  U8(Vec<u8>),
  U32(Vec<u32>),
  U64(Vec<u64>),
  I32(Vec<i32>),
  I64(Vec<i64>),
  F32(Vec<f32>),
  F64(Vec<f64>),
  // Retaining a Series keeps the original Arrow allocation live.
  Column(Series),
}

// Resolve the column's physical type once per operation. A read guard
// keeps the original typed allocation (including an Arrow slice) alive.
#[derive(Clone, Copy)]
pub(crate) enum Dense<'a> {
  I32(&'a [i32]),
  I64(&'a [i64]),
  Bool(&'a [bool]),
  U8(&'a [u8]),
  U32(&'a [u32]),
  U64(&'a [u64]),
  F32(&'a [f32]),
  F64(&'a [f64]),
}

impl Dense<'_> {
  pub(crate) fn address(self) -> usize {
    match self {
      Self::I32(s) => s.as_ptr().addr(),
      Self::I64(s) => s.as_ptr().addr(),
      Self::Bool(s) => s.as_ptr().addr(),
      Self::U8(s) => s.as_ptr().addr(),
      Self::U32(s) => s.as_ptr().addr(),
      Self::U64(s) => s.as_ptr().addr(),
      Self::F32(s) => s.as_ptr().addr(),
      Self::F64(s) => s.as_ptr().addr(),
    }
  }
  #[inline]
  pub(crate) fn get(self, i: usize) -> Number {
    match self {
      Self::I32(s) => Number::Int(s[i] as i128),
      Self::I64(s) => Number::Int(s[i] as i128),
      Self::Bool(s) => Number::Bool(s[i]),
      Self::U8(s) => Number::Int(s[i] as i128),
      Self::U32(s) => Number::Int(s[i] as i128),
      Self::U64(s) => Number::Int(s[i] as i128),
      Self::F32(s) => Number::Float(s[i] as f64),
      Self::F64(s) => Number::Float(s[i]),
    }
  }
}

impl Buffer {
  pub(crate) fn zeros(dtype: DType, count: usize) -> Self {
    match dtype {
      DType::Bool => Self::Bool(vec![false; count]),
      DType::U8 => Self::U8(vec![0; count]),
      DType::U32 => Self::U32(vec![0; count]),
      DType::U64 => Self::U64(vec![0; count]),
      DType::I32 => Self::I32(vec![0; count]),
      DType::I64 => Self::I64(vec![0; count]),
      DType::F32 => Self::F32(vec![0.; count]),
      DType::F64 => Self::F64(vec![0.; count]),
    }
  }

  pub(crate) fn from_iter(dtype: DType, values: impl Iterator<Item = Number>) -> Self {
    match dtype {
      DType::I32 => Self::I32(values.map(|v| v.int() as i32).collect()),
      DType::I64 => Self::I64(values.map(|v| v.int() as i64).collect()),
      DType::Bool => Self::Bool(values.map(Number::truth).collect()),
      DType::U8 => Self::U8(values.map(|v| v.int() as u8).collect()),
      DType::U32 => Self::U32(values.map(|v| v.int() as u32).collect()),
      DType::U64 => Self::U64(values.map(|v| v.int() as u64).collect()),
      DType::F32 => Self::F32(values.map(|v| v.float() as f32).collect()),
      DType::F64 => Self::F64(values.map(Number::float).collect()),
    }
  }

  pub(crate) fn dense(&self) -> Dense<'_> {
    match self {
      Self::I32(v) => Dense::I32(v),
      Self::I64(v) => Dense::I64(v),
      Self::Bool(v) => Dense::Bool(v),
      Self::U8(v) => Dense::U8(v),
      Self::U32(v) => Dense::U32(v),
      Self::U64(v) => Dense::U64(v),
      Self::F32(v) => Dense::F32(v),
      Self::F64(v) => Dense::F64(v),
      Self::Column(s) => match s.dtype() {
        DataType::Int32 => Dense::I32(s.i32().unwrap().cont_slice().unwrap()),
        DataType::Int64 => Dense::I64(s.i64().unwrap().cont_slice().unwrap()),
        DataType::UInt8 => Dense::U8(s.u8().unwrap().cont_slice().unwrap()),
        DataType::UInt32 => Dense::U32(s.u32().unwrap().cont_slice().unwrap()),
        DataType::UInt64 => Dense::U64(s.u64().unwrap().cont_slice().unwrap()),
        DataType::Float32 => Dense::F32(s.f32().unwrap().cont_slice().unwrap()),
        DataType::Float64 => Dense::F64(s.f64().unwrap().cont_slice().unwrap()),
        _ => unreachable!("only dense numeric columns can be shared"),
      },
    }
  }

  pub(crate) fn set(&mut self, i: usize, value: Number) -> Result<()> {
    match self {
      Self::I32(v) => v[i] = value.int() as i32,
      Self::I64(v) => v[i] = value.int() as i64,
      Self::Bool(v) => v[i] = value.truth(),
      Self::U8(v) => v[i] = value.int() as u8,
      Self::U32(v) => v[i] = value.int() as u32,
      Self::U64(v) => v[i] = value.int() as u64,
      Self::F32(v) => v[i] = value.float() as f32,
      Self::F64(v) => v[i] = value.float(),
      Self::Column(_) => return Err(Error::Value("assignment destination is read-only")),
    }
    Ok(())
  }
}

#[derive(Clone, Debug)]
pub struct Array {
  pub(crate) data: Arc<RwLock<Buffer>>,
  pub(crate) dtype: DType,
  pub(crate) shape: Vec<usize>,
  pub(crate) strides: Vec<isize>,
  pub(crate) offset: isize,
}

pub(crate) fn size(shape: &[usize]) -> Result<usize> {
  if shape.len() > 64 {
    return Err(Error::Value("too many dimensions"));
  }
  // Goo indexes and dimensions are signed 32-bit values.
  let mut count = 1usize;
  for &n in shape {
    if n > i32::MAX as usize {
      return Err(Error::Overflow);
    }
    count = count.checked_mul(n).ok_or(Error::Overflow)?;
  }
  if count > i32::MAX as usize {
    return Err(Error::Overflow);
  }
  Ok(count)
}

fn dimensions(shape: &[i32], infer: Option<usize>) -> Result<Vec<usize>> {
  let mut result = Vec::with_capacity(shape.len());
  let mut unknown = None;
  for &n in shape {
    if n < 0 {
      if infer.is_none() || unknown.is_some() {
        return Err(Error::Value("invalid negative dimensions"));
      }
      unknown = Some(result.len());
      result.push(1);
    } else {
      result.push(n as usize);
    }
  }
  let count = size(&result)?;
  if let Some(total) = infer {
    if let Some(i) = unknown {
      if count == 0 || !total.is_multiple_of(count) {
        return Err(Error::Value("cannot infer a dimension"));
      }
      result[i] = total / count;
    } else if count != total {
      return Err(Error::Value("incompatible array size and shape"));
    }
  }
  Ok(result)
}

pub(crate) fn strides(shape: &[usize], fortran: bool) -> Vec<isize> {
  let mut result = vec![0; shape.len()];
  if shape.contains(&0) {
    return result;
  }
  let mut step = 1;
  for k in 0..shape.len() {
    let i = if fortran { k } else { shape.len() - 1 - k };
    result[i] = step;
    step *= shape[i] as isize;
  }
  result
}

pub(crate) fn index(n: usize, i: i32) -> Result<usize> {
  let i = if i < 0 { n as i64 + i as i64 } else { i as i64 };
  if i < 0 || i >= n as i64 {
    Err(Error::Index)
  } else {
    Ok(i as usize)
  }
}

pub(crate) fn offset(mut flat: usize, shape: &[usize], strides: &[isize], start: isize) -> usize {
  let mut pos = start;
  for (&n, &stride) in shape.iter().zip(strides).rev() {
    pos += (flat % n) as isize * stride;
    flat /= n;
  }
  pos as usize
}

impl Array {
  // Input conversion must reject integers out of range. Arithmetic and
  // explicit array casts separately implement fixed-width wraparound.
  pub fn from_input(shape: Vec<usize>, dtype: Option<DType>, numbers: Vec<Number>) -> Result<Self> {
    let dtype = dtype.unwrap_or_else(|| {
      if numbers.is_empty() || numbers.iter().any(|n| matches!(n, Number::Float(_))) {
        DType::F64
      } else if numbers.iter().all(|v| matches!(v, Number::Bool(_))) {
        DType::Bool
      } else if numbers.iter().any(|v| v.int() > i64::MAX as i128) {
        if numbers.iter().any(|v| v.int() < 0) {
          DType::F64
        } else {
          DType::U64
        }
      } else {
        DType::I64
      }
    });
    for &n in &numbers {
      dtype.validate(n)?;
    }
    Self::from_numbers(shape, dtype, numbers)
  }

  pub fn from_numbers(
    shape: Vec<usize>,
    dtype: DType,
    values: impl IntoIterator<Item = Number>,
  ) -> Result<Self> {
    let count = size(&shape)?;
    let values = values.into_iter();
    // Check length even for caller-supplied iterators without an exact size.
    let data = Buffer::from_iter(dtype, values.take(count + 1));
    let actual = match &data {
      Buffer::Bool(v) => v.len(),
      Buffer::U8(v) => v.len(),
      Buffer::U32(v) => v.len(),
      Buffer::U64(v) => v.len(),
      Buffer::I32(v) => v.len(),
      Buffer::I64(v) => v.len(),
      Buffer::F32(v) => v.len(),
      Buffer::F64(v) => v.len(),
      Buffer::Column(_) => unreachable!(),
    };
    if count != actual {
      return Err(Error::Value("data length does not match shape"));
    }
    Ok(Self::owned(shape, dtype, data))
  }

  pub(crate) fn owned(shape: Vec<usize>, dtype: DType, data: Buffer) -> Self {
    Self {
      data: Arc::new(RwLock::new(data)),
      dtype,
      strides: strides(&shape, false),
      shape,
      offset: 0,
    }
  }

  pub fn full(shape: &[i32], fill: Number, dtype: DType) -> Result<Self> {
    dtype.validate(fill)?;
    let shape = dimensions(shape, None)?;
    let n = size(&shape)?;
    if fill.float().to_bits() == 0 {
      return Ok(Self::owned(shape, dtype, Buffer::zeros(dtype, n)));
    }
    Self::from_numbers(shape, dtype, std::iter::repeat_n(fill, n))
  }

  pub fn arange(start: i32, stop: i32, step: i32, dtype: DType) -> Result<Self> {
    if step == 0 {
      return Err(Error::Value("step must be non-zero"));
    }
    let n = ((stop as i64 - start as i64) * (step as i64).signum()).max(0) as usize;
    let count = n.div_ceil(step.unsigned_abs() as usize);
    Self::from_numbers(
      vec![count],
      dtype,
      (0..count).map(|i| Number::Int(start as i128 + i as i128 * step as i128)),
    )
  }

  pub fn shape(&self) -> &[usize] {
    &self.shape
  }
  pub fn ndim(&self) -> usize {
    self.shape.len()
  }
  pub fn size(&self) -> usize {
    self.shape.iter().product()
  }
  pub fn dtype(&self) -> DType {
    self.dtype
  }
  pub fn writable(&self) -> bool {
    !matches!(*self.data.read().unwrap(), Buffer::Column(_))
  }
  pub fn shares_storage(&self, other: &Self) -> bool {
    Arc::ptr_eq(&self.data, &other.data)
  }

  pub fn contiguous(&self, fortran: bool) -> bool {
    if self.size() == 0 {
      return true;
    }
    let expected = strides(&self.shape, fortran);
    self
      .strides
      .iter()
      .zip(expected)
      .zip(&self.shape)
      .all(|((&actual, expect), &n)| n < 2 || actual == expect)
  }

  fn fortran(&self, order: &str) -> Result<bool> {
    match order {
      "C" => Ok(false),
      "F" => Ok(true),
      "A" => Ok(self.contiguous(true) && !self.contiguous(false)),
      _ => Err(Error::Value("order must be C, F or A")),
    }
  }

  fn position(&self, indices: &[i32]) -> Result<usize> {
    if indices.len() != self.ndim() {
      return Err(Error::Index);
    }
    let mut pos = self.offset;
    for ((&i, &n), &stride) in indices.iter().zip(&self.shape).zip(&self.strides) {
      pos += index(n, i)? as isize * stride;
    }
    Ok(pos as usize)
  }

  pub fn get(&self, indices: &[i32]) -> Result<Number> {
    Ok(
      self
        .data
        .read()
        .map_err(|_| Error::Internal)?
        .dense()
        .get(self.position(indices)?),
    )
  }

  pub fn set(&self, indices: &[i32], value: Number) -> Result<()> {
    self.dtype.validate(value)?;
    let i = self.position(indices)?;
    self
      .data
      .write()
      .map_err(|_| Error::Internal)?
      .set(i, value)
  }

  pub fn row(&self, i: i32) -> Result<Self> {
    self.select(0, i)
  }

  pub fn select(&self, axis: i32, i: i32) -> Result<Self> {
    let mut out = self.clone();
    let axis = index(self.ndim(), axis)?;
    out.offset += index(out.shape.remove(axis), i)? as isize * out.strides.remove(axis);
    Ok(out)
  }

  pub fn transpose(&self) -> Self {
    let mut out = self.clone();
    out.shape.reverse();
    out.strides.reverse();
    out
  }

  pub fn slice(&self, axis: i32, start: Option<i32>, stop: Option<i32>, step: i32) -> Result<Self> {
    if step == 0 {
      return Err(Error::Value("slice step cannot be zero"));
    }
    let axis = index(self.ndim(), axis)?;
    let n = self.shape[axis] as isize;
    let step = step as isize;
    let (lo, hi) = if step > 0 { (0, n) } else { (-1, n - 1) };
    let clamp = |x: i32| {
      let x = x as isize;
      (if x < 0 { x + n } else { x }).clamp(lo, hi)
    };
    let first = start.map(clamp).unwrap_or(if step > 0 { lo } else { hi });
    let last = stop.map(clamp).unwrap_or(if step > 0 { hi } else { lo });
    let distance = ((last - first) * step.signum()).max(0) as usize;
    let mut out = self.clone();
    out.shape[axis] = distance.div_ceil(step.unsigned_abs());
    if out.shape[axis] != 0 {
      out.offset += first * out.strides[axis];
      out.strides[axis] = out.strides[axis].checked_mul(step).ok_or(Error::Overflow)?;
      out.strides[axis]
        .checked_mul(self.dtype.itemsize() as isize)
        .ok_or(Error::Overflow)?;
    }
    Ok(out)
  }

  pub(crate) fn values<'a>(
    &'a self,
    buffer: Dense<'a>,
  ) -> impl ExactSizeIterator<Item = Number> + 'a {
    let contiguous = self.contiguous(false);
    (0..self.size()).map(move |i| {
      let pos = if contiguous {
        self.offset as usize + i
      } else {
        offset(i, &self.shape, &self.strides, self.offset)
      };
      buffer.get(pos)
    })
  }

  // Taking another read guard on the same lock may deadlock when a
  // writer is waiting. Reuse the first one for aliases.
  pub(crate) fn read_pair<T>(
    &self,
    other: &Self,
    f: impl FnOnce(Dense<'_>, Dense<'_>) -> Result<T>,
  ) -> Result<T> {
    let left = self.data.read().map_err(|_| Error::Internal)?;
    let x = left.dense();
    if self.shares_storage(other) {
      return f(x, x);
    }
    let right = other.data.read().map_err(|_| Error::Internal)?;
    f(x, right.dense())
  }

  pub fn numbers(&self) -> Vec<Number> {
    let buffer = self.data.read().unwrap();
    self.values(buffer.dense()).collect()
  }

  pub(crate) fn materialize(&self, shape: Vec<usize>, fortran: bool, dtype: DType) -> Result<Self> {
    let source = if fortran {
      self.transpose()
    } else {
      self.clone()
    };
    let data = source.data.read().map_err(|_| Error::Internal)?;
    let values = source.values(data.dense());
    let mut owned = Self::from_numbers(shape, dtype, values)?;
    if fortran {
      owned.strides = strides(&owned.shape, true);
    }
    Ok(owned)
  }

  pub fn copy(&self, order: &str) -> Result<Self> {
    if order == "K" {
      return self.copy_layout(self.dtype);
    }
    self.materialize(self.shape.clone(), self.fortran(order)?, self.dtype)
  }

  pub fn astype(&self, dtype: DType, copy: bool) -> Result<Self> {
    if !copy && dtype == self.dtype {
      return Ok(self.clone());
    }
    self.copy_layout(dtype)
  }

  pub fn reshape(&self, dims: &[i32], order: &str) -> Result<Self> {
    let shape = dimensions(dims, Some(self.size()))?;
    let fortran = self.fortran(order)?;
    if self.shape == shape {
      return Ok(self.clone());
    }
    if let Some(strides) = self.reshape_strides(&shape, fortran) {
      return Ok(Self {
        strides,
        shape,
        ..self.clone()
      });
    }
    self.materialize(shape, fortran, self.dtype)
  }

  pub fn ravel(&self, order: &str) -> Result<Self> {
    if order == "K" {
      return self.memory_order().ravel("C");
    }
    let fortran = self.fortran(order)?;
    let n = self.size();
    if !self.contiguous(fortran) {
      return self.materialize(vec![n], fortran, self.dtype);
    }
    self.reshape(&[n as i32], order)
  }
}
