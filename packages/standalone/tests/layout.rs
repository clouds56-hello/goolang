use goo_science::{Array, DType, Error, Number::*};

fn range(n: i32) -> Array {
  Array::arange(0, n, 1, DType::I64).unwrap()
}

#[test]
fn reshaping_affine_views_preserves_aliasing_even_in_reverse() {
  let a = range(24);
  let reversed = a.slice(0, None, None, -2).unwrap();
  let b = reversed.reshape(&[2, -1, 3], "C").unwrap();
  assert_eq!(b.shape(), [2, 2, 3]);
  assert_eq!(b.byte_strides().unwrap(), [-96, -48, -16]);
  b.set(&[1, 0, -1], Int(100)).unwrap();
  assert_eq!(a.get(&[7]).unwrap(), Int(100));
  assert!(a.shares_memory(&b));
  let flat = b.ravel("K").unwrap();
  assert!(!flat.shares_memory(&a));
  assert_eq!(flat.numbers(), reversed.numbers());
}

#[test]
fn holes_between_rows_block_flattening_but_allow_splitting_axes() {
  let a = range(24).reshape(&[4, 6], "C").unwrap();
  let b = a.slice(1, Some(1), Some(5), 1).unwrap();
  let c = b.reshape(&[2, 2, 2, 2], "C").unwrap();
  assert!(b.shares_memory(&c));
  assert_eq!(c.get(&[0, 1, 1, 1]).unwrap(), Int(10));
  let flat = c.reshape(&[-1], "C").unwrap();
  assert!(!flat.shares_memory(&a));
  assert_eq!(flat.numbers(), b.numbers());
  assert!(
    b.transpose()
      .reshape(&[4, 2, 2], "F")
      .unwrap()
      .shares_memory(&a)
  );
}

#[test]
fn memory_order_and_disjoint_views() {
  let a = range(12).reshape(&[3, 4], "C").unwrap();
  let evens = a.slice(1, None, None, 2).unwrap();
  let odds = a.slice(1, Some(1), None, 2).unwrap();
  assert!(!evens.shares_memory(&odds.transpose()));
  assert!(evens.shares_memory(&a.row(1).unwrap().slice(0, None, None, -1).unwrap()));
  assert!(!a.shares_memory(&a.slice(0, Some(2), Some(1), 1).unwrap()));
  assert!(!a.row(0).unwrap().shares_memory(&a.row(1).unwrap()));
  let b = evens.transpose();
  assert_eq!(b.copy("K").unwrap().byte_strides().unwrap(), [8, 16]);
  assert_eq!(b.ravel("K").unwrap().numbers(), evens.numbers());
  assert_eq!(b.ravel("C").unwrap().numbers(), b.numbers());
}

#[test]
fn invalid_shapes_and_axes_do_not_reach_buffer_access() {
  let a = range(12);
  assert!(matches!(a.reshape(&[-1, -1], "C"), Err(Error::Value(_))));
  assert!(matches!(a.permute(&[2]), Err(Error::Index)));
  assert!(matches!(a.slice(0, None, None, 0), Err(Error::Value(_))));
  assert!(matches!(a.get(&[i32::MIN]), Err(Error::Index)));
  assert!(matches!(a.set(&[12], Int(1)), Err(Error::Index)));
  assert!(matches!(
    Array::full(&[i32::MAX, 2], Int(0), DType::F64),
    Err(Error::Overflow)
  ));
  let empty = range(0);
  assert!(empty.reshape(&[0, -1], "C").is_err());
  assert_eq!(empty.reshape(&[2, -1], "C").unwrap().shape(), [2, 0]);
}

#[test]
fn a_new_axis_can_span_parts_of_two_old_axes() {
  let a = range(18).reshape(&[2, 9], "C").unwrap();
  let b = a
    .slice(1, None, None, -3)
    .unwrap()
    .slice(0, None, None, -1)
    .unwrap()
    .transpose();
  let c = b.reshape(&[2, 3], "F").unwrap();
  assert_eq!(c.numbers(), [17, 11, 5, 14, 8, 2].map(Int));
  assert!(a.shares_memory(&c));
}

#[test]
fn strided_boolean_masks_copy_values_and_keep_trailing_axes() {
  use goo_science::{Binary, Compare};
  let x = range(24).reshape(&[3, 2, 4], "C").unwrap();
  let mask = range(6)
    .reshape(&[3, 2], "C")
    .unwrap()
    .scalar(Int(3), Binary::Compare(Compare::Ge), false)
    .unwrap()
    .slice(0, None, None, -1)
    .unwrap();
  let selected = x.masked(&mask).unwrap();
  assert_eq!(selected.shape(), &[3, 4]);
  assert!(!selected.shares_memory(&x));
  assert_eq!(selected.get(&[2, 0]).unwrap(), Int(12));
  x.assign_masked(&mask, &range(4)).unwrap();
  assert_eq!(x.get(&[1, 1, 3]).unwrap(), Int(3));
  assert_eq!(x.get(&[1, 0, 0]).unwrap(), Int(8));
  let bad = x.assign_masked(&mask, &range(3));
  assert!(matches!(bad, Err(Error::Value(_))));
  assert_eq!(x.get(&[1, 1, 3]).unwrap(), Int(3));
  assert!(matches!(x.masked(&x), Err(Error::Type(_))));
}

#[test]
fn masked_assignment_reads_each_aliased_source_before_writing() {
  let flags =
    Array::from_numbers(vec![3], DType::Bool, [Bool(true), Bool(false), Bool(true)]).unwrap();
  let x = range(3);
  let reversed = x.slice(0, None, None, -2).unwrap();
  x.assign_masked(&flags, &reversed).unwrap();
  assert_eq!(x.numbers(), [Int(2), Int(1), Int(0)]);
  flags.fill_masked(&flags, Bool(false)).unwrap();
  assert_eq!(flags.numbers(), [Bool(false); 3]);
  assert_eq!(x.masked(&flags).unwrap().shape(), &[0]);
}

#[test]
fn joins_interleave_mixed_width_runs_without_changing_view_order() {
  use goo_science::Join;
  let x = range(12).reshape(&[3, 4], "C").unwrap();
  let rev = x.slice(1, None, None, -2).unwrap();
  let first = x.slice(1, None, Some(1), 1).unwrap();
  let empty = x.slice(1, None, Some(0), 1).unwrap();
  let joined = Array::join(&[&first, &empty, &rev], Join::Concatenate, Some(1)).unwrap();
  assert_eq!(joined.shape(), &[3, 3]);
  assert_eq!(joined.numbers(), [0, 3, 1, 4, 7, 5, 8, 11, 9].map(Int));
  let flat = Array::join(&[&first, &empty, &rev], Join::Concatenate, None).unwrap();
  assert_eq!(flat.numbers(), [0, 4, 8, 3, 1, 7, 5, 11, 9].map(Int));
  let float = rev.astype(DType::F32, true).unwrap();
  let stacked = Array::join(&[&rev, &float], Join::Stack, Some(-1)).unwrap();
  assert_eq!(stacked.shape(), &[3, 2, 2]);
  assert_eq!(stacked.get(&[2, 1, 1]).unwrap(), Float(9.));
  assert!(!stacked.shares_memory(&x));
  let zero = Array::full(&[3, 2], Float(-0.), DType::F64).unwrap();
  assert!(zero.get(&[0, 1]).unwrap().float().is_sign_negative());
  zero.assign(&first).unwrap();
  assert_eq!(zero.numbers(), [0., 0., 4., 4., 8., 8.].map(Float));
}
