//! Elementwise functions and constructors shared by the two adapters.
use crate::{Array, DType, Error, Number, Result, array::size};

// The adapter applies its own warning/exception policy once per operation,
// after releasing all array locks.
#[derive(Debug, Clone, Copy, Default)]
pub struct FloatingPoint {
  pub divide: bool,
  pub over: bool,
  pub under: bool,
  pub invalid: bool,
}

impl FloatingPoint {
  pub(crate) fn observe(&mut self, x: f64, y: f64, out: f64, pole: bool, vanished: bool) {
    if x.is_nan() || y.is_nan() {
      return;
    }
    if out.is_nan() {
      self.invalid = true;
    } else if x.is_finite() && y.is_finite() {
      if out.is_infinite() {
        if pole {
          self.divide = true;
        } else {
          self.over = true;
        }
      } else if vanished && out == 0.0 {
        self.under = true;
      }
    }
  }
}

#[derive(Clone, Copy)]
pub enum Unary {
  Negate,
  Abs,
  Square,
  Sqrt,
  Exp,
  Log,
  Sin,
  Cos,
  Tanh,
  IsFinite,
  IsNan,
  IsInf,
  LogicalNot,
}

impl Unary {
  pub fn parse(op: &str) -> Result<Self> {
    Ok(match op {
      "negative" => Self::Negate,
      "abs" => Self::Abs,
      "square" => Self::Square,
      "sqrt" => Self::Sqrt,
      "exp" => Self::Exp,
      "log" => Self::Log,
      "sin" => Self::Sin,
      "cos" => Self::Cos,
      "tanh" => Self::Tanh,
      "isfinite" => Self::IsFinite,
      "isnan" => Self::IsNan,
      "isinf" => Self::IsInf,
      "logical_not" => Self::LogicalNot,
      _ => return Err(Error::Unsupported("unsupported numeric function")),
    })
  }

  fn apply(self, n: Number) -> Number {
    if let Number::Int(i) = n {
      match self {
        Self::Negate => return Number::Int(i.wrapping_neg()),
        Self::Abs => return Number::Int(i.wrapping_abs()),
        Self::Square => return Number::Int(i.wrapping_mul(i)),
        _ => {}
      }
    }
    let x = n.float();
    Number::Float(match self {
      Self::Negate => -x,
      Self::Abs => x.abs(),
      Self::Square => x * x,
      Self::Sqrt => x.sqrt(),
      Self::Exp => x.exp(),
      Self::Log => x.ln(),
      Self::Sin => x.sin(),
      Self::Cos => x.cos(),
      Self::Tanh => x.tanh(),
      Self::IsFinite => return Number::Bool(x.is_finite()),
      Self::IsNan => return Number::Bool(x.is_nan()),
      Self::IsInf => return Number::Bool(x.is_infinite()),
      Self::LogicalNot => return Number::Bool(!n.truth()),
    })
  }
}

impl Array {
  pub fn unary(&self, op: Unary) -> Result<Self> {
    self.unary_with_status(op).map(|(out, _)| out)
  }
  pub fn unary_with_status(&self, op: Unary) -> Result<(Self, FloatingPoint)> {
    let mut status = FloatingPoint::default();
    let dtype = match op {
      Unary::IsFinite | Unary::IsNan | Unary::IsInf | Unary::LogicalNot => DType::Bool,
      Unary::Negate | Unary::Square if self.dtype == DType::Bool => {
        return Err(Error::Type("expected a numeric array"));
      }
      Unary::Negate | Unary::Abs | Unary::Square => self.dtype,
      _ if self.dtype.is_integer() || self.dtype == DType::Bool => DType::F64,
      _ => self.dtype,
    };
    let src = self.data.read().map_err(|_| Error::Internal)?;
    let out = Self::from_numbers(
      self.shape.clone(),
      dtype,
      self.values(src.dense()).map(|x| {
        let result = op.apply(x);
        if let Number::Float(y) = result {
          let rounded = if dtype == DType::F32 {
            y as f32 as f64
          } else {
            y
          };
          let vanished =
            matches!(op, Unary::Exp) || (matches!(op, Unary::Square) && x.float() != 0.0);
          status.observe(
            x.float(),
            1.0,
            rounded,
            matches!(op, Unary::Log) && x.float() == 0.,
            vanished,
          );
        }
        result
      }),
    )?;
    Ok((out, status))
  }

  /// Piecewise linear interpolation over increasing, one-dimensional samples.
  /// The small knot vectors are materialized once, in logical view order.
  pub fn interp(
    &self,
    xp: &Self,
    fp: &Self,
    left: Option<f64>,
    right: Option<f64>,
  ) -> Result<Self> {
    if xp.ndim() != 1 || fp.ndim() != 1 || xp.size() == 0 {
      return Err(Error::Value("expected nonempty sample vectors"));
    }
    if xp.size() != fp.size() {
      return Err(Error::Value("xp and fp must have the same length"));
    }
    let samples = |a: &Array| -> Result<Vec<f64>> {
      let data = a.data.read().map_err(|_| Error::Internal)?;
      Ok(a.values(data.dense()).map(Number::float).collect())
    };
    let xs = samples(xp)?;
    let ys = samples(fp)?;
    let last = xs.len() - 1;
    let estimate = |x: f64| {
      if x < xs[0] {
        return left.unwrap_or(ys[0]);
      }
      if x > xs[last] {
        return right.unwrap_or(ys[last]);
      }
      if last == 0 {
        return ys[0];
      }
      if x.is_nan() {
        return x;
      }
      let i = xs.partition_point(|&k| k <= x).saturating_sub(1);
      if i == last || x == xs[i] {
        return ys[i];
      }
      let slope = (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]);
      let y = ys[i] + slope * (x - xs[i]);
      if !y.is_nan() {
        return y;
      }
      // The other endpoint can still be defined on an infinite interval.
      let y = ys[i + 1] + slope * (x - xs[i + 1]);
      if y.is_nan() && ys[i] == ys[i + 1] {
        ys[i]
      } else {
        y
      }
    };
    let data = self.data.read().map_err(|_| Error::Internal)?;
    Self::from_numbers(
      self.shape.clone(),
      DType::F64,
      self
        .values(data.dense())
        .map(|n| Number::Float(estimate(n.float()))),
    )
  }

  pub fn linspace(start: f64, stop: f64, num: i32, endpoint: bool, dtype: DType) -> Result<Self> {
    let n = usize::try_from(num).map_err(|_| Error::Value("negative sample count"))?;
    let divisor = n.saturating_sub(usize::from(endpoint));
    let step = if divisor > 0 {
      (stop - start) / divisor as f64
    } else {
      0.0
    };
    Self::from_numbers(
      vec![n],
      dtype,
      (0..n).map(|i| {
        let x = if endpoint && n > 1 && i + 1 == n {
          stop
        } else {
          start + step * i as f64
        };
        Number::Float(if dtype.is_integer() { x.floor() } else { x })
      }),
    )
  }

  pub fn eye(n: i32, m: i32, k: i32, dtype: DType) -> Result<Self> {
    if n < 0 || m < 0 {
      return Err(Error::Value("negative dimensions"));
    }
    let shape = vec![n as usize, m as usize];
    let count = size(&shape)?;
    Self::from_numbers(
      shape,
      dtype,
      (0..count).map(|i| {
        let diag = (i as i64 % m as i64) - (i as i64 / m as i64);
        Number::Int(i128::from(diag == k as i64))
      }),
    )
  }
}
