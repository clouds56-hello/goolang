//! Vector and matrix products. Reuse dense buffers and contiguous
//! transposes directly. Pack only strided or differently typed inputs.
use crate::{
  Array, DType, Error, Number, Result,
  array::{Buffer, Dense, size},
};
use faer::{Accum, MatMut, MatRef, Par, linalg::matmul::matmul};
use std::borrow::Cow;

fn packed<'a, T: Copy>(
  array: &Array,
  src: Dense<'a>,
  raw: Option<&'a [T]>,
  cast: impl Fn(Number) -> T,
) -> (Cow<'a, [T]>, bool) {
  if let Some(slice) = raw
    && (array.contiguous(false) || array.contiguous(true))
  {
    let start = array.offset as usize;
    return (
      Cow::Borrowed(&slice[start..start + array.size()]),
      !array.contiguous(false),
    );
  }
  (Cow::Owned(array.values(src).map(cast).collect()), false)
}

fn matrix<T>(data: &[T], fortran: bool, m: usize, n: usize) -> MatRef<'_, T> {
  if fortran {
    MatRef::from_column_major_slice(data, m, n)
  } else {
    MatRef::from_row_major_slice(data, m, n)
  }
}

impl Array {
  // A vector contributes an implicit singleton dimension. Omit it
  // from the output. Two vectors produce one rank-zero value.
  pub fn product(&self, b: &Self) -> Result<Self> {
    let (m, k) = match self.shape.as_slice() {
      [k] => (1, *k),
      [m, k] => (*m, *k),
      _ => return Err(Error::Value("expected a vector or matrix")),
    };
    let (rows, n) = match b.shape.as_slice() {
      [k] => (*k, 1),
      [k, n] => (*k, *n),
      _ => return Err(Error::Value("expected a vector or matrix")),
    };
    if k != rows {
      return Err(Error::Value("matrix dimensions do not align"));
    }
    let mut shape = Vec::new();
    if self.ndim() == 2 {
      shape.push(m);
    }
    if b.ndim() == 2 {
      shape.push(n);
    }
    let count = size(&shape)?;
    let dtype = self.dtype.promote(b.dtype);
    if count == 0 || k == 0 {
      return Self::from_numbers(shape, dtype, std::iter::repeat_n(Number::Int(0), count));
    }
    self.read_pair(b, |left, right| {
      macro_rules! float_product {
        ($tag:ident,$ty:ty) => {{
          let operand = |a: &Array, source| {
            let slice = match source {
              Dense::$tag(v) => Some(v),
              _ => None,
            };
            packed(a, source, slice, |v| v.float() as $ty)
          };
          let (x, xf) = operand(self, left);
          let (y, yf) = operand(b, right);
          let mut out = vec![0.0 as $ty; count];
          matmul(
            MatMut::from_row_major_slice_mut(&mut out, m, n),
            Accum::Replace,
            matrix(&x, xf, m, k),
            matrix(&y, yf, k, n),
            1.0 as $ty,
            Par::Seq,
          );
          Ok(Self::owned(shape, dtype, Buffer::$tag(out)))
        }};
      }
      match dtype {
        DType::F32 => float_product!(F32, f32),
        DType::F64 => float_product!(F64, f64),
        _ => {
          let x = self.values(left).map(Number::int).collect::<Vec<_>>();
          let y = b.values(right).map(Number::int).collect::<Vec<_>>();
          Self::from_numbers(
            shape,
            dtype,
            (0..count).map(|i| {
              let (row, col) = (i / n, i % n);
              Number::Int((0..k).fold(0_i128, |sum, j| {
                sum.wrapping_add(x[row * k + j].wrapping_mul(y[j * n + col]))
              }))
            }),
          )
        }
      }
    })
  }
}
