//! Parse once, when reading the field. Selection of default alignment,
//! padding and presentation waits until the expression has a type.

use super::*;
use std::{iter::Peekable, str::Chars};

#[derive(Clone, Copy, Debug)]
pub struct FormatSpec {
  fill: Option<char>,
  align: Option<Align>,
  sign: Option<char>,
  coerce_zero: bool,
  alternate: bool,
  zero: bool,
  width: u32,
  group: Option<char>,
  precision: Option<u32>,
  style: Option<char>,
}

fn alignment(c: char) -> Option<Align> {
  Some(match c {
    '<' => Align::Left,
    '>' => Align::Right,
    '^' => Align::Center,
    '=' => Align::AfterSign,
    _ => return None,
  })
}

fn count(chars: &mut Peekable<Chars<'_>>) -> Result<Option<u32>> {
  let mut n = None;
  while let Some(ch) = chars.next_if(char::is_ascii_digit) {
    let value = n.unwrap_or(0) * 10 + (ch as u32 - '0' as u32);
    if value > MAX_BYTES as u32 {
      return Err("format width or precision exceeds 16777216");
    }
    n = Some(value);
  }
  Ok(n)
}

impl FormatSpec {
  pub fn parse(spec: &str) -> Result<Self> {
    let mut chars = spec.chars().peekable();
    // Two characters take priority. For example, << aligns left
    // using '<' as the fill, while < alone uses spaces.
    let fill = if chars.clone().nth(1).and_then(alignment).is_some() {
      chars.next()
    } else {
      None
    };
    let align = chars
      .next_if(|&c| alignment(c).is_some())
      .and_then(alignment);
    let sign = chars.next_if(|c| matches!(c, '+' | '-' | ' '));
    let coerce_zero = chars.next_if_eq(&'z').is_some();
    let alternate = chars.next_if_eq(&'#').is_some();
    let zero = chars.next_if_eq(&'0').is_some();
    let width = count(&mut chars)?.unwrap_or(0);
    let group = chars.next_if(|c| matches!(c, ',' | '_'));
    let precision = if chars.next_if_eq(&'.').is_some() {
      Some(count(&mut chars)?.ok_or("format precision requires decimal digits")?)
    } else {
      None
    };
    let style = chars.next();
    if chars.next().is_some() {
      return Err("invalid format specification");
    }
    if style.is_some_and(|c| {
      c == IMPLICIT_REAL || !(real_style(c) || matches!(c, 's' | 'b' | 'o' | 'd' | 'x' | 'X' | 'c'))
    }) {
      return Err("unknown format presentation");
    }
    Ok(Self {
      fill,
      align,
      sign,
      coerce_zero,
      alternate,
      zero,
      width,
      group,
      precision,
      style,
    })
  }

  pub fn resolve(self, kind: Kind) -> Result<FieldFormat> {
    let style = self.style.unwrap_or(match kind {
      Kind::Str => 's',
      Kind::Float | Kind::Complex => IMPLICIT_REAL,
      _ => 'd',
    });
    if self.coerce_zero && !real_style(style) {
      return Err("`z` requires a real number presentation");
    }
    let fill = self.fill.unwrap_or(if self.zero { '0' } else { ' ' });
    let default_align = if kind == Kind::Str {
      if style != 's' {
        return Err("text requires the `s` format or no presentation");
      }
      if self.sign.is_some()
        || self.alternate
        || self.group.is_some()
        || self.align == Some(Align::AfterSign)
      {
        return Err("text does not support a sign, prefix, grouping or `=` alignment");
      }
      Align::Left
    } else if kind == Kind::Complex {
      if !real_style(style) || style == '%' {
        return Err("complex numbers require e, E, f, F, g, G or no presentation");
      }
      if fill == '0' || self.align == Some(Align::AfterSign) {
        return Err("complex numbers do not support zero fill or `=` alignment");
      }
      Align::Right
    } else {
      if !kind.integer() && kind != Kind::Float {
        return Err(
          "format requires text, an integer, a float or a complex number, use `!s` for display",
        );
      }
      if !real_style(style) {
        if kind == Kind::Float {
          return Err("float requires a real number format or no presentation");
        }
        self.check_integer(style)?;
      }
      if self.zero {
        Align::AfterSign
      } else {
        Align::Right
      }
    };
    Ok(FieldFormat {
      kind,
      style,
      fill,
      align: self.align.unwrap_or(default_align),
      coerce_zero: self.coerce_zero,
      sign: self.sign.unwrap_or('-'),
      alternate: self.alternate,
      width: self.width,
      group: self.group,
      precision: self.precision,
    })
  }

  fn check_integer(self, style: char) -> Result<()> {
    if style == 's' {
      return Err("integer format cannot use `s`, use `!s` to convert to text");
    }
    if self.precision.is_some() {
      return Err("integer format does not allow a precision");
    }
    if style == 'c' && (self.sign.is_some() || self.alternate || self.group.is_some()) {
      return Err("character format does not support a sign, prefix or grouping");
    }
    if self.group == Some(',') && style != 'd' {
      return Err("comma grouping requires decimal digits");
    }
    Ok(())
  }
}

impl FieldFormat {
  pub fn python_spec(self) -> String {
    let mut spec = String::new();
    spec.push(self.fill);
    spec.push(match self.align {
      Align::Left => '<',
      Align::Right => '>',
      Align::Center => '^',
      Align::AfterSign => '=',
    });
    if self.sign != '-' {
      spec.push(self.sign);
    }
    if self.coerce_zero {
      spec.push('z');
    }
    if self.alternate {
      spec.push('#');
    }
    if self.width > 0 {
      spec.push_str(&self.width.to_string());
    }
    if let Some(group) = self.group {
      spec.push(group);
    }
    if let Some(mut precision) = self.precision {
      // Additional significant places generate only discarded zeroes.
      if self.trims_zeros() {
        precision = precision.min(MAX_PLACES as u32 + 1);
      }
      spec.push('.');
      spec.push_str(&precision.to_string());
    }
    if self.style != IMPLICIT_REAL {
      spec.push(self.style);
    }
    spec
  }
}

impl FieldFormat {
  // A finite binary64 value has at most 309 whole digits and 102
  // separators. Allow space for signs, point and suffix. Above this
  // threshold a short preview measures the exact cost of the field.
  pub fn precision_probe(self) -> Option<(Self, u32)> {
    let precision = self.precision?;
    let parts = if self.kind == Kind::Complex { 2 } else { 1 };
    if !real_style(self.style) || self.trims_zeros() || precision <= MAX_BYTES as u32 / parts - 512
    {
      return None;
    }
    let exact = MAX_PLACES as u32 + 1;
    let preview = Self {
      precision: Some(exact),
      width: 0,
      ..self
    };
    Some((preview, precision - exact))
  }

  // Grouping and a sign or prefix reduce the number of available digits.
  // For power-of-two bases this gives an exact bound on the bit length.
  // A grouped zero-filled field can need an extra separator at full width.
  pub fn integer_bit_limit(self, negative: bool) -> Option<i64> {
    let (bits, prefix) = match self.style {
      'b' => (1, self.alternate),
      'o' => (3, self.alternate),
      'x' | 'X' => (4, self.alternate),
      'd' => (0, false),
      _ => return None,
    };
    let mut room = MAX_BYTES - self.sign(negative).len() - 2 * usize::from(prefix);
    if self.group.is_some() {
      let group = if bits == 0 { 3 } else { 4 };
      if self.width as usize == MAX_BYTES
        && self.fill == '0'
        && self.align == Align::AfterSign
        && room.is_multiple_of(group + 1)
      {
        return Some(-1);
      }
      room -= room / (group + 1);
    }
    Some(if bits == 0 {
      // Round log2(10) upward. Leave borderline cases to the byte check.
      (room as u64 * 3_321_928_095).div_ceil(1_000_000_000) as i64
    } else {
      room as i64 * bits
    })
  }
}
