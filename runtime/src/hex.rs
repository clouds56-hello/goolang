//! Hexadecimal conversion shared by constant evaluation and Wasm.
//! Keep grouping and a pending high digit across input blocks.

pub(crate) mod float;

use crate::scalar::{MAX_BYTES, TOO_LARGE};

type Result<T> = std::result::Result<T, &'static str>;

const DIGITS: &[u8; 16] = b"0123456789abcdef";
const BAD_PAIR: &str = "fromhex requires pairs of ASCII hexadecimal digits";

pub(crate) struct Encoder {
  output: Vec<u8>,
  separator: u8,
  width: usize,
  remaining: usize,
}

impl Encoder {
  pub(crate) fn new(n: usize, sep: Option<&[u8]>, group: i32) -> Result<Self> {
    let separator = match sep {
      None => 0,
      Some([b]) if b.is_ascii() => *b,
      _ => return Err("hex separator must be a single ASCII character"),
    };
    if n > MAX_BYTES / 2 {
      return Err(TOO_LARGE);
    }
    let width = if sep.is_none() || group == 0 {
      n.max(1)
    } else {
      group.unsigned_abs() as usize
    };
    let splits = n.saturating_sub(1) / width;
    let size = n * 2 + splits;
    if size > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    Ok(Self {
      output: Vec::with_capacity(size),
      separator,
      width,
      remaining: if group > 0 { n - splits * width } else { width },
    })
  }

  pub(crate) fn push(&mut self, input: &[u8]) {
    for &byte in input {
      if self.remaining == 0 {
        self.output.push(self.separator);
        self.remaining = self.width;
      }
      self.output.push(DIGITS[usize::from(byte >> 4)]);
      self.output.push(DIGITS[usize::from(byte & 15)]);
      self.remaining -= 1;
    }
  }

  pub(crate) fn finish(self) -> Vec<u8> {
    self.output
  }
}

pub fn encode(input: &[u8], sep: Option<&[u8]>, group: i32) -> Result<String> {
  let mut encoder = Encoder::new(input.len(), sep, group)?;
  encoder.push(input);
  Ok(String::from_utf8(encoder.finish()).expect("ASCII output"))
}

#[derive(Default)]
pub(crate) struct Decoder {
  output: Vec<u8>,
  high: Option<u8>,
}

fn space(b: u8) -> bool {
  matches!(b, b'\t'..=b'\r' | b' ')
}

fn digit(byte: u8) -> Option<u8> {
  match byte {
    b'0'..=b'9' => Some(byte - b'0'),
    b'a'..=b'f' => Some(byte - b'a' + 10),
    b'A'..=b'F' => Some(byte - b'A' + 10),
    _ => None,
  }
}

impl Decoder {
  pub(crate) fn push(&mut self, input: &[u8]) -> Result<()> {
    for &byte in input {
      if space(byte) && self.high.is_none() {
        continue;
      }
      let digit = digit(byte).ok_or(BAD_PAIR)?;
      if let Some(high) = self.high.take() {
        if self.output.len() == MAX_BYTES {
          return Err(TOO_LARGE);
        }
        self.output.push(high << 4 | digit);
      } else {
        self.high = Some(digit);
      }
    }
    Ok(())
  }

  pub(crate) fn finish(self) -> Result<Vec<u8>> {
    self.high.is_none().then_some(self.output).ok_or(BAD_PAIR)
  }
}

pub fn decode(input: &[u8]) -> Result<Vec<u8>> {
  let mut decoder = Decoder::default();
  decoder.push(input)?;
  decoder.finish()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn all_byte_values_round_trip_at_every_chunk_boundary() {
    let bytes: Vec<_> = (0..=255).collect();
    for group in [i32::MIN, -19, -1, 0, 1, 3, 9, i32::MAX] {
      let whole = encode(&bytes, Some(b"\t"), group).unwrap();
      for at in 0..=bytes.len() {
        let mut encoder = Encoder::new(bytes.len(), Some(b"\t"), group).unwrap();
        encoder.push(&bytes[..at]);
        encoder.push(&bytes[at..]);
        assert_eq!(encoder.finish(), whole.as_bytes());
      }
      let mixed = whole.to_ascii_uppercase();
      for at in 0..=mixed.len() {
        let mut decoder = Decoder::default();
        decoder.push(&mixed.as_bytes()[..at]).unwrap();
        decoder.push(&mixed.as_bytes()[at..]).unwrap();
        assert_eq!(decoder.finish().unwrap(), bytes);
      }
    }
  }

  #[test]
  fn only_ascii_whitespace_separates_byte_pairs() {
    for b in 0..=255 {
      let space = matches!(b, 9..=13 | 32);
      assert_eq!(decode(&[b'1', b'F', b, b'A', b'b']).is_ok(), space);
      assert!(decode(&[b'1', b, b'F']).is_err());
      assert_eq!(decode(&[b'1', b]).is_ok(), b.is_ascii_hexdigit());
      assert_eq!(Encoder::new(0, Some(&[b]), 0).is_ok(), b.is_ascii());
    }
    assert!(Encoder::new(usize::MAX, None, 0).is_err());
    assert!(Encoder::new(MAX_BYTES / 2 + 1, None, 1).is_err());
    assert!(Encoder::new(MAX_BYTES / 2, Some(b"-"), 1).is_err());
  }
}
