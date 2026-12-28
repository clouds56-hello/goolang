use super::*;

release!(free_array, Array);
release!(free_lstsq, LeastSquares);

fn binary(op: &str) -> Result<Binary> {
  Ok(match op {
    "add" => Binary::Add,
    "sub" => Binary::Subtract,
    "mul" => Binary::Multiply,
    "div" => Binary::Divide,
    "hypot" => Binary::Hypot,
    "gt" => Binary::Compare(Compare::Gt),
    "ge" => Binary::Compare(Compare::Ge),
    "lt" => Binary::Compare(Compare::Lt),
    "le" => Binary::Compare(Compare::Le),
    "eq" => Binary::Compare(Compare::Eq),
    "ne" => Binary::Compare(Compare::Ne),
    "and" => Binary::Compare(Compare::And),
    "or" => Binary::Compare(Compare::Or),
    "xor" => Binary::Compare(Compare::Xor),
    _ => return Err(Error::Unsupported("unknown arithmetic operation")),
  })
}

fn reduction(op: &str) -> Result<Reduction> {
  Ok(match op {
    "sum" => Reduction::Sum,
    "mean" => Reduction::Mean,
    "min" => Reduction::Min,
    "max" => Reduction::Max,
    "any" => Reduction::Any,
    "all" => Reduction::All,
    _ => return Err(Error::Unsupported("unknown reduction")),
  })
}

object! {
  fn array_integers(values: *const i32, len: usize, dtype: *const u8, n: usize) -> Array {
    let dtype = DType::parse(text!(dtype, n))?;
    let values = input!(values, len);
    for &v in values {
      dtype.validate(Number::Int(v as i128))?;
    }
    Array::from_numbers(
      vec![len],
      dtype,
      values.iter().map(|&v| Number::Int(v as i128)),
    )?
  }
}

object! {
  fn array_floats(values: *const f64, len: usize, dtype: *const u8, n: usize) -> Array {
    Array::from_numbers(
      vec![len],
      DType::parse(text!(dtype, n))?,
      input!(values, len).iter().copied().map(Number::Float),
    )?
  }
}

object! {
  fn array_range(start: i32, stop: i32, step: i32, dtype: *const u8, n: usize) -> Array {
    Array::arange(start, stop, step, DType::parse(text!(dtype, n))?)?
  }
}

object! {
  fn array_full(dims: *const i32, len: usize, value: f64, dtype: *const u8, n: usize) -> Array {
    Array::full(
      input!(dims, len),
      Number::Float(value),
      DType::parse(text!(dtype, n))?,
    )?
  }
}

#[unsafe(no_mangle)]
extern "C" fn array_ndim(array: &Array) -> i32 {
  array.ndim() as i32
}

#[unsafe(no_mangle)]
extern "C" fn array_size(array: &Array) -> i32 {
  array.size() as i32
}

#[unsafe(no_mangle)]
extern "C" fn array_dtype(array: &Array) -> Text {
  Text::from_str(array.dtype().name())
}

#[unsafe(no_mangle)]
extern "C" fn array_writable(array: &Array) -> bool {
  array.writable()
}

#[unsafe(no_mangle)]
extern "C" fn array_shares(a: &Array, b: &Array) -> bool {
  a.shares_memory(b)
}

checked! {
  fn array_dim(array: &Array, axis: i32) -> i32 {
    array.shape()[crate::array::index(array.ndim(), axis)?] as i32
  }
}

checked! {
  fn array_get(array: &Array, keys: *const i32, n: usize) -> f64 {
    array.get(input!(keys, n))?.float()
  }
}

#[unsafe(no_mangle)]
extern "C" fn array_set(array: &Array, keys: *const i32, n: usize, value: f64) -> i32 {
  run(|| array.set(input!(keys, n), Number::Float(value)))
}

object! {
  fn array_row(array: &Array, i: i32) -> Array {
    array.row(i)?
  }
}

object! {
  fn array_slice(
    array: &Array,
    axis: i32,
    start: i32,
    has_start: bool,
    stop: i32,
    has_stop: bool,
    step: i32,
  ) -> Array {
    array.slice(
      axis,
      has_start.then_some(start),
      has_stop.then_some(stop),
      step,
    )?
  }
}

object! {
  fn array_transpose(array: &Array) -> Array {
    array.transpose()
  }
}

object! {
  fn array_copy(array: &Array, order: *const u8, n: usize) -> Array {
    array.copy(text!(order, n))?
  }
}

object! {
  fn array_reshape(
    array: &Array,
    dims: *const i32,
    len: usize,
    order: *const u8,
    n: usize,
  ) -> Array {
    array.reshape(input!(dims, len), text!(order, n))?
  }
}

object! {
  fn array_ravel(array: &Array, order: *const u8, n: usize) -> Array {
    array.ravel(text!(order, n))?
  }
}

checked! {
  fn array_matches(array: &Array, dtype: *const u8, len: usize) -> bool {
    array.dtype() == DType::parse(text!(dtype, len))?
  }
}

object! {
  fn array_cast(array: &Array, dtype: *const u8, len: usize) -> Array {
    array.astype(DType::parse(text!(dtype, len))?, true)?
  }
}

object! {
  fn array_join(
    arrays: *const &Array,
    count: usize,
    mode: *const u8,
    n: usize,
    axis: i32,
    flatten: bool,
  ) -> Array {
    let mode = match text!(mode, n) {
      "stack" => Join::Stack,
      "concat" => Join::Concatenate,
      "columns" => Join::Columns,
      _ => return Err(Error::Value("unknown join mode")),
    };
    Array::join(input!(arrays, count), mode, (!flatten).then_some(axis))?
  }
}

object! {
  fn array_binary(a: &Array, b: &Array, op: *const u8, len: usize) -> Array {
    a.binary(b, binary(text!(op, len))?)?
  }
}

object! {
  fn array_scalar(
    a: &Array,
    value: f64,
    integer: bool,
    op: *const u8,
    len: usize,
    reversed: bool,
  ) -> Array {
    let n = if integer {
      Number::Int(value as i128)
    } else {
      Number::Float(value)
    };
    a.scalar(n, binary(text!(op, len))?, reversed)?
  }
}

checked! {
  fn array_reduce_all(a: &Array, op: *const u8, n: usize) -> f64 {
    a.reduce(reduction(text!(op, n))?, None)?.get(&[])?.float()
  }
}

object! {
  fn array_reduce(a: &Array, op: *const u8, n: usize, axis: i32) -> Array {
    a.reduce(reduction(text!(op, n))?, Some(axis))?
  }
}

checked! {
  fn vector_dot(a: &Array, b: &Array) -> f64 {
    if a.ndim() != 1 || b.ndim() != 1 {
      return Err(Error::Value("dot expects vectors"));
    }
    a.product(b)?.get(&[])?.float()
  }
}

object! {
  fn matrix_product(a: &Array, b: &Array) -> Array {
    a.product(b)?
  }
}

object! {
  fn array_solve(a: &Array, b: &Array) -> Array {
    solve(a, b)?
  }
}

object! {
  fn least_squares(a: &Array, b: &Array, cutoff: f64, auto: bool) -> LeastSquares {
    lstsq(a, b, (!auto).then_some(cutoff))?
  }
}

object! {
  fn least_squares_part(result: &LeastSquares, which: i32) -> Array {
    match which {
      0 => result.coefficients.clone(),
      1 => result.residuals.clone(),
      2 => result.singular.clone(),
      _ => return Err(Error::Index),
    }
  }
}

#[unsafe(no_mangle)]
extern "C" fn least_squares_rank(result: &LeastSquares) -> i32 {
  result.rank as i32
}

object! {
  fn array_linspace(
    start: f64,
    stop: f64,
    count: i32,
    endpoint: bool,
    dtype: *const u8,
    n: usize,
  ) -> Array {
    Array::linspace(start, stop, count, endpoint, DType::parse(text!(dtype, n))?)?
  }
}
object! {
  fn array_eye(rows: i32, cols: i32, diagonal: i32, dtype: *const u8, n: usize) -> Array {
    Array::eye(rows, cols, diagonal, DType::parse(text!(dtype, n))?)?
  }
}
object! {
  fn array_unary(array: &Array, name: *const u8, n: usize) -> Array {
    array.unary(Unary::parse(text!(name, n))?)?
  }
}
object! {
  fn array_permute(array: &Array, axes: *const i32, n: usize) -> Array {
    array.permute(input!(axes, n))?
  }
}
checked! {
  fn array_close(a: &Array, b: &Array, rtol: f64, atol: f64, equal_nan: bool) -> bool {
    a.allclose(b, rtol, atol, equal_nan)?
  }
}
checked! {
  fn array_stride(array: &Array, axis: i32) -> i32 {
    let i = crate::array::index(array.ndim(), axis)?;
    i32::try_from(array.byte_strides()?[i]).map_err(|_| Error::Overflow)?
  }
}

#[unsafe(no_mangle)]
extern "C" fn array_assign(a: &Array, b: &Array) -> i32 {
  run(|| a.assign(b))
}
#[unsafe(no_mangle)]
extern "C" fn array_fill(a: &Array, v: f64) -> i32 {
  run(|| a.fill(Number::Float(v)))
}

object! {
  fn array_big_integers(values: *const Text, len: usize, dtype: *const u8, n: usize) -> Array {
    let dtype = text!(dtype, n);
    let dtype = if dtype.is_empty() {
      None
    } else {
      Some(DType::parse(dtype)?)
    };
    let data = input!(values, len)
      .iter()
      .map(|s| integer(s.as_str()?))
      .collect::<Result<Vec<_>>>()?;
    Array::from_input(vec![len], dtype, data)?
  }
}
checked! {
  fn array_integer(a: &Array, keys: *const i32, n: usize) -> Text {
    let Number::Int(value) = a.get(input!(keys, n))? else {
      return Err(Error::Type("integer dtype required"));
    };
    Text::integer(value)
  }
}

#[unsafe(no_mangle)]
extern "C" fn array_set_integer(
  a: &Array,
  keys: *const i32,
  n: usize,
  value: *const u8,
  len: usize,
) -> i32 {
  run(|| a.set(input!(keys, n), integer(text!(value, len))?))
}

#[unsafe(no_mangle)]
extern "C" fn array_fill_integer(a: &Array, value: *const u8, len: usize) -> i32 {
  run(|| a.fill(integer(text!(value, len))?))
}

object! {
  fn array_integer_scalar(
    a: &Array,
    value: *const u8,
    n: usize,
    op: *const u8,
    len: usize,
  ) -> Array {
    a.scalar(integer(text!(value, n))?, binary(text!(op, len))?, false)?
  }
}

object! {
  fn array_interp(
    x: &Array,
    xp: &Array,
    fp: &Array,
    left: f64,
    has_left: bool,
    right: f64,
    has_right: bool,
  ) -> Array {
    x.interp(xp, fp, has_left.then_some(left), has_right.then_some(right))?
  }
}

object! {
  fn array_filter(a: &Array, mask: &Array) -> Array {
    a.masked(mask)?
  }
}

#[unsafe(no_mangle)]
extern "C" fn array_assign_masked(a: &Array, mask: &Array, values: &Array) -> i32 {
  run(|| a.assign_masked(mask, values))
}

#[unsafe(no_mangle)]
extern "C" fn array_fill_masked(
  a: &Array,
  mask: &Array,
  value: f64,
  digits: *const u8,
  len: usize,
) -> i32 {
  run(|| {
    let n = if len == 0 {
      Number::Float(value)
    } else {
      integer(text!(digits, len))?
    };
    a.fill_masked(mask, n)
  })
}

checked! {
  fn array_bool(a: &Array, keys: *const i32, len: usize) -> bool {
    let Number::Bool(value) = a.get(input!(keys, len))? else {
      return Err(Error::Type("boolean dtype required"));
    };
    value
  }
}
