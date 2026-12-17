//! Parse once, when reading the field. Selection of default alignment,
//! padding and presentation waits until the expression has a type.

use super::*;
use std::{iter::Peekable, str::Chars};

#[derive(Clone, Copy, Debug)]
pub struct FormatSpec {
  fill: Option<char>,
  align: Option<Align>,
  sign: Option<char>,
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
    if !matches!(style, None | Some('s' | 'b' | 'o' | 'd' | 'x' | 'X' | 'c')) {
      return Err("unknown format presentation");
    }
    Ok(Self {
      fill,
      align,
      sign,
      alternate,
      zero,
      width,
      group,
      precision,
      style,
    })
  }

  pub fn resolve(self, kind: Kind) -> Result<FieldFormat> {
    let mut align = self.align.unwrap_or(Align::Right);
    let style = if kind == Kind::Str {
      if !matches!(self.style, None | Some('s')) {
        return Err("text requires the `s` format or no presentation");
      }
      if self.sign.is_some() || self.alternate || self.group.is_some() || align == Align::AfterSign
      {
        return Err("text does not support a sign, prefix, grouping or `=` alignment");
      }
      align = self.align.unwrap_or(Align::Left);
      's'
    } else if kind.integer() {
      let style = self.style.unwrap_or('d');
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
      if self.zero && self.align.is_none() {
        align = Align::AfterSign;
      }
      style
    } else {
      return Err("format requires text or an integer, use `!s` for display");
    };
    Ok(FieldFormat {
      kind,
      style,
      fill: self.fill.unwrap_or(if self.zero { '0' } else { ' ' }),
      align,
      sign: self.sign.unwrap_or('-'),
      alternate: self.alternate,
      width: self.width,
      group: self.group,
      precision: self.precision,
    })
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
    if self.alternate {
      spec.push('#');
    }
    if self.width > 0 {
      spec.push_str(&self.width.to_string());
    }
    if let Some(group) = self.group {
      spec.push(group);
    }
    if let Some(precision) = self.precision {
      spec.push('.');
      spec.push_str(&precision.to_string());
    }
    spec.push(self.style);
    spec
  }
}

impl FieldFormat {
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
