//! Numeric operations shared by the constant evaluator and Wasm.

use super::{BigInt, MAX_BYTES, Operation as Op, Ordering, Result, S, TOO_LARGE, ZERO};
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};

const MAX_BITS: u64 = MAX_BYTES as u64 * 8;

pub(super) fn fixed(a: i32, op: Op, b: i32) -> Result<S> {
  use Op::*;
  Ok(S::I32(match op {
    Add => a.wrapping_add(b),
    Sub => a.wrapping_sub(b),
    Mul => a.wrapping_mul(b),
    Div | Rem if b == 0 => return Err(ZERO),
    Div => a.checked_div(b).ok_or("division overflow")?,
    Rem => a.wrapping_rem(b),
    Shl => a.wrapping_shl(b as u32),
    Shr => a.wrapping_shr(b as u32),
    BitAnd => a & b,
    BitOr => a | b,
    BitXor => a ^ b,
    _ => return Err("invalid i32 operator"),
  }))
}

pub(super) fn integer(a: BigInt, op: Op, b: BigInt) -> Result<S> {
  use Op::*;
  Ok(S::Int(match op {
    Add => a + b,
    Sub => a - b,
    Mul if a.bits() + b.bits() > MAX_BITS + 1 => return Err(TOO_LARGE),
    Mul => a * b,
    Div | FloorDiv | Rem if b.is_zero() => return Err(ZERO),
    Div if a.is_zero() => return Ok(S::float(if b.is_negative() { -0.0 } else { 0.0 })),
    Div => {
      // Round the ratio once. Converting both operands first can turn
      // a perfectly finite quotient into infinity divided by infinity.
      let n = BigRational::new_raw(a, b)
        .to_f64()
        .filter(|f| f.is_finite())
        .ok_or("integer division result is too large for float")?;
      return Ok(S::float(n));
    }
    FloorDiv => a.div_floor(&b),
    Rem => a.mod_floor(&b),
    Pow if b.is_negative() => return Err("negative integer exponent"),
    Pow if b.is_zero() => 1.into(),
    Pow if a.is_zero() => a,
    Pow if a.bits() == 1 => {
      if b.is_even() {
        a.abs()
      } else {
        a
      }
    }
    Pow => {
      let n = b.to_u32().ok_or(TOO_LARGE)?;
      if (a.bits() - 1).saturating_mul(u64::from(n)) >= MAX_BITS {
        return Err(TOO_LARGE);
      }
      a.pow(n)
    }
    Shr | Shl if b.is_negative() => return Err("negative shift count"),
    Shr if b.to_u64().is_none_or(|n| n >= a.bits()) => {
      if a.is_negative() {
        (-1).into()
      } else {
        0.into()
      }
    }
    Shr => a >> b.to_u32().ok_or(TOO_LARGE)?,
    Shl if a.is_zero() => a,
    Shl => {
      let n = b.to_u32().ok_or(TOO_LARGE)?;
      if a.bits() + u64::from(n) > MAX_BITS {
        return Err(TOO_LARGE);
      }
      a << n
    }
    BitAnd => a & b,
    BitOr => a | b,
    BitXor => a ^ b,
    _ => return Err("invalid integer operator"),
  }))
}

fn modular_power(mut base: BigInt, exponent: BigInt, modulus: BigInt) -> Result<BigInt> {
  if modulus.is_zero() {
    return Err("pow modulus cannot be zero");
  }
  if modulus.bits() == 1 {
    return Ok(BigInt::ZERO);
  }
  if exponent.is_zero() {
    return Ok(BigInt::from(1).mod_floor(&modulus));
  }
  if exponent.is_negative() {
    base = base
      .modinv(&modulus)
      .ok_or("base is not invertible for the given modulus")?;
  } else {
    base %= &modulus;
  }
  // Prefer a small signed representative, especially for -1 modulo a large number.
  if base.bits() + 1 >= modulus.bits() {
    let other = if base.sign() == modulus.sign() {
      &base - &modulus
    } else {
      &base + &modulus
    };
    if other.magnitude() < base.magnitude() {
      base = other;
    }
  }
  if base.bits() <= 1 {
    if !base.is_zero() && exponent.is_even() {
      base = BigInt::from(1);
    }
    return Ok(base.mod_floor(&modulus));
  }
  // Read the magnitude even for a negative exponent. The high bit is already
  // represented by the initial base. Reduce after each square and product.
  let mut value = base.clone();
  for bit in (0..exponent.bits() - 1).rev() {
    value = (&value * &value) % &modulus;
    if exponent.magnitude().bit(bit) {
      value = (value * &base) % &modulus;
    }
  }
  Ok(value.mod_floor(&modulus))
}

// Recover the quotient from the unadjusted remainder. The rounded
// result of 1.0 / 0.1 is 10.0, but its floor quotient is 9.0.
fn float_divmod(a: f64, b: f64) -> Result<(f64, f64)> {
  if b == 0.0 {
    return Err(ZERO);
  }
  let rem = a % b;
  let opposite = rem != 0.0 && (rem < 0.0) != (b < 0.0);
  let q = (a - rem) / b - f64::from(opposite);
  let quotient = if q == 0.0 {
    0.0f64.copysign(a / b)
  } else {
    let floor = q.floor();
    floor + f64::from(q - floor > 0.5)
  };
  let remainder = if rem == 0.0 {
    0.0f64.copysign(b)
  } else if opposite {
    rem + b
  } else {
    rem
  };
  Ok((quotient, remainder))
}

pub(super) fn real(a: f64, op: Op, b: f64) -> Result<S> {
  use Op::*;
  Ok(S::float(match op {
    Add => a + b,
    Sub => a - b,
    Mul => a * b,
    Div if b == 0.0 => return Err(ZERO),
    Div => a / b,
    Rem => float_divmod(a, b)?.1,
    FloorDiv => float_divmod(a, b)?.0,
    _ => return Err("invalid real operator"),
  }))
}

pub(super) fn complex((a, b): (f64, f64), op: Op, (c, d): (f64, f64)) -> Result<S> {
  use Op::*;
  let (re, im) = match op {
    Add => (a + c, b + d),
    Sub => (a - c, b - d),
    Mul => (a * c - b * d, b * c + a * d),
    Div if c == 0.0 && d == 0.0 => return Err(ZERO),
    // Divide through by the larger component first to avoid squaring
    // the real and imaginary parts of a very large or small divisor.
    Div if c.abs() >= d.abs() => {
      let r = d / c;
      let denom = c + d * r;
      ((a + b * r) / denom, (b - a * r) / denom)
    }
    Div => {
      let r = c / d;
      let denom = d + c * r;
      ((a * r + b) / denom, (b * r - a) / denom)
    }
    _ => return Err("invalid complex operator"),
  };
  Ok(S::complex(re, im))
}

impl S {
  pub fn modular_power(self, exponent: Self, modulus: Self) -> Result<Self> {
    super::ModularPower::new(self.kind(), exponent.kind(), modulus.kind())
      .ok_or("three-argument pow requires integers")?;
    let result = modular_power(self.into_int()?, exponent.into_int()?, modulus.into_int()?)?;
    if result.bits() > MAX_BITS {
      return Err(TOO_LARGE);
    }
    Ok(S::Int(result))
  }

  pub fn divmod(self, other: Self) -> Result<(Self, Self)> {
    let op = super::Divmod::new(self.kind(), other.kind()).ok_or("divmod requires real numbers")?;
    if op.component() == super::Kind::Float {
      let (q, r) = float_divmod(self.as_float()?, other.as_float()?)?;
      return Ok((S::float(q), S::float(r)));
    }
    let a = self.into_int()?;
    let b = other.into_int()?;
    if b.is_zero() {
      return Err(ZERO);
    }
    let (q, r) = a.div_mod_floor(&b);
    if q.bits().max(r.bits()) > MAX_BITS {
      return Err(TOO_LARGE);
    }
    Ok((S::Int(q), S::Int(r)))
  }

  pub(super) fn compare(&self, other: &Self) -> Option<Ordering> {
    // Complex ordering is rejected by the checker. A difference in
    // imaginary parts only matters for equality and inequality.
    if self.imaginary() != other.imaginary() {
      return None;
    }
    match (self, other) {
      (S::Int(x), S::I32(y)) => Some(x.cmp(&BigInt::from(*y))),
      (S::I32(_), S::Int(_)) => other.compare(self).map(Ordering::reverse),
      (S::Int(x), S::Float(bits) | S::Complex(bits, _)) => {
        let y = f64::from_bits(*bits);
        if y.is_infinite() {
          return 0.0f64.partial_cmp(&y);
        }
        let integer = BigInt::from_f64(y)?;
        match x.cmp(&integer) {
          Ordering::Equal => 0.0f64.partial_cmp(&y.fract()),
          order => Some(order),
        }
      }
      (S::Float(_) | S::Complex(..), S::Int(_)) => other.compare(self).map(Ordering::reverse),
      (S::Float(_) | S::Complex(..), _) | (_, S::Float(_) | S::Complex(..)) => {
        self.parts().ok()?.0.partial_cmp(&other.parts().ok()?.0)
      }
      _ => Some(self.cmp(other)),
    }
  }

  fn imaginary(&self) -> f64 {
    if let S::Complex(_, im) = self {
      f64::from_bits(*im)
    } else {
      0.0
    }
  }
}
