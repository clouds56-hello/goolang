//! Integer byte conversions use explicit unsigned or two's-complement
//! values. The linear memory representation of a boxed int is independent
//! of the byte order and width selected by a Goolang program.

use super::{BigInt, MAX_BYTES, Result, S, TOO_LARGE};
use num_bigint::Sign;

const OUT_OF_RANGE: &str = "integer does not fit the requested byte representation";

#[derive(Clone, Copy, Debug)]
pub struct IntegerFormat {
  pub(crate) little: bool,
  signed: bool,
}

impl IntegerFormat {
  pub fn new(order: &[u8], signed: bool) -> Result<Self> {
    let little = match order {
      b"big" => false,
      b"little" => true,
      _ => return Err("byte order must be \"big\" or \"little\""),
    };
    Ok(Self { little, signed })
  }

  pub(crate) fn extension(self, high: u8) -> u8 {
    if self.signed && high >= 0x80 { 0xff } else { 0 }
  }

  pub fn encode(self, value: &S, length: i32) -> Result<Vec<u8>> {
    let width = usize::try_from(length).map_err(|_| "negative byte count")?;
    if width > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    let n = match value {
      S::Int(n) => n,
      S::I32(n) => &BigInt::from(*n),
      _ => return Err("to_bytes requires an integer"),
    };
    if n.sign() == Sign::NoSign {
      return Ok(vec![0; width]);
    }
    let negative = n.sign() == Sign::Minus;
    if n.bits() > 8 * width as u64 || (negative && !self.signed) {
      return Err(OUT_OF_RANGE);
    }
    let mut bytes = if self.signed {
      n.to_signed_bytes_le()
    } else {
      n.magnitude().to_bytes_le()
    };
    if bytes.len() > width {
      return Err(OUT_OF_RANGE);
    }
    bytes.resize(width, self.extension(*bytes.last().unwrap()));
    if !self.little {
      bytes.reverse();
    }
    Ok(bytes)
  }

  pub fn decode(self, data: &[u8]) -> Result<S> {
    let value = S::Int(match (self.little, self.signed) {
      (true, true) => BigInt::from_signed_bytes_le(data),
      (false, true) => BigInt::from_signed_bytes_be(data),
      (true, false) => BigInt::from_bytes_le(Sign::Plus, data),
      (false, false) => BigInt::from_bytes_be(Sign::Plus, data),
    });
    if value.size() > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    Ok(value)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_two_byte_pattern_round_trips_in_both_orders_and_signs() {
    for (name, little) in [("big", false), ("little", true)] {
      for signed in [false, true] {
        let format = IntegerFormat::new(name.as_bytes(), signed).unwrap();
        for bits in 0..=u16::MAX {
          let data = if little {
            bits.to_le_bytes()
          } else {
            bits.to_be_bytes()
          };
          let n = if signed {
            i32::from(bits as i16)
          } else {
            i32::from(bits)
          };
          let value = format.decode(&data).unwrap();
          assert_eq!(value, S::Int(n.into()));
          assert_eq!(format.encode(&value, 2).unwrap(), data);
          let fits = if signed {
            i8::try_from(n).is_ok()
          } else {
            u8::try_from(n).is_ok()
          };
          assert_eq!(format.encode(&S::I32(n), 1).is_ok(), fits);
        }
      }
    }
  }

  #[test]
  fn lengths_and_orders_are_checked_even_for_zero() {
    for signed in [false, true] {
      let format = IntegerFormat::new(b"big", signed).unwrap();
      assert_eq!(format.decode(&[]).unwrap(), S::Int(0.into()));
      assert_eq!(format.encode(&S::I32(0), 0).unwrap(), []);
      assert!(format.encode(&S::I32(-1), 0).is_err());
      assert!(format.encode(&S::I32(1), 0).is_err());
      assert!(format.encode(&S::I32(0), -1).is_err());
      assert!(format.encode(&S::I32(0), i32::MAX).is_err());
      assert!(IntegerFormat::new(b"big\0", signed).is_err());
    }
  }
}
