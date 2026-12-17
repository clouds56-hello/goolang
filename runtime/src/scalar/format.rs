//! A field has a checked presentation and explicit defaults before
//! either target sees it. Width counts scalars. Storage counts bytes.

use super::{Kind, MAX_BYTES, Result, S, TOO_LARGE};

mod real;

// An omitted presentation keeps the shortest representation by default
// and uses different notation thresholds from explicit general format.
const IMPLICIT_REAL: char = '\0';
const MAX_PLACES: usize = 1074;

fn real_style(style: char) -> bool {
  matches!(
    style,
    IMPLICIT_REAL | 'e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%'
  )
}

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
  coerce_zero: bool,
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
      | (u8::from(self.coerce_zero) << 7)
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
    let group = match (flags >> 5) & 3 {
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
      coerce_zero: flags & 128 != 0,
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
      _ if self.kind == Kind::Complex => self.complex(value.parts()?),
      style if real_style(style) => self.real(value.as_float()?),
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
      ("z", Kind::Float),
      ("0=+z#18_.2f", Kind::Float),
      ("🔹^z14,.0E", Kind::Int),
      ("+z#017.3G", Kind::I32),
      ("#.0%", Kind::Float),
      (".15", Kind::Float),
      ("z", Kind::Complex),
      ("#12.3", Kind::Complex),
      ("🌙^+z19,.4G", Kind::Complex),
    ] {
      let options = format(input, kind);
      assert_eq!(FieldFormat::decode(options.encode()), Some(options));
      assert_eq!(format(&options.python_spec(), kind), options);
    }
  }

  #[test]
  fn seventeen_digits_recover_binary64_across_every_finite_exponent() {
    let spec = format(".17g", Kind::Float);
    let mask = (1u64 << 52) - 1;
    for exponent in 0..=2046u64 {
      for mantissa in [0, 1, mask / 3, mask] {
        let bits = (exponent << 52) | mantissa;
        for original in [bits, bits | (1 << 63)] {
          let S::Str(text) = spec.render(S::Float(original)).unwrap() else {
            unreachable!()
          };
          assert_eq!(text.parse::<f64>().unwrap().to_bits(), original, "{text}");
        }
      }
    }
  }

  #[test]
  fn precision_probes_account_for_exact_digits_and_trailing_zeroes() {
    for style in ["f", "E", "g", "G", "", "%"] {
      let spec = format(&format!("+z#20,.16777216{style}"), Kind::Float);
      let (preview, extra) = spec.precision_probe().unwrap();
      assert_eq!(preview.width, 0);
      assert_eq!(preview.precision.unwrap() + extra, MAX_BYTES as u32);
      for x in [
        -0.0,
        0.0001,
        f64::from_bits(1),
        f64::MIN_POSITIVE,
        1.25,
        1e305,
      ] {
        let length = |options: FieldFormat| {
          let S::Str(text) = options.render(S::float(x)).unwrap() else {
            unreachable!()
          };
          text.len()
        };
        let mut longer = preview;
        longer.precision = Some(preview.precision.unwrap() + 512);
        assert_eq!(length(longer), length(preview) + 512);
      }
    }
    for style in [".16777216", ".16777216g", ".16777216G"] {
      let spec = format(style, Kind::Float);
      assert!(spec.precision_probe().is_none());
      assert!(spec.python_spec().contains(".1075"));
    }
  }

  #[test]
  fn complex_previews_count_only_visible_finite_components() {
    let values = [
      0.0,
      -0.0,
      0.0001,
      f64::MAX,
      f64::from_bits(1),
      f64::NAN,
      f64::NEG_INFINITY,
    ];
    for style in ["e", "E", "f", "F", "g", "G", ""] {
      let spec = format(&format!("🌙^+z#52,.8388608{style}"), Kind::Complex);
      let (preview, extra) = spec.precision_probe().unwrap();
      let width = preview.precision.unwrap();
      assert_eq!(width + extra, 8388608);
      assert_eq!(preview.width, 0);
      for re in values {
        for im in values {
          let length = |options: FieldFormat| {
            let S::Str(text) = options.render(S::complex(re, im)).unwrap() else {
              unreachable!()
            };
            text.len()
          };
          let visible = !style.is_empty() || re.to_bits() != 0;
          let count = usize::from(visible && re.is_finite()) + usize::from(im.is_finite());
          let len = length(preview);
          assert_eq!(len / width as usize, count);
          let longer = FieldFormat {
            precision: Some(width + 4096),
            ..preview
          };
          assert_eq!(length(longer), len + 4096 * count);
        }
      }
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
