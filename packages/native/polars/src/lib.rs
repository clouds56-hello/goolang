//! Standalone Polars calculations on Goo's read-only i32 columns.
use polars_core::prelude::*;
use std::{panic::catch_unwind, slice};

const SHAPE: i32 = 1;
const EMPTY: i32 = 2;
const POLARS: i32 = 3;
const PANIC: i32 = 4;

fn aggregate(
  output: &mut f64,
  run: impl FnOnce() -> PolarsResult<Option<f64>> + std::panic::UnwindSafe,
) -> i32 {
  match catch_unwind(run) {
    Ok(Ok(Some(value))) => {
      *output = value;
      0
    }
    Ok(Ok(None)) => EMPTY,
    Ok(Err(_)) => POLARS,
    Err(_) => PANIC,
  }
}

/// Compute a Polars median over all values, including negative values.
///
/// # Safety
/// The input must be aligned and readable for `count` elements for the
/// whole call. The output must point to a separate, initialized f64.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn polars_median_i32(
  values: *const i32,
  count: usize,
  output: &mut f64,
) -> i32 {
  if count == 0 {
    return EMPTY;
  }
  // SAFETY: The caller keeps the list rooted and unchanged until return.
  let values = unsafe { slice::from_raw_parts(values, count) };
  aggregate(output, || Ok(Series::new("values".into(), values).median()))
}

fn median_rate(tokens: &[i32], millis: &[i32]) -> PolarsResult<Option<f64>> {
  let batches = df!("tokens" => tokens, "millis" => millis)?;
  let valid = batches.column("tokens")?.i32()?.gt_eq(0) & batches.column("millis")?.i32()?.gt(0);
  let clean = batches.filter(&valid)?;
  let counts = clean.column("tokens")?.cast(&DataType::Float64)?;
  let elapsed = clean.column("millis")?.cast(&DataType::Float64)?;
  let rates = &(counts.f64()? * 1000.0) / elapsed.f64()?;
  Ok(rates.median())
}

/// Compute the median token rate over valid rows.
///
/// # Safety
/// The two inputs must each be aligned and readable for the given
/// element count for the duration of the call. The output must be
/// a separate, initialized f64 disjoint from both inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn polars_median_rate(
  tokens: *const i32,
  token_count: usize,
  millis: *const i32,
  time_count: usize,
  output: &mut f64,
) -> i32 {
  if token_count != time_count {
    return SHAPE;
  }
  if token_count == 0 {
    return EMPTY;
  }
  // SAFETY: The caller keeps both lists rooted and unchanged until return.
  let (tokens, millis) = unsafe {
    (
      slice::from_raw_parts(tokens, token_count),
      slice::from_raw_parts(millis, time_count),
    )
  };
  aggregate(output, || median_rate(tokens, millis))
}
