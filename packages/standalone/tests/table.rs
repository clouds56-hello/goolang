use goo_science::{Array, Cell, Column, DType, Error, Expression, Frame, Number::*};

#[test]
fn dense_column_views_outlive_the_frame_and_remain_read_only() {
  let a = Array::arange(0, 8, 1, DType::I32).unwrap();
  let (view, second) = {
    let s = Column::from_array("x", &a).unwrap();
    let frame = Frame::new(&[&s]).unwrap();
    let column = frame.column("x").unwrap();
    (
      column.to_numpy(false, false).unwrap(),
      frame.to_numpy("fortran", false, false).unwrap(),
    )
  };
  a.set(&[0], Int(9)).unwrap();
  assert_eq!(view.get(&[0]).unwrap(), Int(0));
  assert!(!view.writable());
  assert!(view.shares_memory(&second));
  assert!(matches!(second.set(&[0, 0], Int(7)), Err(Error::Value(_))));
  let own = view.copy("C").unwrap();
  own.set(&[-1], Int(-1)).unwrap();
  assert_eq!(second.get(&[7, 0]).unwrap(), Int(7));
}

#[test]
fn missing_values_require_materialization_but_zero_is_valid() {
  let s = Column::from_cells("n", &[Cell::Number(Int(0)), Cell::Null], None).unwrap();
  assert_eq!(s.null_count(), 1);
  assert!(s.to_numpy(false, false).is_err());
  let a = s.to_numpy(false, true).unwrap();
  assert_eq!(a.dtype(), DType::F64);
  assert!(a.get(&[-1]).unwrap().float().is_nan());
  assert_eq!(a.get(&[0]).unwrap(), Float(0.0));
  let empty = Column::from_cells("x", &[], Some("int32")).unwrap();
  assert_eq!(empty.to_numpy(false, false).unwrap().size(), 0);
}

#[test]
fn plans_are_reusable_and_do_not_evaluate_missing_columns_before_collect() {
  let s = Column::from_cells(
    "name",
    &[Cell::Text("ß"), Cell::Text("a"), Cell::Text("ß")],
    None,
  )
  .unwrap();
  let n = Column::from_cells(
    "value",
    &[Cell::Number(Int(3)), Cell::Null, Cell::Number(Int(1))],
    None,
  )
  .unwrap();
  let f = Frame::new(&[&s, &n]).unwrap();
  let value = Expression::column("value");
  let plan = f.lazy().filter(&value.unary("is_not_null").unwrap());
  let grouped = plan.aggregate(
    &[&Expression::column("name")],
    &[&value.unary("sum").unwrap().alias("total")],
  );
  for engine in ["streaming", "in-memory"] {
    let out = grouped.collect(engine).unwrap();
    assert_eq!(out.shape(), (1, 2));
    assert_eq!(
      out.column("total").unwrap().get(0).unwrap(),
      Cell::Number(Int(4))
    );
    assert_eq!(out.column("name").unwrap().get(0).unwrap(), Cell::Text("ß"));
  }
  assert_eq!(f.shape(), (3, 2));
  let missing = plan.select(&[&Expression::column("missing")]);
  assert!(matches!(missing.collect("auto"), Err(Error::Key(_))));
  assert!(matches!(f.column("missing"), Err(Error::Key(_))));
  assert!(matches!(f.name(4), Err(Error::Index)));
}

#[test]
fn one_column_snapshot_in_logical_order_preserves_dtype_and_values() {
  for dtype in [
    DType::U8,
    DType::U32,
    DType::U64,
    DType::I32,
    DType::I64,
    DType::F32,
    DType::F64,
  ] {
    let a = Array::arange(1, 7, 1, dtype)
      .unwrap()
      .slice(0, None, None, -2)
      .unwrap();
    let s = Column::from_array("x", &a).unwrap();
    let b = s.to_numpy(false, false).unwrap();
    assert_eq!(a.dtype(), b.dtype());
    assert_eq!(a.numbers(), b.numbers());
    assert!(!a.shares_memory(&b));
    assert!(b.shares_memory(&s.to_numpy(false, false).unwrap()));
  }
}

#[test]
fn deferred_batches_preserve_typed_host_errors_and_return_schema() {
  use std::num::ParseIntError;
  let s = Column::from_cells("n", &[Cell::Number(Int(4))], None).unwrap();
  let f = Frame::new(&[&s]).unwrap();
  let x = Expression::column("n");
  let bad = x
    .map_batches("Int64", true, |s| {
      "invalid".parse::<i32>()?;
      Ok::<_, ParseIntError>(s)
    })
    .unwrap();
  let failed = f.lazy().select(&[&bad]);
  let identity = x
    .map_batches("Int64", true, Ok::<_, ParseIntError>)
    .unwrap();
  let valid = f.lazy().select(&[&identity]);
  for engine in ["auto", "streaming"] {
    let err = failed.collect(engine).unwrap_err();
    assert!(err.callback_error::<ParseIntError>().is_some());
    assert!(valid.collect(engine).unwrap().equals(&f, true));
  }
  let wrong = x
    .map_batches("String", true, Ok::<_, ParseIntError>)
    .unwrap();
  assert!(f.lazy().select(&[&wrong]).collect("auto").is_err());
}

#[test]
fn convert_chunked_columns_to_both_orders_with_one_null() {
  let x = Column::from_cells("a", &[Cell::Number(Int(2)), Cell::Null], Some("UInt8")).unwrap();
  let y = Column::from_cells(
    "b",
    &[Cell::Number(Int(4)), Cell::Number(Int(8))],
    Some("UInt32"),
  )
  .unwrap();
  assert_eq!(x.to_numpy(false, true).unwrap().dtype(), DType::F32);
  assert_eq!(y.to_numpy(false, false).unwrap().dtype(), DType::U32);
  let f = Frame::new(&[&x, &y]).unwrap();
  let f = Frame::concat(&[&f, &f], false).unwrap();
  for (order, strides) in [("c", [16, 8]), ("fortran", [8, 32])] {
    let a = f.to_numpy(order, false, true).unwrap();
    assert_eq!(a.dtype(), DType::F64);
    assert_eq!(a.byte_strides().unwrap(), strides);
    assert_eq!(a.get(&[2, 0]).unwrap(), Float(2.));
    assert!(a.get(&[1, 0]).unwrap().float().is_nan());
    assert_eq!(a.get(&[3, 1]).unwrap(), Float(8.));
    assert!(f.to_numpy(order, false, false).is_err());
  }
}
