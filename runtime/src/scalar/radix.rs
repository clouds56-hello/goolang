//! Parse signed integers in blocks. A leading zero may still introduce
//! a prefix at the start of the following block.

use super::{BigInt, Kind, MAX_BYTES, Op, Result, S, TOO_LARGE, convert::decimal_char};
use num_bigint::{BigUint, Sign};
use num_traits::{Signed, ToPrimitive};

const INVALID: &str = "invalid integer for the given base";
const BASE: &str = "integer base must be 0 or between 2 and 36";
const OUTSIDE: &str = "integer outside the i32 range";

impl Op {
  pub fn bits_per_digit(self) -> Option<u32> {
    match self {
      Self::Bin => Some(1),
      Self::Oct => Some(3),
      Self::Hex => Some(4),
      _ => None,
    }
  }
}

pub(super) fn format(n: BigInt, op: Op) -> Result<String> {
  let width = op.bits_per_digit().ok_or(INVALID)?;
  let room = MAX_BYTES - 2 - usize::from(n.is_negative());
  if n.bits() > room as u64 * u64::from(width) {
    return Err(TOO_LARGE);
  }
  Ok(match op {
    Op::Bin => format!("{n:#b}"),
    Op::Oct => format!("{n:#o}"),
    Op::Hex => format!("{n:#x}"),
    _ => unreachable!(),
  })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
  Start,
  Sign,
  Zero,
  Prefix,
  Digit,
  Separator,
  End,
}

pub(crate) struct Reader {
  base: u32,
  result: Kind,
  negative: bool,
  state: State,
  digits: Vec<u8>,
}

impl Reader {
  pub(super) fn parse(input: S, base: Option<S>, result: Kind) -> Result<S> {
    let mut reader = Self::new(base.unwrap_or(S::I32(10)), result)?;
    match input {
      S::Str(text) => reader.push(text.as_bytes(), true)?,
      S::Bytes(data) => reader.push(&data, false)?,
      _ => return Err(INVALID),
    }
    reader.finish()
  }

  pub(crate) fn new(base: S, result: Kind) -> Result<Self> {
    let base = match base {
      S::I32(n) => n.to_u32(),
      S::Int(n) => n.to_u32(),
      _ => None,
    };
    let Some(base @ (0 | 2..=36)) = base else {
      return Err(BASE);
    };
    Ok(Self {
      base,
      result,
      negative: false,
      state: State::Start,
      digits: Vec::new(),
    })
  }

  pub(crate) fn push(&mut self, data: &[u8], text: bool) -> Result<()> {
    if data.is_ascii() {
      for &b in data {
        self.read(char::from(b))?;
      }
    } else if text {
      for c in str::from_utf8(data).map_err(|_| INVALID)?.chars() {
        self.read(c)?;
      }
    } else {
      return Err(INVALID);
    }
    Ok(())
  }

  fn read(&mut self, c: char) -> Result<()> {
    use State::*;
    if c.is_whitespace() {
      self.state = match self.state {
        Start => Start,
        Digit | Zero | End => End,
        _ => return Err(INVALID),
      };
      return Ok(());
    }
    if self.state == End {
      return Err(INVALID);
    }
    let c = decimal_char(c).map_err(|_| INVALID)?;
    if self.state == Start && matches!(c, '-' | '+') {
      self.negative = c == '-';
      self.state = Sign;
      return Ok(());
    }
    if c == '_' && matches!(self.state, Zero | Prefix | Digit) {
      self.state = Separator;
      return Ok(());
    }
    if self.state == Zero {
      let prefix = match c {
        'x' | 'X' => 16,
        'o' | 'O' => 8,
        'b' | 'B' => 2,
        _ => 0,
      };
      if prefix != 0 && (self.base == 0 || self.base == prefix) {
        self.base = prefix;
        self.state = Prefix;
        return Ok(());
      }
    }
    if matches!(self.state, Start | Sign) {
      if c == '0' {
        self.state = Zero;
        return Ok(());
      }
      if self.base == 0 {
        self.base = 10;
      }
    }

    // An unprefixed leading zero in base zero permits only more zeros.
    self.state = Digit;
    if c == '0' && self.digits.is_empty() {
      return Ok(());
    }
    if self.base == 0 {
      return Err(INVALID);
    }
    let digit = c.to_digit(self.base).ok_or(INVALID)?;
    // Each digit after the first adds at least floor(log2(base)) bits.
    let limit = if self.result == Kind::I32 {
      32
    } else {
      MAX_BYTES * 8
    };
    if self.digits.len() * self.base.ilog2() as usize >= limit {
      return Err(if self.result == Kind::I32 {
        OUTSIDE
      } else {
        TOO_LARGE
      });
    }
    self.digits.push(digit as u8);
    Ok(())
  }

  pub(crate) fn finish(mut self) -> Result<S> {
    if !matches!(self.state, State::Zero | State::Digit | State::End) {
      return Err(INVALID);
    }
    let sign = if self.negative {
      Sign::Minus
    } else {
      Sign::Plus
    };
    let value = if self.digits.is_empty() {
      BigInt::ZERO
    } else if self.base.is_power_of_two() {
      // Reverse in place so the bit packer can use the existing buffer.
      self.digits.reverse();
      BigInt::from_radix_le(sign, &self.digits, self.base).ok_or(INVALID)?
    } else {
      grouped(&self.digits, self.base, sign).ok_or(INVALID)?
    };
    if self.result == Kind::I32 {
      Ok(S::I32(value.to_i32().ok_or(OUTSIDE)?))
    } else {
      Ok(S::Int(value))
    }
  }
}

// For long inputs, combine equal-width groups from the right. Doubling
// the width each round needs one shared power of the base per level.
fn grouped(digits: &[u8], base: u32, sign: Sign) -> Option<BigInt> {
  const WIDTH: usize = 1024;
  if digits.len() <= WIDTH {
    return BigInt::from_radix_be(sign, digits, base);
  }
  let mut rows = digits
    .rchunks(WIDTH)
    .map(|part| BigUint::from_radix_be(part, base))
    .collect::<Option<Vec<_>>>()?;
  let mut factor = BigUint::from(base).pow(WIDTH as u32);
  loop {
    let mut next = Vec::with_capacity(rows.len().div_ceil(2));
    let mut parts = rows.into_iter();
    while let Some(mut low) = parts.next() {
      if let Some(high) = parts.next() {
        low += high * &factor;
      }
      next.push(low);
    }
    if next.len() == 1 {
      return Some(BigInt::from_biguint(sign, next.pop()?));
    }
    rows = next;
    factor = &factor * &factor;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn block_boundaries_can_split_prefixes_signs_and_digits() {
    for (source, base, expected) in [
      ("  +0x_fF \n", 0, 255),
      ("-０B_1_0_१", 2, -5),
      ("0_0_0", 0, 0),
      ("0b10", 16, 0xb10),
      ("-0O_17", 8, -15),
      ("-zZ", 36, -1295),
      ("0_0_1", 10, 1),
    ] {
      for at in (0..=source.len()).filter(|&i| source.is_char_boundary(i)) {
        let mut reader = Reader::new(S::I32(base), Kind::I32).unwrap();
        reader.push(&source.as_bytes()[..at], true).unwrap();
        reader.push(&source.as_bytes()[at..], true).unwrap();
        assert_eq!(reader.finish(), Ok(S::I32(expected)));
      }
    }
    for s in [
      "+", "- 0", "0x", "_1", "0_o1", "0_1", "00X1", "0b__0", "0x+1", "0x_0_", "1 0", "1\0", "0o8",
      "0xＦ", "42\u{1c}",
    ] {
      assert_eq!(
        Reader::parse(S::Str(s.into()), Some(S::I32(0)), Kind::Int),
        Err(INVALID),
        "{s:?}"
      );
    }
  }

  #[test]
  fn grouped_digits_keep_short_leading_blocks_and_zero_runs() {
    for base in [3, 7, 10, 17, 27, 36] {
      let mut digits: Vec<u8> = (0..8193).map(|i| (i % base) as u8).collect();
      digits[0] = 1;
      digits[1024..3072].fill(0);
      for n in [1023, 1024, 1025, 2048, 2049, 4097, 8192, 8193] {
        let input = &digits[..n];
        assert_eq!(
          grouped(input, base, Sign::Minus),
          BigInt::from_radix_be(Sign::Minus, input, base),
          "{base}, {n} digits"
        );
      }
    }
  }

  #[test]
  fn signed_values_parse_in_every_base() {
    for base in 2..=36 {
      for shift in [0, 31, 63, 64, 73, 127, 513, 4097] {
        let n = (BigInt::from(1) << shift as usize) - 1u32;
        for value in [&n, &-n.clone()] {
          let text = value.to_str_radix(base).to_ascii_uppercase();
          let input = S::Bytes(text.into_bytes());
          let parsed = Reader::parse(input, Some(S::Int(base.into())), Kind::Int);
          assert_eq!(parsed, Ok(S::Int(value.clone())));
        }
      }
    }
  }
}
