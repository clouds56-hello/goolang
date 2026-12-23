//! Round exact ratios to multiples of a power of ten. The only binary64
//! conversion after the rounding decision is that of the selected value.

use super::{BigInt, Result, S};
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, Signed, ToPrimitive};

fn nearest(value: BigInt, unit: &BigInt) -> BigInt {
  let (q, remainder) = value.div_mod_floor(unit);
  let twice = remainder << 1usize;
  if twice > *unit || (twice == *unit && q.is_odd()) {
    q + 1
  } else {
    q
  }
}

fn integer(n: BigInt, digits: i32) -> BigInt {
  if digits >= 0 {
    return n;
  }
  let places = digits.unsigned_abs();
  // 10^k > 2^(3k). If 3k exceeds the bit length, even half
  // of one unit exceeds the magnitude of the input.
  if u64::from(places) > n.bits() / 3 {
    return BigInt::ZERO;
  }
  let unit = BigInt::from(10u8).pow(places);
  nearest(n, &unit) * unit
}

fn float(bits: u64, digits: i32) -> Result<S> {
  let x = f64::from_bits(bits);
  if !x.is_finite() || x == 0.0 || digits > 323 {
    return Ok(S::Float(bits));
  }
  if digits < -308 {
    return Ok(S::float(0.0_f64.copysign(x)));
  }
  if digits == 0 {
    return Ok(S::float(x.round_ties_even()));
  }
  let (n, d) = BigRational::from_float(x.abs()).unwrap().into_raw();
  let scale = BigInt::from(10u8).pow(digits.unsigned_abs());
  let rounded = if digits > 0 {
    BigRational::new_raw(nearest(n * &scale, &d), scale)
  } else {
    BigRational::from_integer(nearest(n, &(d * &scale)) * scale)
  };
  let value = rounded
    .to_f64()
    .filter(|v| v.is_finite())
    .ok_or(super::errors::ROUND_RANGE)?;
  Ok(S::float(value.copysign(x)))
}

impl S {
  pub(super) fn round(self, precision: Option<Self>) -> Result<Self> {
    let digits = match precision {
      None | Some(S::None) => {
        return match self {
          S::Float(bits) => {
            let x = f64::from_bits(bits);
            BigInt::from_f64(x.round_ties_even())
              .map(S::Int)
              .ok_or_else(|| {
                if x.is_infinite() {
                  super::errors::INFINITE_ROUND
                } else {
                  "cannot round a nonfinite float to int"
                }
              })
          }
          value => value.into_int().map(S::Int),
        };
      }
      Some(S::I32(n)) => n,
      Some(S::Int(n)) => n
        .to_i32()
        .unwrap_or_else(|| if n.is_negative() { i32::MIN } else { i32::MAX }),
      _ => return Err("invalid rounding precision"),
    };
    match self {
      S::Float(bits) => float(bits, digits),
      value => Ok(S::Int(integer(value.into_int()?, digits))),
    }
  }
}
