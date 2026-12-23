use super::{BigInt, MAX_BYTES, Op, Result, S, TOO_LARGE, errors};
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};
use std::fmt::Write;

const INVALID_NUMBER: &str = "invalid numeric conversion";

impl S {
  pub(super) fn unary(self, op: Op) -> Result<Self> {
    use Op::*;
    Ok(match (op, self) {
      (Neg, S::I32(v)) => S::I32(v.wrapping_neg()),
      (Neg, S::Int(v)) => S::Int(-v),
      (Neg, S::Float(v)) => S::float(-f64::from_bits(v)),
      (Neg, S::Complex(r, i)) => S::complex(-f64::from_bits(r), -f64::from_bits(i)),
      (Invert, S::I32(v)) => S::I32(!v),
      (Invert, S::Int(v)) => S::Int(!v),
      (BitLength, S::I32(n)) => S::I32(n.unsigned_abs().bit_width() as i32),
      (BitCount, S::I32(n)) => S::I32(n.unsigned_abs().count_ones() as i32),
      (BitLength, S::Int(n)) => S::I32(i32::try_from(n.bits()).map_err(|_| TOO_LARGE)?),
      (BitCount, S::Int(n)) => {
        S::I32(i32::try_from(n.magnitude().count_ones()).map_err(|_| TOO_LARGE)?)
      }
      (Abs, S::Float(v)) => S::float(f64::from_bits(v).abs()),
      (Abs, S::Complex(r, i)) => {
        let (r, i) = (f64::from_bits(r), f64::from_bits(i));
        let magnitude = r.hypot(i);
        if magnitude.is_infinite() && r.is_finite() && i.is_finite() {
          return Err(errors::MAGNITUDE);
        }
        S::float(magnitude)
      }
      (Abs, v) => S::Int(v.into_int()?.abs()),
      (ToI32, v) => S::I32(v.into_int()?.to_i32().ok_or(errors::I32_RANGE)?),
      (ToInt | Numerator, v) => S::Int(v.into_int()?),
      (Denominator, _) => S::Int(1.into()),
      (ToFloat, v) => S::float(v.as_float()?),
      (ToComplex, S::Str(s)) => parse_complex(&s)?,
      (ToComplex, v @ S::Complex(..)) => v,
      (ToComplex, v) => S::complex(v.as_float()?, 0.0),
      (ToBool, v) => S::Bool(v.truth()),
      (Repr, S::Str(s)) => {
        let mut out = String::from("\"");
        for c in s.chars() {
          if let Some(escaped) = escape(c) {
            out.push_str(&escaped);
          } else {
            out.push(c);
          }
          if out.len() >= MAX_BYTES {
            return Err(TOO_LARGE);
          }
        }
        out.push('"');
        S::Str(out)
      }
      (ToStr | Repr, v) => S::Str(v.display()),
      (EscapeAscii, S::Str(text)) => S::Str(escape_ascii(text)?),
      (ToBytes, v @ S::Bytes(_)) => v,
      (ToBytes, v) => {
        let n = v
          .into_int()?
          .to_usize()
          .filter(|n| *n <= MAX_BYTES)
          .ok_or("invalid byte count")?;
        S::Bytes(vec![0; n])
      }
      (IsInteger, S::I32(_) | S::Int(_)) => S::Bool(true),
      (IsInteger, S::Float(bits)) => {
        let value = f64::from_bits(bits);
        S::Bool(value.is_finite() && value.fract() == 0.0)
      }
      (Real | Conjugate, v) if v.kind().real() => v,
      (Imag, v) if v.kind().real() => v.kind().default_value(),
      (Real, S::Complex(r, _)) => S::Float(r),
      (Imag, S::Complex(_, i)) => S::Float(i),
      (Conjugate, S::Complex(r, i)) => S::complex(f64::from_bits(r), -f64::from_bits(i)),
      #[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
      (op, S::Str(text)) if op.case_name().is_some() => {
        S::Str(crate::casing::convert(text, op).ok_or(TOO_LARGE)?)
      }
      (op, S::Bytes(mut bytes)) if op.case_name().is_some() => {
        crate::character::convert_ascii(&mut bytes, op);
        S::Bytes(bytes)
      }
      (Ord, S::Str(s)) => {
        let mut chars = s.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
          return Err(errors::ORD_TEXT);
        };
        S::I32(c as i32)
      }
      (Ord, S::Bytes(bytes)) => {
        let [byte] = bytes.as_slice() else {
          return Err(errors::ORD_BYTES);
        };
        S::I32(i32::from(*byte))
      }
      (Chr, n) => {
        let code = match n {
          S::I32(v) => v.to_u32(),
          S::Int(v) => v.to_u32(),
          _ => None,
        };
        let c = code
          .and_then(char::from_u32)
          .ok_or("chr requires a Unicode scalar value")?;
        S::Str(c.to_string())
      }
      (Encode, S::Str(s)) => S::Bytes(s.into_bytes()),
      (Decode, S::Bytes(b)) => S::Str(String::from_utf8(b).map_err(|_| errors::UTF8)?),
      (IsUtf8, S::Bytes(b)) => S::Bool(std::str::from_utf8(&b).is_ok()),
      (Hex, S::Float(bits)) => S::Str(crate::hex::float::encode(bits)),
      (FloatFromHex, S::Str(s)) => S::Float(crate::hex::float::parse(s.bytes())?),
      (Bin | Oct | Hex, value @ (S::I32(_) | S::Int(_))) => {
        S::Str(super::radix::format(value.into_int()?, op)?)
      }
      (Hex, S::Bytes(b)) => S::Str(crate::hex::encode(&b, None, 1)?),
      (op, S::Str(s)) => S::Bool(op.character_test().ok_or("invalid text test")?.text(&s)),
      (op, S::Bytes(b)) => S::Bool(op.character_test().ok_or("invalid byte test")?.binary(&b)),
      _ => return Err("invalid scalar conversion"),
    })
  }

  pub(super) fn into_int(self) -> Result<BigInt> {
    Ok(match self {
      S::Int(v) => v,
      S::I32(v) => v.into(),
      S::Bool(v) => u8::from(v).into(),
      S::Float(v) => {
        let x = f64::from_bits(v);
        BigInt::from_f64(x).ok_or_else(|| {
          if x.is_infinite() {
            errors::INFINITE_INT
          } else {
            INVALID_NUMBER
          }
        })?
      }
      _ => return Err(INVALID_NUMBER),
    })
  }

  pub(super) fn as_float(&self) -> Result<f64> {
    Ok(match self {
      S::Float(v) => f64::from_bits(*v),
      S::Int(v) => v
        .to_f64()
        .filter(|n| n.is_finite())
        .ok_or(errors::INT_TO_FLOAT)?,
      S::I32(v) => f64::from(*v),
      S::Bool(v) => f64::from(*v),
      S::Str(s) => parse_real(s)?,
      S::Bytes(b) => parse_real(ascii(b)?)?,
      _ => return Err(INVALID_NUMBER),
    })
  }

  pub(super) fn parts(&self) -> Result<(f64, f64)> {
    match self {
      S::Complex(r, i) => Ok((f64::from_bits(*r), f64::from_bits(*i))),
      _ => Ok((self.as_float()?, 0.0)),
    }
  }

  fn truth(&self) -> bool {
    match self {
      S::I32(i) => *i != 0,
      S::Int(i) => !i.is_zero(),
      S::Bool(b) => *b,
      S::Float(n) => f64::from_bits(*n) != 0.0,
      S::Complex(r, i) => f64::from_bits(*r) != 0.0 || f64::from_bits(*i) != 0.0,
      S::Bytes(b) => !b.is_empty(),
      S::Str(s) => !s.is_empty(),
      S::None => false,
    }
  }

  pub(super) fn repeat_count(self, size: usize) -> Result<usize> {
    let count = self.into_int()?;
    if count.is_negative() || size == 0 {
      return Ok(0);
    }
    count
      .to_usize()
      .filter(|n| *n <= MAX_BYTES / size)
      .ok_or(TOO_LARGE)
  }

  pub fn display(&self) -> String {
    match self {
      S::Int(n) => n.to_string(),
      S::I32(n) => n.to_string(),
      S::Bool(b) => b.to_string(),
      S::Str(s) => s.clone(),
      S::Bytes(b) => bytes_text(b),
      S::None => "None".into(),
      S::Float(v) => real_text(f64::from_bits(*v), false),
      S::Complex(r, i) => {
        let re = f64::from_bits(*r);
        let im = f64::from_bits(*i);
        if *r == 0 {
          format!("{}j", real_text(im, true))
        } else {
          let sign = if im.is_sign_negative() && !im.is_nan() {
            '-'
          } else {
            '+'
          };
          format!(
            "({}{}{}j)",
            real_text(re, true),
            sign,
            real_text(im.abs(), true)
          )
        }
      }
    }
  }
}

// The input is a finished Goo representation. Its existing backslashes
// and quotes are significant, so only replace non-ASCII scalars.
fn escape_ascii(text: String) -> Result<String> {
  if text.is_ascii() {
    return Ok(text);
  }
  let mut bytes = 0;
  for c in text.chars() {
    bytes += match c {
      '\0'..='\x7f' => 1,
      '\u{80}'..='\u{ff}' => 4,
      '\u{100}'..='\u{ffff}' => 6,
      _ => 10,
    };
    if bytes > MAX_BYTES {
      return Err(TOO_LARGE);
    }
  }
  let mut out = String::with_capacity(bytes);
  for c in text.chars() {
    match c {
      '\0'..='\x7f' => out.push(c),
      '\u{80}'..='\u{ff}' => write!(out, "\\x{:02x}", u32::from(c)).unwrap(),
      '\u{100}'..='\u{ffff}' => write!(out, "\\u{:04x}", u32::from(c)).unwrap(),
      _ => write!(out, "\\U{:08x}", u32::from(c)).unwrap(),
    }
  }
  Ok(out)
}

fn escape(c: char) -> Option<String> {
  Some(match c {
    '"' => "\\\"".into(),
    '\\' => "\\\\".into(),
    '\n' => "\\n".into(),
    '\r' => "\\r".into(),
    '\t' => "\\t".into(),
    '\0' => "\\0".into(),
    '\u{2028}' | '\u{2029}' => format!("\\u{{{:x}}}", u32::from(c)),
    c if c.is_control() => format!("\\x{:02x}", u32::from(c)),
    _ => return None,
  })
}

/// The CPython emitter shares the runtime's quoted-string escape table.
pub fn text_escapes() -> impl Iterator<Item = (char, String)> {
  ('\0'..='\u{9f}')
    .chain(['\u{2028}', '\u{2029}'])
    .filter_map(|c| escape(c).map(|s| (c, s)))
}

fn ascii(b: &[u8]) -> Result<&str> {
  if !b.is_ascii() {
    return Err(INVALID_NUMBER);
  }
  std::str::from_utf8(b).map_err(|_| INVALID_NUMBER)
}

fn clean(s: &str) -> Result<String> {
  let s = s.trim();
  let normalized;
  let s = if s.is_ascii() {
    s
  } else {
    normalized = s.chars().map(decimal_char).collect::<Result<String>>()?;
    &normalized
  };
  let bytes = s.as_bytes();
  for (i, &byte) in bytes.iter().enumerate() {
    if byte == b'_'
      && (i == 0
        || !bytes[i - 1].is_ascii_digit()
        || !bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
    {
      return Err(INVALID_NUMBER);
    }
  }
  Ok(s.replace('_', ""))
}

pub(super) fn decimal_char(c: char) -> Result<char> {
  if c.is_ascii() {
    return Ok(c);
  }
  let point = u32::from(c);
  let groups = crate::DECIMAL_ZEROES;
  // ASCII zero is the first entry. All non-ASCII characters sort after it.
  let start = groups[groups.partition_point(|&zero| zero <= point) - 1];
  char::from_digit(point - start, 10).ok_or(INVALID_NUMBER)
}

fn parse_real(s: &str) -> Result<f64> {
  clean(s)?.parse().map_err(|_| INVALID_NUMBER)
}

fn parse_complex(s: &str) -> Result<S> {
  let s = s.trim();
  let s = s
    .strip_prefix('(')
    .and_then(|v| v.strip_suffix(')'))
    .unwrap_or(s)
    .trim();
  if s.contains(char::is_whitespace) {
    return Err(INVALID_NUMBER);
  }
  let Some(number) = s.strip_suffix(['j', 'J']) else {
    return Ok(S::complex(parse_real(s)?, 0.0));
  };
  let split = number
    .char_indices()
    .skip(1)
    .find(|(i, c)| matches!(*c, '+' | '-') && !number[..*i].ends_with(['e', 'E']));
  let (real, imag) = if let Some((i, _)) = split {
    (parse_real(&number[..i])?, &number[i..])
  } else {
    (0.0, number)
  };
  let im = match imag {
    "" | "+" => 1.0,
    "-" => -1.0,
    _ => parse_real(imag)?,
  };
  Ok(S::complex(real, im))
}

pub(super) fn real_text(f: f64, complex: bool) -> String {
  if f.is_nan() {
    return "nan".into();
  }
  let mut buf = ryu::Buffer::new();
  let text = buf.format(f);
  if let Some((mantissa, exponent)) = text.split_once('e') {
    let exp = exponent.parse::<i32>().unwrap();
    return format!("{mantissa}e{exp:+03}");
  }
  if f != 0.0 && f.abs() < 1e-4 {
    let digits = text.trim_start_matches('-').trim_start_matches("0.");
    let significant = digits.trim_start_matches('0');
    let exponent = 1 + digits.len() - significant.len();
    let mut out = if f.is_sign_negative() {
      "-".to_owned()
    } else {
      String::new()
    };
    out.push_str(&significant[..1]);
    if significant.len() > 1 {
      out.push('.');
      out.push_str(&significant[1..]);
    }
    return format!("{out}e-{exponent:02}");
  }
  if complex {
    text.strip_suffix(".0").unwrap_or(text).into()
  } else {
    text.into()
  }
}

fn bytes_text(bytes: &[u8]) -> String {
  let quote = if bytes.contains(&b'\'') && !bytes.contains(&b'"') {
    '"'
  } else {
    '\''
  };
  let mut out = format!("b{quote}");
  for &b in bytes {
    match b {
      b'\n' => out.push_str("\\n"),
      b'\r' => out.push_str("\\r"),
      b'\t' => out.push_str("\\t"),
      32..=126 => {
        if b == b'\\' || char::from(b) == quote {
          out.push('\\');
        }
        out.push(char::from(b));
      }
      _ => write!(out, "\\x{b:02x}").unwrap(),
    }
  }
  out.push(quote);
  out
}
