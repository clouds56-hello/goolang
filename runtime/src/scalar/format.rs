//! A field has a checked presentation and explicit defaults before
//! either target sees it. Width counts scalars. Storage counts bytes.

use super::{Kind, MAX_BYTES, Result, S, TOO_LARGE};

#[cfg(not(target_arch = "wasm32"))]
mod spec;
#[cfg(not(target_arch = "wasm32"))]
pub use spec::FormatSpec;

#[cfg_attr(not(target_arch = "wasm32"), derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
  Left,
  Right,
  Center,
  AfterSign,
}

#[cfg_attr(not(target_arch = "wasm32"), derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldFormat {
  pub kind: Kind,
  pub style: char,
  pub fill: char,
  pub width: u32,
  pub precision: Option<u32>,
  align: Align,
  sign: char,
  alternate: bool,
  group: Option<char>,
}

impl FieldFormat {
  // The evaluator receives four immediates and the field's value.
  // The first word includes the operation family and all small flags.
  pub fn encode(self) -> [u32; 4] {
    let flags = self.align as u8
      | match self.sign {
        '+' => 4,
        ' ' => 8,
        _ => 0,
      }
      | (u8::from(self.alternate) << 4)
      | match self.group {
        Some(',') => 32,
        Some('_') => 64,
        _ => 0,
      };
    [
      u32::from_le_bytes([self.kind as u8, self.style as u8, flags, 10]),
      self.fill as u32,
      self.width,
      self.precision.unwrap_or(u32::MAX),
    ]
  }

  pub fn decode([word, fill, width, precision]: [u32; 4]) -> Option<Self> {
    let [kind, style, flags, 10] = word.to_le_bytes() else {
      return None;
    };
    let align = match flags & 3 {
      0 => Align::Left,
      1 => Align::Right,
      2 => Align::Center,
      _ => Align::AfterSign,
    };
    let sign = match flags & 12 {
      0 => '-',
      4 => '+',
      8 => ' ',
      _ => return None,
    };
    let group = match flags >> 5 {
      0 => None,
      1 => Some(','),
      2 => Some('_'),
      _ => return None,
    };
    let precision = (precision != u32::MAX).then_some(precision);
    if width > MAX_BYTES as u32 || precision.is_some_and(|n| n > MAX_BYTES as u32) {
      return None;
    }
    Some(Self {
      kind: Kind::decode(kind)?,
      style: char::from(style),
      fill: char::from_u32(fill)?,
      width,
      precision,
      align,
      sign,
      alternate: flags & 16 != 0,
      group,
    })
  }
}

impl FieldFormat {
  pub fn render(self, value: S) -> Result<S> {
    if value.kind() != self.kind {
      return Err("invalid format operand");
    }
    match self.style {
      's' => {
        let S::Str(mut text) = value else {
          return Err("text format requires str");
        };
        let mut count = 0;
        for (i, _) in text.char_indices() {
          if self.precision == Some(count) {
            text.truncate(i);
            break;
          }
          count += 1;
        }
        self.pad("", "", text, count as usize)
      }
      'c' => {
        let S::Str(text) = value.apply(super::Operation::Chr, None)? else {
          unreachable!()
        };
        self.pad("", "", text, 1)
      }
      _ => self.integer(value),
    }
  }

  fn sign(self, negative: bool) -> &'static str {
    if negative {
      "-"
    } else {
      match self.sign {
        '+' => "+",
        ' ' => " ",
        _ => "",
      }
    }
  }

  fn integer(self, value: S) -> Result<S> {
    let (radix, prefix, bits) = match self.style {
      'b' => (2, "0b", 1),
      'o' => (8, "0o", 3),
      'd' => (10, "", 0),
      'x' => (16, "0x", 4),
      'X' => (16, "0X", 4),
      _ => return Err("invalid integer format"),
    };
    let n = value.into_int()?;
    let sign = self.sign(n.sign() == num_bigint::Sign::Minus);
    let prefix = if self.alternate { prefix } else { "" };
    let head = sign.len() + prefix.len();
    // Bound digit growth before converting. 30102 / 100000 is a lower
    // bound on log10(2). Power-of-two bases have an exact digit count.
    let digits = if bits == 0 {
      n.bits().saturating_sub(1) * 30102 / 100000 + 1
    } else {
      n.bits().div_ceil(bits).max(1)
    };
    let group = if radix == 10 { 3 } else { 4 };
    if digits > MAX_BYTES as u64 || self.grouped_len(digits as usize, group) > MAX_BYTES - head {
      return Err(TOO_LARGE);
    }
    let mut text = n.magnitude().to_str_radix(radix);
    if self.style == 'X' {
      text.make_ascii_uppercase();
    }
    let text = self.group_digits(text, group, head)?;
    let columns = text.len();
    self.pad(sign, prefix, text, columns)
  }

  fn grouped_len(self, digits: usize, group: usize) -> usize {
    if self.group.is_some() {
      digits + (digits - 1) / group
    } else {
      digits
    }
  }

  // Only sign-aware zeroes participate in grouping. A requested
  // width may fall on a separator, requiring one extra digit.
  fn group_digits(self, digits: String, group: usize, outside: usize) -> Result<String> {
    let Some(separator) = self.group else {
      return Ok(digits);
    };
    let mut count = digits.len();
    if self.align == Align::AfterSign && self.fill == '0' {
      let width = (self.width as usize).saturating_sub(outside);
      count = count.max(width - width.saturating_sub(1) / (group + 1));
    }
    let len = self.grouped_len(count, group);
    if len + outside > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    let mut out = String::with_capacity(len);
    let zeros = std::iter::repeat_n('0', count - digits.len());
    for (i, digit) in zeros.chain(digits.chars()).enumerate() {
      if i > 0 && (count - i).is_multiple_of(group) {
        out.push(separator);
      }
      out.push(digit);
    }
    Ok(out)
  }

  fn pad(self, sign: &str, prefix: &str, text: String, columns: usize) -> Result<S> {
    let head = sign.len() + prefix.len();
    let padding = (self.width as usize).saturating_sub(head + columns);
    let bytes = head + text.len() + padding * self.fill.len_utf8();
    if bytes > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    if padding == 0 && head == 0 {
      return Ok(S::Str(text));
    }
    let (before, inside) = match self.align {
      Align::Left => (0, 0),
      Align::Right => (padding, 0),
      Align::Center => (padding / 2, 0),
      Align::AfterSign => (0, padding),
    };
    let mut out = String::with_capacity(bytes);
    out.extend(std::iter::repeat_n(self.fill, before));
    out.push_str(sign);
    out.push_str(prefix);
    out.extend(std::iter::repeat_n(self.fill, inside));
    out.push_str(&text);
    out.extend(std::iter::repeat_n(self.fill, padding - before - inside));
    Ok(S::Str(out))
  }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
  use super::*;

  fn format(text: &str, kind: Kind) -> FieldFormat {
    FormatSpec::parse(text).unwrap().resolve(kind).unwrap()
  }

  #[test]
  fn checked_field_options_survive_encoding_and_normalization() {
    for (input, kind) in [
      ("🌙^8.3s", Kind::Str),
      ("\0<12.0", Kind::Str),
      ("04s", Kind::Str),
      ("0=+#15_X", Kind::Int),
      (" ^ 10,d", Kind::I32),
      ("-5d", Kind::I32),
      ("+08", Kind::I32),
      ("04c", Kind::Int),
    ] {
      let options = format(input, kind);
      assert_eq!(FieldFormat::decode(options.encode()), Some(options));
      assert_eq!(format(&options.python_spec(), kind), options);
    }
  }

  #[test]
  fn zero_padding_and_grouping_reach_the_first_available_width() {
    for (base, group) in [('d', 3), ('b', 4), ('o', 4), ('x', 4), ('X', 4)] {
      for width in 1..96 {
        let spec = format(&format!("+#0{width}_{base}"), Kind::I32);
        let S::Str(out) = spec.render(S::I32(-1)).unwrap() else {
          unreachable!()
        };
        let head = if base == 'd' { 1 } else { 3 };
        let digits = out[head..].replace('_', "");
        let len = |n: usize| head + n + (n - 1) / group;
        assert_eq!(len(digits.len()), out.len());
        assert!(out.len() >= width);
        assert!(digits.len() == 1 || len(digits.len() - 1) < width);
      }
    }
  }
}
