//! Decimal formatting uses Rust's exact binary64 rounding at a bounded
//! precision. Larger precisions can only add zeroes to the coefficient.

use super::*;
use crate::scalar::convert::real_text;

struct Decimal {
  coefficient: String,
  zeros: usize,
  suffix: String,
}

// A component keeps a potentially long run of zeroes as a count until
// we know that the entire field fits, including the other component.
struct Component {
  sign: &'static str,
  digits: Decimal,
}

impl Component {
  fn len(&self) -> usize {
    self.sign.len() + self.digits.coefficient.len() + self.digits.zeros + self.digits.suffix.len()
  }

  fn write(&self, out: &mut String) {
    out.push_str(self.sign);
    out.push_str(&self.digits.coefficient);
    out.extend(std::iter::repeat_n('0', self.digits.zeros));
    out.push_str(&self.digits.suffix);
  }
}

impl FieldFormat {
  pub(super) fn complex(self, (real, imaginary): (f64, f64)) -> Result<S> {
    let compact = self.style == IMPLICIT_REAL;
    // In compact form only positive zero can hide the real part.
    // The z option is applied to the components after this decision.
    let both = !compact || real.to_bits() != 0;
    let parentheses = compact && both;
    let mut part = Self { width: 0, ..self };
    let first = if both {
      let value = part.component(real)?;
      part.sign = '+';
      Some(value)
    } else {
      None
    };
    let last = part.component(imaginary)?;
    let columns =
      first.as_ref().map_or(0, Component::len) + last.len() + 1 + 2 * usize::from(parentheses);
    if columns > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    let mut out = String::with_capacity(columns);
    if parentheses {
      out.push('(');
    }
    if let Some(real) = first {
      real.write(&mut out);
    }
    last.write(&mut out);
    out.push('j');
    if parentheses {
      out.push(')');
    }
    self.pad("", "", out, columns)
  }
}

impl FieldFormat {
  pub(super) fn trims_zeros(self) -> bool {
    matches!(self.style, IMPLICIT_REAL | 'g' | 'G') && !self.alternate
  }

  pub(super) fn real(self, value: f64) -> Result<S> {
    let Component { sign, digits } = self.component(value)?;
    let mut text = digits.coefficient;
    text.reserve_exact(digits.zeros + digits.suffix.len());
    text.extend(std::iter::repeat_n('0', digits.zeros));
    text.push_str(&digits.suffix);
    let columns = text.len();
    self.pad(sign, "", text, columns)
  }

  fn component(self, value: f64) -> Result<Component> {
    let percent = self.style == '%';
    let x = if percent { value * 100.0 } else { value };
    if !x.is_finite() {
      let sign = self.sign(x.is_sign_negative() && !x.is_nan());
      let mut word = String::from(if x.is_nan() { "nan" } else { "inf" });
      if self.style.is_ascii_uppercase() {
        word.make_ascii_uppercase();
      }
      if percent {
        word.push('%');
      }
      return Ok(Component {
        sign,
        digits: Decimal {
          coefficient: word,
          zeros: 0,
          suffix: String::new(),
        },
      });
    }

    let mut digits = self.decimal(x.abs());
    if self.alternate && !digits.coefficient.contains('.') {
      digits.coefficient.push('.');
    }
    let zero = self.coerce_zero && digits.coefficient.bytes().all(|b| matches!(b, b'0' | b'.'));
    let sign = self.sign(x.is_sign_negative() && !zero);
    let point = digits
      .coefficient
      .find('.')
      .unwrap_or(digits.coefficient.len());
    let fraction = digits.coefficient.split_off(point);
    let outside = sign.len() + fraction.len() + digits.zeros + digits.suffix.len();
    if digits.coefficient.len() + outside > MAX_BYTES {
      return Err(TOO_LARGE);
    }

    digits.coefficient = self.group_digits(digits.coefficient, 3, outside)?;
    digits.coefficient.push_str(&fraction);
    Ok(Component { sign, digits })
  }

  fn decimal(self, x: f64) -> Decimal {
    if self.style == IMPLICIT_REAL && self.precision.is_none() {
      let mut coefficient = real_text(x, self.kind == Kind::Complex);
      let suffix = coefficient
        .find('e')
        .map(|i| coefficient.split_off(i))
        .unwrap_or_default();
      return Decimal {
        coefficient,
        zeros: 0,
        suffix,
      };
    }
    let p = self.precision.unwrap_or(6) as usize;
    if matches!(self.style, 'f' | 'F' | '%') {
      let places = p.min(MAX_PLACES);
      return Decimal {
        coefficient: format!("{x:.places$}"),
        zeros: p - places,
        suffix: if self.style == '%' {
          "%".into()
        } else {
          String::new()
        },
      };
    }

    // Use the exponent *after* rounding. Moving the point in these
    // digits avoids a second rounding when the exponent changes.
    let general = !matches!(self.style, 'e' | 'E');
    let requested = if general { p.saturating_sub(1) } else { p };
    let places = requested.min(MAX_PLACES);
    let raw = format!("{x:.places$e}");
    let (mantissa, exp) = raw.split_once('e').unwrap();
    let exp = exp.parse::<i32>().unwrap();
    // A precision on compact complex output has the thresholds of g.
    let implicit = self.style == IMPLICIT_REAL && self.kind != Kind::Complex;
    let fixed = general && (-4..p.max(1) as i32 - i32::from(implicit)).contains(&exp);
    let mut coefficient = mantissa.to_owned();
    let mut suffix = String::new();
    if fixed {
      coefficient.retain(|c| c != '.');
      if exp < 0 {
        coefficient.insert_str(0, &format!("0.{}", "0".repeat((-1 - exp) as usize)));
      } else {
        coefficient.insert(exp as usize + 1, '.');
      }
    } else {
      let marker = if self.style.is_ascii_uppercase() {
        'E'
      } else {
        'e'
      };
      suffix = format!("{marker}{exp:+03}");
    }
    let mut zeros = requested - places;
    if self.trims_zeros() {
      zeros = 0;
      if coefficient.contains('.') {
        coefficient.truncate(coefficient.trim_end_matches('0').len());
        if coefficient.ends_with('.') {
          if implicit && fixed {
            coefficient.push('0');
          } else {
            coefficient.pop();
          }
        }
      }
    }
    Decimal {
      coefficient,
      zeros,
      suffix,
    }
  }
}
