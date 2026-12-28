use super::*;

release!(free_column, Column);
release!(free_frame, Frame);
release!(free_expression, Expression);
release!(free_plan, Plan);

// Goo separates a homogeneous column's values from the presence mask.
// The empty dtype requests inference, including all-null columns.
object! {
  fn series_new(
    name: *const u8,
    len: usize,
    values: *const f64,
    n: usize,
    strings: *const Text,
    m: usize,
    kinds: *const i32,
    count: usize,
    dtype: *const u8,
    width: usize,
  ) -> Column {
    let name = text!(name, len);
    let dtype = text!(dtype, width);
    let numbers = input!(values, n);
    let strings = input!(strings, m);
    let cells = input!(kinds, count)
      .iter()
      .enumerate()
      .map(|(i, tag)| {
        Ok(match tag {
          0 => Cell::Null,
          1 => Cell::Number(Number::Int(*numbers.get(i).ok_or(Error::Index)? as i128)),
          2 => Cell::Number(Number::Float(*numbers.get(i).ok_or(Error::Index)?)),
          3 => Cell::Text(strings.get(i).ok_or(Error::Index)?.as_str()?),
          4 | 5 => Cell::Boolean(*tag == 5),
          6 => Cell::Number(integer(strings.get(i).ok_or(Error::Index)?.as_str()?)?),
          _ => return Err(Error::Type("invalid scalar tag")),
        })
      })
      .collect::<Result<Vec<_>>>()?;
    Column::from_cells(name, &cells, (!dtype.is_empty()).then_some(dtype))?
  }
}

object! {
  fn series_from_array(name: *const u8, len: usize, values: &Array) -> Column {
    Column::from_array(text!(name, len), values)?
  }
}

#[unsafe(no_mangle)]
extern "C" fn series_name(s: &Column) -> Text {
  Text::from_str(s.name())
}
#[unsafe(no_mangle)]
extern "C" fn series_len(s: &Column) -> i32 {
  s.len() as i32
}
#[unsafe(no_mangle)]
extern "C" fn series_nulls(s: &Column) -> i32 {
  s.null_count() as i32
}

checked! {
  fn series_kind(s: &Column, key: i32) -> i32 {
    match s.get(key)? {
      Cell::Null => 0,
      Cell::Number(Number::Int(_)) => 1,
      Cell::Number(Number::Float(_)) => 2,
      Cell::Text(_) => 3,
      Cell::Boolean(v) | Cell::Number(Number::Bool(v)) => {
        if v {
          5
        } else {
          4
        }
      }
    }
  }
}

checked! {
  fn series_number(s: &Column, key: i32) -> f64 {
    let Cell::Number(n) = s.get(key)? else {
      return Err(Error::Type("expected a number"));
    };
    n.float()
  }
}

checked! {
  fn series_text(s: &Column, key: i32) -> Text {
    let Cell::Text(v) = s.get(key)? else {
      return Err(Error::Type("expected a string"));
    };
    Text::from_str(v)
  }
}

object! {
  fn series_to_numpy(s: &Column, writable: bool, allow_copy: bool) -> Array {
    s.to_numpy(writable, allow_copy)?
  }
}

object! {
  fn frame_new(
    columns: *const &Column,
    n: usize,
    names: *const Text,
    m: usize,
    has_schema: bool,
    orient: *const u8,
    len: usize,
    rows: bool,
    keyed: bool,
  ) -> Frame {
    match text!(orient, len) {
      "" | "row" => (),
      "col" if !rows => (),
      _ => return Err(Error::Value("expected row orientation for tuple input")),
    }
    let names = input!(names, m)
      .iter()
      .map(Text::as_str)
      .collect::<Result<Vec<_>>>()?;
    Frame::with_schema(input!(columns, n), has_schema.then_some(&names), keyed)?
  }
}

#[unsafe(no_mangle)]
extern "C" fn frame_width(f: &Frame) -> i32 {
  f.shape().1 as i32
}
#[unsafe(no_mangle)]
extern "C" fn frame_height(f: &Frame) -> i32 {
  f.shape().0 as i32
}

checked! {
  fn frame_name(f: &Frame, i: i32) -> Text {
    Text::from_str(f.name(i)?)
  }
}

object! {
  fn frame_column(f: &Frame, name: *const u8, n: usize) -> Column {
    f.column(text!(name, n))?
  }
}

object! {
  fn frame_lazy(f: &Frame) -> Plan {
    f.lazy()
  }
}

object! {
  fn frame_to_numpy(
    f: &Frame,
    order: *const u8,
    len: usize,
    writable: bool,
    allow_copy: bool,
  ) -> Array {
    f.to_numpy(text!(order, len), writable, allow_copy)?
  }
}

#[unsafe(no_mangle)]
extern "C" fn frame_write(f: &Frame, path: *const u8, n: usize) -> i32 {
  run(|| f.write_parquet(text!(path, n)))
}

object! {
  fn expression_column(name: *const u8, n: usize) -> Expression {
    Expression::column(text!(name, n))
  }
}
object! {
  fn expression_count() -> Expression {
    Expression::count()
  }
}
object! {
  fn expression_number(value: f64, integer: bool) -> Expression {
    Expression::number(if integer {
      Number::Int(value as i128)
    } else {
      Number::Float(value)
    })
  }
}
object! {
  fn expression_series(s: &Column) -> Expression {
    Expression::from_series(s)
  }
}
object! {
  fn expression_alias(expr: &Expression, name: *const u8, n: usize) -> Expression {
    expr.alias(text!(name, n))
  }
}
object! {
  fn expression_unary(expr: &Expression, op: *const u8, n: usize) -> Expression {
    expr.unary(text!(op, n))?
  }
}
object! {
  fn expression_binary(a: &Expression, b: &Expression, op: *const u8, n: usize) -> Expression {
    a.binary(text!(op, n), b)?
  }
}

object! {
  fn plan_scan(path: *const u8, n: usize) -> Plan {
    Plan::scan_parquet(text!(path, n))?
  }
}

object! {
  fn plan_select(plan: &Plan, exprs: *const &Expression, len: usize, append: bool) -> Plan {
    let columns = input!(exprs, len);
    if append {
      plan.with_columns(columns)
    } else {
      plan.select(columns)
    }
  }
}
object! {
  fn plan_filter(plan: &Plan, expr: &Expression) -> Plan {
    plan.filter(expr)
  }
}
object! {
  fn plan_sort(plan: &Plan, by: *const Text, n: usize, descending: bool) -> Plan {
    let names = input!(by, n)
      .iter()
      .map(Text::as_str)
      .collect::<Result<Vec<_>>>()?;
    plan.sort(&names, descending)
  }
}
object! {
  fn plan_head(plan: &Plan, n: i32) -> Plan {
    plan.head(n)?
  }
}
object! {
  fn plan_aggregate(
    plan: &Plan,
    by: *const &Expression,
    n: usize,
    exprs: *const &Expression,
    len: usize,
  ) -> Plan {
    plan.aggregate(input!(by, n), input!(exprs, len))
  }
}
object! {
  fn plan_collect(plan: &Plan, engine: *const u8, n: usize) -> Frame {
    plan.collect(text!(engine, n))?
  }
}

object! {
  fn expression_text(value: *const u8, n: usize) -> Expression {
    Expression::text(text!(value, n))
  }
}

object! {
  fn plan_join(
    plan: &Plan,
    other: &Plan,
    names: *const Text,
    n: usize,
    how: *const u8,
    m: usize,
  ) -> Plan {
    let keys = input!(names, n)
      .iter()
      .map(Text::as_str)
      .collect::<Result<Vec<_>>>()?;
    plan.join(other, &keys, text!(how, m))?
  }
}

#[unsafe(no_mangle)]
extern "C" fn frame_equals(a: &Frame, b: &Frame, null_equal: bool) -> bool {
  a.equals(b, null_equal)
}

checked! {
  fn series_dtype(s: &Column) -> Text {
    Text::from_str(s.dtype()?)
  }
}

checked! {
  fn series_integer(s: &Column, i: i32) -> Text {
    let Cell::Number(Number::Int(n)) = s.get(i)? else {
      return Err(Error::Type("integer column required"));
    };
    Text::integer(n)
  }
}

object! {
  fn series_cast(s: &Column, name: *const u8, n: usize) -> Column {
    s.cast(text!(name, n))?
  }
}
object! {
  fn series_sub(a: &Column, b: &Column) -> Column {
    a.subtract(b)?
  }
}
object! {
  fn expression_cast(e: &Expression, name: *const u8, n: usize) -> Expression {
    e.cast(text!(name, n))?
  }
}
object! {
  fn frame_concat(frames: *const &Frame, n: usize, rechunk: bool) -> Frame {
    Frame::concat(input!(frames, n), rechunk)?
  }
}
object! {
  fn frame_clear(frame: &Frame) -> Frame {
    frame.clear()
  }
}
object! {
  fn frame_slice(frame: &Frame, offset: i32, length: i32) -> Frame {
    let length = usize::try_from(length).map_err(|_| Error::Value("negative slice length"))?;
    frame.slice(offset, length)
  }
}
