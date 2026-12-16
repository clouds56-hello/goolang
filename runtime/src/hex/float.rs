//! A binary64 has 53 significant bits. Keep at least 61 once any
//! digit is dropped, then round at the final exponent exactly once.

use super::{Result, digit, space};
use std::iter::Peekable;

const INVALID: &str = "invalid hexadecimal float";
const OVERFLOW: &str = "hexadecimal float outside the finite range";
const SIGN: u64 = 1 << 63;
const INF: u64 = f64::INFINITY.to_bits();

pub(crate) fn encode(bits: u64) -> String {
  let sign = if bits & SIGN != 0 { "-" } else { "" };
  let raw = bits & !SIGN;
  match raw {
    0 => format!("{sign}0x0.0p+0"),
    INF => format!("{sign}inf"),
    _ if raw > INF => "nan".into(),
    _ => {
      let exponent = (raw >> 52) as i32;
      let leading = u8::from(exponent != 0);
      let fraction = raw & ((1 << 52) - 1);
      let power = exponent.max(1) - 1023;
      format!("{sign}0x{leading}.{fraction:013x}p{power:+}")
    }
  }
}

fn negative(bytes: &mut Peekable<impl Iterator<Item = u8>>) -> bool {
  bytes.next_if(|b| matches!(b, b'-' | b'+')) == Some(b'-')
}

pub(crate) fn parse(input: impl Iterator<Item = u8>) -> Result<u64> {
  let mut bytes = input.skip_while(|b| space(*b)).peekable();
  let sign = if negative(&mut bytes) { SIGN } else { 0 };
  if matches!(bytes.peek(), Some(b'i' | b'I' | b'n' | b'N')) {
    let mut word = [0; 8];
    let mut n = 0;
    while let Some(c) = bytes.next_if(u8::is_ascii_alphabetic) {
      *word.get_mut(n).ok_or(INVALID)? = c.to_ascii_lowercase();
      n += 1;
    }
    if !bytes.all(space) {
      return Err(INVALID);
    }
    return match &word[..n] {
      b"inf" | b"infinity" => Ok(sign | INF),
      b"nan" => Ok(sign | f64::NAN.to_bits()),
      _ => Err(INVALID),
    };
  }

  let zero = bytes.next_if_eq(&b'0').is_some();
  let mut any = zero && bytes.next_if(|b| matches!(b, b'x' | b'X')).is_none();
  let mut point = false;
  let mut value = 0u64;
  let mut offset = 0i64;
  let mut sticky = false;
  while let Some(&b) = bytes.peek() {
    if b == b'.' && !point {
      point = true;
    } else if let Some(d) = digit(b) {
      any = true;
      if point {
        offset -= 4;
      }
      if value < 1 << 60 {
        value = (value << 4) | u64::from(d);
      } else {
        offset += 4;
        sticky |= d != 0;
      }
    } else {
      break;
    }
    bytes.next();
  }
  if !any {
    return Err(INVALID);
  }
  if bytes.next_if(|b| matches!(b, b'p' | b'P')).is_some() {
    let minus = negative(&mut bytes);
    let mut exp = 0i64;
    if !bytes.peek().is_some_and(u8::is_ascii_digit) {
      return Err(INVALID);
    }
    while let Some(b) = bytes.next_if(u8::is_ascii_digit) {
      exp = exp.saturating_mul(10).saturating_add(i64::from(b - b'0'));
    }
    offset = offset.saturating_add(if minus { -exp } else { exp });
  }
  if !bytes.all(space) {
    return Err(INVALID);
  }
  Ok(sign | rounded(value, offset, sticky)?)
}

fn rounded(value: u64, offset: i64, sticky: bool) -> Result<u64> {
  if value == 0 {
    return Ok(0);
  }
  let top = offset.saturating_add(i64::from(value.bit_width()) - 1);
  if top > 1023 {
    return Err(OVERFLOW);
  }
  if top < -1075 {
    return Ok(0);
  }

  // Normal numbers retain 53 bits. Subnormals use a fixed unit of
  // 2^-1074. At half that unit we may discard all 64 stored bits.
  let unit = (top - 52).max(-1074);
  let shift = unit - offset;
  let significand = if shift <= 0 {
    value << -shift
  } else {
    let kept = value.checked_shr(shift as u32).unwrap_or(0);
    let half = 1u64 << (shift - 1);
    let up = value & half != 0 && (sticky || value & (half - 1) != 0 || kept & 1 != 0);
    kept + u64::from(up)
  };
  // The implicit leading one and a possible rounding carry both add
  // directly to the exponent field. Subnormals start with a zero field.
  let bits = (((unit + 1074) as u64) << 52) + significand;
  (bits < INF).then_some(bits).ok_or(OVERFLOW)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn both_signs_and_every_finite_exponent_round_trip() {
    for sign in [0, SIGN] {
      for exponent in 0..2047u64 {
        for fraction in [0, 1, (1 << 51) - 1, 1 << 51, (1 << 52) - 1] {
          let bits = sign | exponent << 52 | fraction;
          let s = encode(bits);
          assert_eq!(parse(s.bytes()), Ok(bits), "{s}");
        }
      }
    }
    for (word, bits) in [
      ("inf", INF),
      ("-inf", SIGN | INF),
      ("nan", f64::NAN.to_bits()),
    ] {
      assert_eq!(encode(bits), word);
      assert_eq!(parse(word.bytes()), Ok(bits));
    }
    assert_eq!(encode(SIGN | INF | 1), "nan");
  }

  #[test]
  fn rounding_handles_carries_halfway_cases_and_extreme_exponents() {
    let one = 1_f64.to_bits();
    let tiny = f64::MIN_POSITIVE.to_bits();
    for (s, bits) in [
      ("-0p99999999999999999999", SIGN),
      ("-1p-99999999999999999999", SIGN),
      ("-1p-1075", SIGN),
      ("8000000000000000p-1138", 0),
      ("8000000000000001p-1138", 1),
      ("-1.8p-1074", SIGN | 2),
      ("0X.FFFFFFFFFFFFF7P-1022", tiny - 1),
      ("0X.FFFFFFFFFFFFF8P-1022", tiny),
      ("+0x.fffffffffffffcp+0", one),
      ("1.00000000000008", one),
      ("1.00000000000018", one + 2),
      ("1.fffffffffffff7p1023", INF - 1),
    ] {
      assert_eq!(parse(s.bytes()), Ok(bits), "{s}");
    }
    for s in ["1p1024", "1.fffffffffffff8p1023", "-1p99999999999999999999"] {
      assert_eq!(parse(s.bytes()), Err(OVERFLOW));
    }
  }

  #[test]
  fn all_input_is_checked_before_rounding() {
    for s in [
      "",
      "+",
      ".",
      "0x",
      "0x.",
      "p1",
      "+.p1",
      "1..",
      "0x-1",
      " 1 p1",
      "1_p0",
      "1p",
      "1p+",
      "1p.5",
      "1p1024!",
      "1\0",
      "1\u{a0}",
      "２",
      "nan()",
      "Infinity!",
      "Infinities",
      "i",
      "n",
      "n a n",
      "0xinf",
    ] {
      assert_eq!(parse(s.bytes()), Err(INVALID), "{s:?}");
    }
    assert_eq!(parse("\t\n\x0b\x0c\r -iNfIniTy \t".bytes()), Ok(SIGN | INF));
    let zeros = "0".repeat(1_000_000);
    for (s, bits) in [
      (format!("1.00000000000008{zeros}1"), 1_f64.to_bits() + 1),
      (format!("-0x1{zeros}p-4000000"), (-1_f64).to_bits()),
      (format!("0x.{zeros}8p4000001"), 1_f64.to_bits()),
    ] {
      assert_eq!(parse(s.bytes()), Ok(bits));
    }
  }
}
