//! Dense solvers use double precision internally. The result keeps the
//! requested vector or matrix shape, including zero-width inputs.
use crate::{Array, DType, Error, Number, Result, array::size};
use faer::{Mat, linalg::solvers::Solve};

#[derive(Debug)]
pub struct LeastSquares {
  pub coefficients: Array,
  pub residuals: Array,
  pub rank: usize,
  pub singular: Array,
}

fn matrix(array: &Array) -> Result<Mat<f64>> {
  let rows = array.shape()[0];
  let columns = array.shape().get(1).copied().unwrap_or(1);
  let data = array.data.read().map_err(|_| Error::Internal)?;
  let src = data.dense();
  let matrix = Mat::from_fn(rows, columns, |i, j| {
    let index = array.offset
      + i as isize * array.strides[0]
      + j as isize * array.strides.get(1).copied().unwrap_or(0);
    src.get(index as usize).float()
  });
  if !matrix.is_all_finite() {
    return Err(Error::Value("linear solvers require finite inputs"));
  }
  Ok(matrix)
}

fn inputs(a: &Array, b: &Array) -> Result<(Mat<f64>, Mat<f64>, DType)> {
  if a.ndim() != 2 || !matches!(b.ndim(), 1 | 2) || a.shape()[0] != b.shape()[0] {
    return Err(Error::Value(
      "expected (m, n) coefficients and (m,) or (m, k) targets",
    ));
  }
  size(&[a.shape()[1], b.shape().get(1).copied().unwrap_or(1)])?;
  let dtype = if a.dtype() == DType::F32 && b.dtype() == DType::F32 {
    DType::F32
  } else {
    DType::F64
  };
  Ok((matrix(a)?, matrix(b)?, dtype))
}

fn array(matrix: Mat<f64>, vector: bool, dtype: DType) -> Result<Array> {
  let (rows, cols) = (matrix.nrows(), matrix.ncols());
  let shape = if vector { vec![rows] } else { vec![rows, cols] };
  Array::from_numbers(
    shape,
    dtype,
    (0..rows * cols).map(|i| Number::Float(matrix[(i / cols, i % cols)])),
  )
}

pub fn solve(a: &Array, b: &Array) -> Result<Array> {
  let (a_mat, b_mat, dtype) = inputs(a, b)?;
  if a_mat.nrows() != a_mat.ncols() {
    return Err(Error::LinearAlgebra("a square matrix is required"));
  }
  if a_mat.nrows() == 0 {
    return array(b_mat, b.ndim() == 1, dtype);
  }
  let lu = a_mat.partial_piv_lu();
  if (0..a_mat.nrows()).any(|i| lu.U()[(i, i)] == 0.0) {
    return Err(Error::LinearAlgebra("singular matrix"));
  }
  array(lu.solve(&b_mat), b.ndim() == 1, dtype)
}

pub fn lstsq(a: &Array, b: &Array, rcond: Option<f64>) -> Result<LeastSquares> {
  let (matrix, targets, dtype) = inputs(a, b)?;
  let (m, n) = (matrix.nrows(), matrix.ncols());
  let (x, rank, singular) = if m == 0 || n == 0 {
    (Mat::zeros(n, targets.ncols()), 0, Vec::new())
  } else {
    let svd = matrix
      .thin_svd()
      .map_err(|_| Error::LinearAlgebra("singular value decomposition failed to converge"))?;
    let singular = (0..m.min(n)).map(|i| svd.S()[i]).collect::<Vec<_>>();
    let factor = match rcond {
      None => f64::EPSILON * m.max(n) as f64,
      Some(x) if (0.0..1.0).contains(&x) => x,
      Some(_) => f64::EPSILON,
    };
    let tolerance = factor * singular[0];
    // Apply V S^+ U^T to all targets using the same cutoff for the
    // minimum-norm solution, the reported rank and the residual shape.
    let mut projected = svd.U().transpose() * &targets;
    let mut rank = 0;
    for (i, &sigma) in singular.iter().enumerate() {
      let kept = sigma > tolerance;
      rank += usize::from(kept);
      for j in 0..targets.ncols() {
        projected[(i, j)] = if kept { projected[(i, j)] / sigma } else { 0.0 };
      }
    }
    (svd.V() * projected, rank, singular)
  };
  let residuals = if m > n && rank == n {
    let residuals = matrix * &x - targets;
    (0..residuals.ncols())
      .map(|i| Number::Float(residuals.col(i).squared_norm_l2()))
      .collect()
  } else {
    Vec::new()
  };
  Ok(LeastSquares {
    coefficients: array(x, b.ndim() == 1, dtype)?,
    residuals: Array::from_numbers(vec![residuals.len()], dtype, residuals)?,
    rank,
    singular: Array::from_numbers(
      vec![singular.len()],
      dtype,
      singular.into_iter().map(Number::Float),
    )?,
  })
}
