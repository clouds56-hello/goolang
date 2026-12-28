use goo_science::{
  Array, DType, Error,
  Number::{Float, Int},
  Reduction, lstsq, solve,
};

fn floats(shape: &[usize], values: &[f64]) -> Array {
  Array::from_numbers(
    shape.to_vec(),
    DType::F64,
    values.iter().copied().map(Float),
  )
  .unwrap()
}

#[test]
fn rank_one_returns_the_minimum_norm_solution() {
  // Columns [x, 2x]. The nonzero singular value is sqrt(5 x^T x).
  let x = [-2., 4., 4., 1., -4., 5.];
  let a = Array::from_numbers(
    vec![6, 2],
    DType::F64,
    x.iter().flat_map(|&v| [Float(v), Float(2. * v)]),
  )
  .unwrap();
  let b = floats(&[6], &x);
  let out = lstsq(&a, &b, None).unwrap();
  assert_eq!(out.rank, 1);
  assert_eq!(out.residuals.size(), 0);
  assert!((out.singular.get(&[0]).unwrap().float() - 390f64.sqrt()).abs() < 1e-12);
  assert!(
    out
      .coefficients
      .allclose(&floats(&[2], &[0.2, 0.4]), 0., 1e-12, false)
      .unwrap()
  );
}

#[test]
fn cutoff_selects_the_same_subspace_for_rank_and_solution() {
  let a = floats(&[3, 2], &[1., 0., 0., 0.001, 0., 0.]);
  let b = floats(&[3], &[2., 4., 3.]);
  let full = lstsq(&a, &b, None).unwrap();
  assert_eq!(full.rank, 2);
  assert_eq!(full.residuals.numbers(), [Float(9.)]);
  assert!(
    full
      .coefficients
      .allclose(&floats(&[2], &[2., 4000.]), 0., 1e-9, false)
      .unwrap()
  );
  let cut = lstsq(&a, &b, Some(0.01)).unwrap();
  assert_eq!(cut.rank, 1);
  assert_eq!(cut.residuals.size(), 0);
  assert!(
    cut
      .coefficients
      .allclose(&floats(&[2], &[2., 0.]), 0., 1e-12, false)
      .unwrap()
  );
}

#[test]
fn wide_and_empty_systems_keep_all_rhs_dimensions() {
  let a = floats(&[1, 3], &[1., 1., 1.]);
  let b = floats(&[1, 2], &[3., 6.]);
  let out = lstsq(&a, &b, None).unwrap();
  assert_eq!(out.coefficients.shape(), [3, 2]);
  assert_eq!(out.rank, 1);
  let expected = floats(&[3, 2], &[1., 2., 1., 2., 1., 2.]);
  assert!(
    out
      .coefficients
      .allclose(&expected, 0., 1e-12, false)
      .unwrap()
  );
  let out = lstsq(&floats(&[0, 2], &[]), &floats(&[0], &[]), None).unwrap();
  assert_eq!(out.coefficients.numbers(), [Float(0.), Float(0.)]);
  let out = lstsq(&floats(&[2, 0], &[]), &floats(&[2], &[3., 4.]), None).unwrap();
  assert_eq!(out.residuals.numbers(), [Float(25.)]);
  assert_eq!(
    solve(&floats(&[0, 0], &[]), &floats(&[0], &[]))
      .unwrap()
      .shape(),
    [0]
  );
}

#[test]
fn solving_and_typed_failures() {
  let a = floats(&[2, 2], &[3., 1., 1., 2.]);
  let b = floats(&[2, 2], &[9., 1., 8., 2.]);
  let x = solve(&a, &b).unwrap();
  assert!(
    a.product(&x)
      .unwrap()
      .allclose(&b, 0., 1e-12, false)
      .unwrap()
  );
  assert!(matches!(
    solve(&floats(&[2, 2], &[1., 1., 2., 2.]), &b),
    Err(Error::LinearAlgebra(_))
  ));
  assert!(matches!(
    solve(&a, &floats(&[1], &[0.])),
    Err(Error::Value(_))
  ));
  assert!(matches!(
    lstsq(&a, &floats(&[2], &[f64::NAN, 1.]), None),
    Err(Error::Value(_))
  ));
}

#[test]
fn reduction_compares_integers_before_float_conversion() {
  let n = 1i128 << 60;
  let a = Array::from_numbers(vec![3], DType::I64, [Int(n), Int(n - 1), Int(n + 1)]).unwrap();
  assert_eq!(
    a.reduce(Reduction::Max, None).unwrap().get(&[]).unwrap(),
    Int(n + 1)
  );
  assert_eq!(
    a.reduce(Reduction::Min, None).unwrap().get(&[]).unwrap(),
    Int(n - 1)
  );
  assert!(
    !a.allclose(&a.slice(0, None, None, -1).unwrap(), 0., 0., false)
      .unwrap()
  );
}

#[test]
fn matrix_products_accept_strides_transposes_shared_storage_and_empty_axes() {
  for dtype in [DType::F32, DType::F64, DType::I64] {
    let x = Array::arange(0, 12, 1, dtype)
      .unwrap()
      .reshape(&[3, 4], "C")
      .unwrap();
    let features = x.slice(1, None, None, 2).unwrap();
    let reversed = features.slice(0, None, None, -1).unwrap();
    let gram = reversed.transpose().product(&reversed).unwrap();
    assert_eq!(gram.dtype(), dtype);
    assert_eq!(gram.shape(), [2, 2]);
    assert!(
      gram
        .allclose(&floats(&[2, 2], &[80., 104., 104., 140.]), 0., 0., false)
        .unwrap()
    );
    let id = Array::eye(4, 4, 0, DType::F64).unwrap();
    let y = id.product(&x.transpose()).unwrap();
    assert_eq!(y.dtype(), DType::F64);
    assert!(x.transpose().allclose(&y, 0., 0., false).unwrap());
  }
  let a = floats(&[4, 0], &[]);
  let z = a.product(&a.transpose()).unwrap();
  assert_eq!(z.shape(), [4, 4]);
  assert_eq!(z.numbers(), vec![Float(0.); 16]);
}

#[test]
fn interpolation_keeps_query_shape_and_uses_strided_knots() {
  let knots = floats(&[3], &[2., 0., -2.])
    .slice(0, None, None, -1)
    .unwrap();
  let levels = floats(&[5], &[0., 9., 0.5, 9., 1.])
    .slice(0, None, None, 2)
    .unwrap();
  let queries = floats(&[2, 3], &[-3., -1., 0., 2., 4., f64::NAN]);
  let result = queries.interp(&knots, &levels, None, Some(1.5)).unwrap();
  assert_eq!(result.shape(), &[2, 3]);
  assert_eq!(
    result.row(0).unwrap().numbers(),
    vec![Float(0.), Float(0.25), Float(0.5)]
  );
  assert_eq!(result.get(&[1, 0]).unwrap(), Float(1.));
  assert_eq!(result.get(&[1, 1]).unwrap(), Float(1.5));
  assert!(result.get(&[1, 2]).unwrap().float().is_nan());
  assert!(queries.interp(&knots, &queries, None, None).is_err());
  let short = floats(&[1], &[1.]);
  assert!(queries.interp(&knots, &short, None, None).is_err());
}
