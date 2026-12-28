//! Numeric operations use logical row-major order, including on strided views.
use crate::array::{Buffer, index, offset, size};
use crate::{Array, Compare, DType, Error, FloatingPoint, Number, Result};

#[derive(Clone, Copy, Debug)]
pub enum Binary {
  Add,
  Subtract,
  Multiply,
  Divide,
  Hypot,
  Compare(Compare),
}

impl Binary {
  fn dtype(self, a: DType, b: DType) -> DType {
    if matches!(self, Self::Compare(_)) {
      return DType::Bool;
    }
    let ty = a.promote(b);
    if matches!(self, Self::Divide | Self::Hypot) && (ty.is_integer() || ty == DType::Bool) {
      DType::F64
    } else {
      ty
    }
  }

  fn tracked(self, a: Number, b: Number, dtype: DType, status: &mut FloatingPoint) -> Number {
    let result = self.apply(a, b, dtype);
    if let Number::Float(v) = result {
      let rounded = if dtype == DType::F32 {
        v as f32 as f64
      } else {
        v
      };
      let pole = matches!(self, Self::Divide) && b.float() == 0.0;
      let vanished =
        matches!(self, Self::Multiply | Self::Divide) && a.float() != 0.0 && b.float() != 0.0;
      status.observe(a.float(), b.float(), rounded, pole, vanished);
    }
    result
  }

  fn apply(self, a: Number, b: Number, dtype: DType) -> Number {
    if dtype.is_integer() {
      let (x, y) = (a.int(), b.int());
      return Number::Int(match self {
        Self::Add => x.wrapping_add(y),
        Self::Subtract => x.wrapping_sub(y),
        Self::Multiply => x.wrapping_mul(y),
        _ => unreachable!(),
      });
    }
    let (x, y) = (a.float(), b.float());
    Number::Float(match self {
      Self::Add => x + y,
      Self::Subtract => x - y,
      Self::Multiply => x * y,
      Self::Divide => x / y,
      Self::Hypot => x.hypot(y),
      Self::Compare(op) => return Number::Bool(op.test(a, b)),
    })
  }
}

#[derive(Clone, Copy, Debug)]
pub enum Join {
  Stack,
  Concatenate,
  Columns,
}

#[derive(Clone, Copy, Debug)]
pub enum Reduction {
  Sum,
  Mean,
  Min,
  Max,
  All,
  Any,
}

struct Broadcast {
  shape: Vec<usize>,
  left: Vec<isize>,
  right: Vec<isize>,
}

fn broadcast(a: &Array, b: &Array) -> Result<Broadcast> {
  let ndim = a.ndim().max(b.ndim());
  let mut shape = vec![1; ndim];
  let mut left = vec![0; ndim];
  let mut right = vec![0; ndim];
  for (array, strides) in [(a, &mut left), (b, &mut right)] {
    for (i, &n) in array.shape.iter().enumerate() {
      if n == 1 {
        continue;
      }
      let j = ndim - array.ndim() + i;
      if shape[j] != 1 && shape[j] != n {
        return Err(Error::Value("operands could not be broadcast together"));
      }
      shape[j] = n;
      strides[j] = array.strides[i];
    }
  }
  Ok(Broadcast { shape, left, right })
}

impl Array {
  // The source may be a reversed or overlapping view of the destination.
  // Snapshot its logical values before taking the exclusive write lock.
  pub fn assign(&self, source: &Self) -> Result<()> {
    self.assign_at(&self.shape, 0..self.size(), source)
  }

  pub(crate) fn assign_at(
    &self,
    shape: &[usize],
    indices: impl Iterator<Item = usize>,
    source: &Self,
  ) -> Result<()> {
    let mut right = vec![0; shape.len()];
    for (j, (&len, &stride)) in source.shape.iter().zip(&source.strides).rev().enumerate() {
      if len != 1 {
        if j >= shape.len() || shape[shape.len() - 1 - j] != len {
          return Err(Error::Value("cannot broadcast into assignment destination"));
        }
        right[shape.len() - 1 - j] = stride;
      }
    }
    let guard = source.data.read().map_err(|_| Error::Internal)?;
    let data = guard.dense();
    let values = (0..size(shape)?).map(|i| data.get(offset(i, shape, &right, source.offset)));
    let position = |i| offset(i, &self.shape, &self.strides, self.offset);
    // Stream between distinct allocations when the destination is free.
    // Never block on a write lock while holding a second array's read lock.
    if !self.shares_storage(source)
      && let Ok(mut dst) = self.data.try_write()
    {
      for (i, value) in indices.zip(values) {
        dst.set(position(i), value)?;
      }
      return Ok(());
    }
    // Overlap and contention need a snapshot. Store it at the destination
    // element width so a single byte does not become a full Number.
    let snapshot = Buffer::from_iter(self.dtype, values);
    drop(guard);
    let data = snapshot.dense();
    let mut dst = self.data.write().map_err(|_| Error::Internal)?;
    for (j, i) in indices.enumerate() {
      dst.set(position(i), data.get(j))?;
    }
    Ok(())
  }

  pub fn fill(&self, value: Number) -> Result<()> {
    self.dtype.validate(value)?;
    let mut dst = self.data.write().map_err(|_| Error::Internal)?;
    for i in 0..self.size() {
      dst.set(offset(i, &self.shape, &self.strides, self.offset), value)?;
    }
    Ok(())
  }

  pub fn allclose(&self, b: &Self, rtol: f64, atol: f64, equal_nan: bool) -> Result<bool> {
    let Broadcast { shape, left, right } = broadcast(self, b)?;
    let count = size(&shape)?;
    self.read_pair(b, |x, y| {
      Ok((0..count).all(|i| {
        let a = x.get(offset(i, &shape, &left, self.offset));
        let b = y.get(offset(i, &shape, &right, b.offset));
        if rtol == 0.0 && atol == 0.0 && matches!((a, b), (Number::Int(_), Number::Int(_))) {
          return a == b;
        }
        let (a, b) = (a.float(), b.float());
        a == b
          || (b.is_finite() && (a - b).abs() <= atol + rtol * b.abs())
          || (equal_nan && a.is_nan() && b.is_nan())
      }))
    })
  }

  pub fn binary(&self, b: &Self, op: Binary) -> Result<Self> {
    self.binary_with_status(b, op).map(|(out, _)| out)
  }

  pub fn binary_with_status(&self, b: &Self, op: Binary) -> Result<(Self, FloatingPoint)> {
    let mut status = FloatingPoint::default();
    let Broadcast { shape, left, right } = broadcast(self, b)?;
    let dtype = op.dtype(self.dtype, b.dtype);
    if matches!(op, Binary::Subtract) && dtype == DType::Bool {
      return Err(Error::Type("cannot subtract boolean arrays"));
    }
    let count = size(&shape)?;
    self.read_pair(b, |x, y| {
      let out = Self::from_numbers(
        shape.clone(),
        dtype,
        (0..count).map(|i| {
          let a = x.get(offset(i, &shape, &left, self.offset));
          let b = y.get(offset(i, &shape, &right, b.offset));
          op.tracked(a, b, dtype, &mut status)
        }),
      )?;
      Ok((out, status))
    })
  }

  pub fn scalar(&self, number: Number, op: Binary, reversed: bool) -> Result<Self> {
    self
      .scalar_with_status(number, op, reversed)
      .map(|(out, _)| out)
  }
  pub fn scalar_with_status(
    &self,
    number: Number,
    op: Binary,
    reversed: bool,
  ) -> Result<(Self, FloatingPoint)> {
    let mut status = FloatingPoint::default();
    let dtype = if self.dtype == DType::Bool {
      if matches!(op, Binary::Subtract) && matches!(number, Number::Bool(_)) {
        return Err(Error::Type("cannot subtract boolean arrays"));
      }
      number.dtype()
    } else if self.dtype.is_integer() && matches!(number, Number::Float(_)) {
      DType::F64
    } else {
      self.dtype
    };
    let dtype = op.dtype(dtype, dtype);
    dtype.validate(number)?;
    let src = self.data.read().map_err(|_| Error::Internal)?;
    let out = Self::from_numbers(
      self.shape.clone(),
      dtype,
      self.values(src.dense()).map(|a| {
        if reversed {
          op.tracked(number, a, dtype, &mut status)
        } else {
          op.tracked(a, number, dtype, &mut status)
        }
      }),
    )?;
    Ok((out, status))
  }

  pub fn join(arrays: &[&Self], how: Join, axis: Option<i32>) -> Result<Self> {
    let first = arrays
      .first()
      .ok_or(Error::Value("need at least one array"))?;
    let dtype = arrays
      .iter()
      .map(|a| a.dtype)
      .reduce(DType::promote)
      .unwrap();
    if axis.is_none() {
      let total = arrays.iter().try_fold(0usize, |s, a| {
        s.checked_add(a.size()).ok_or(Error::Overflow)
      })?;
      return Self::join_blocks(arrays, vec![total], dtype, 1);
    }
    let dims = |a: &Array| match how {
      Join::Columns if a.ndim() < 2 => vec![a.size(), 1],
      _ => a.shape.clone(),
    };
    let mut shape = dims(first);
    let stack = matches!(how, Join::Stack);
    let axis = index(
      shape.len() + usize::from(stack),
      if matches!(how, Join::Columns) {
        1
      } else {
        axis.unwrap()
      },
    )?;
    if stack {
      shape.insert(axis, 0);
    }
    shape[axis] = 0;
    for a in arrays {
      let mut sizes = dims(a);
      if stack {
        sizes.insert(axis.min(sizes.len()), 1);
      }
      if sizes.len() != shape.len() || (0..shape.len()).any(|k| k != axis && shape[k] != sizes[k]) {
        return Err(Error::Value("incompatible dimensions for joining arrays"));
      }
      shape[axis] = shape[axis]
        .checked_add(sizes[axis])
        .ok_or(Error::Overflow)?;
    }
    let outer = size(&shape[..axis])?;
    Self::join_blocks(arrays, shape, dtype, outer)
  }

  // Each input contributes one contiguous run per outer block, even when
  // the source is a view. Hold a single read guard per input and interleave
  // the runs directly into the final typed allocation.
  fn join_blocks(arrays: &[&Self], shape: Vec<usize>, dtype: DType, outer: usize) -> Result<Self> {
    let count = size(&shape)?;
    let mut out = Buffer::zeros(dtype, count);
    if count != 0 {
      let stride = count / outer;
      let mut start = 0;
      for a in arrays {
        let width = a.size() / outer;
        if width == 0 {
          continue;
        }
        let data = a.data.read().map_err(|_| Error::Internal)?;
        let mut values = a.values(data.dense());
        for row in 0..outer {
          let base = row * stride + start;
          for (j, value) in values.by_ref().take(width).enumerate() {
            out.set(base + j, value)?;
          }
        }
        start += width;
      }
    }
    Ok(Self::owned(shape, dtype, out))
  }

  pub fn reduce(&self, op: Reduction, axis: Option<i32>) -> Result<Self> {
    let mut shape = self.shape.clone();
    let (n, inner) = if let Some(axis) = axis {
      let i = index(shape.len(), axis)?;
      let n = shape.remove(i);
      (n, size(&shape[i..])?)
    } else {
      shape.clear();
      (self.size(), 1)
    };
    let count = size(&shape)?;
    if n == 0 && matches!(op, Reduction::Min | Reduction::Max) {
      return Err(Error::Value("empty reduction has no identity"));
    }
    let dtype = match op {
      Reduction::All | Reduction::Any => DType::Bool,
      Reduction::Mean if self.dtype.is_integer() || self.dtype == DType::Bool => DType::F64,
      Reduction::Sum if matches!(self.dtype, DType::U8 | DType::U32 | DType::U64) => DType::U64,
      Reduction::Sum if self.dtype.is_integer() || self.dtype == DType::Bool => DType::I64,
      _ => self.dtype,
    };
    let src = self.data.read().map_err(|_| Error::Internal)?;
    let src = src.dense();
    Self::from_numbers(
      shape,
      dtype,
      (0..count).map(|k| {
        let base = (k / inner) * inner * n + k % inner;
        let mut total = match op {
          Reduction::Any | Reduction::All => Number::Bool(matches!(op, Reduction::All)),
          _ => Number::Int(0),
        };
        for j in 0..n {
          let x = src.get(offset(
            base + j * inner,
            &self.shape,
            &self.strides,
            self.offset,
          ));
          total = match op {
            Reduction::All => Number::Bool(total.truth() && x.truth()),
            Reduction::Any => Number::Bool(total.truth() || x.truth()),
            Reduction::Sum | Reduction::Mean => Binary::Add.apply(total, x, dtype),
            _ if j == 0 || x.float().is_nan() => x,
            Reduction::Min if x.less(total) => x,
            Reduction::Max if total.less(x) => x,
            _ => total,
          };
        }
        if matches!(op, Reduction::Mean) {
          Number::Float(total.float() / n as f64)
        } else {
          total
        }
      }),
    )
  }
}
