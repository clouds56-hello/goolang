//! Integer tests use half-open intervals. First and End denote the
//! edges of the current integer domain, including the two open ends of int.
//! Normalizing the i32 limits here avoids overflow in both coverage and IR.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Edge {
  First,
  At(Rc<Constant>),
  End,
}

impl Edge {
  fn at(value: Rc<Constant>) -> Self {
    if matches!(*value, Constant::I32(i32::MIN)) {
      Self::First
    } else {
      Self::At(value)
    }
  }

  fn after(value: &Constant) -> Self {
    match value {
      Constant::I32(i32::MAX) => Self::End,
      Constant::I32(n) => Self::At(Rc::new(Constant::I32(n + 1))),
      Constant::Int(n) => Self::At(Rc::new(Constant::Int(n + 1))),
      _ => unreachable!("integer bound"),
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Interval {
  pub start: Edge,
  pub end: Edge,
}

fn bound(subject: &Ty, pattern: &Pattern) -> Result<Rc<Constant>> {
  let value = match (&pattern.value, subject) {
    (PatternKind::Int(n), Ty::I32) => Constant::I32(
      i32::try_from(*n).map_err(|_| pattern.span.error("integer outside the i32 range"))?,
    ),
    (PatternKind::Int(n), Ty::Int) => Constant::Int((*n).into()),
    (PatternKind::Literal(v @ Constant::Int(_)), Ty::Int) => v.clone(),
    _ => {
      return Err(
        pattern
          .span
          .error(format!("expected an {subject} range bound")),
      );
    }
  };
  Ok(Rc::new(value))
}

impl Interval {
  pub fn all() -> Self {
    Self {
      start: Edge::First,
      end: Edge::End,
    }
  }

  pub fn check(subject: &Ty, pattern: &RangePattern, span: Span) -> Result<Self> {
    if !matches!(subject, Ty::I32 | Ty::Int) {
      return Err(span.error(format!(
        "integer range pattern requires i32 or int, found {subject}"
      )));
    }
    let mut interval = Self::all();
    if let Some(low) = &pattern.start {
      interval.start = Edge::at(bound(subject, low)?);
    }
    if let Some(high) = &pattern.end {
      let value = bound(subject, high)?;
      interval.end = if pattern.inclusive {
        Edge::after(&value)
      } else {
        Edge::at(value)
      };
    }
    if interval.start >= interval.end {
      return Err(
        span
          .error("empty integer range pattern")
          .help("Put the lower bound first and use `..=` to include the upper bound."),
      );
    }
    Ok(interval)
  }

  pub fn example(&self) -> String {
    if let Edge::At(value) = &self.start {
      return match &**value {
        Constant::I32(n) => n.to_string(),
        Constant::Int(n) => n.to_string(),
        _ => unreachable!("integer bound"),
      };
    }
    if let Edge::At(value) = &self.end {
      return match &**value {
        Constant::I32(n) => (n - 1).to_string(),
        Constant::Int(n) => (n - 1i32).to_string(),
        _ => unreachable!("integer bound"),
      };
    }
    "_".to_owned()
  }
}

impl Case {
  pub(super) fn interval(&self) -> Option<Interval> {
    let point = match self {
      Self::Range(interval) => return Some((**interval).clone()),
      Self::Int(n) => Rc::new(Constant::I32(*n)),
      Self::Literal(value) if matches!(**value, Constant::Int(_)) => value.clone(),
      _ => return None,
    };
    Some(Interval {
      end: Edge::after(&point),
      start: Edge::at(point),
    })
  }
}

impl Builder<'_, '_> {
  fn compare_bound(&mut self, subject: Reg, bound: &Constant, lower: bool) -> Reg {
    let limit = self.literal(bound.clone()).reg;
    if matches!(bound, Constant::I32(_)) {
      let op = if lower { Binary::Ge } else { Binary::Lt };
      self.op(Op::Binary(op, subject, limit))
    } else {
      let op = if lower { Operation::Ge } else { Operation::Lt };
      let compare = Primitive::new(op, bound.kind(), Some(bound.kind()));
      self.op(Op::Apply(compare, subject, Some(limit)))
    }
  }

  pub(super) fn range_test(&mut self, subject: Reg, range: &Interval) -> Reg {
    match (&range.start, &range.end) {
      (Edge::At(lo), Edge::At(hi)) => {
        let left = self.compare_bound(subject, lo, true);
        let right = self.compare_bound(subject, hi, false);
        self.op(Op::Binary(Binary::BitAnd, left, right))
      }
      (Edge::At(lo), Edge::End) => self.compare_bound(subject, lo, true),
      (Edge::First, Edge::At(hi)) => self.compare_bound(subject, hi, false),
      _ => unreachable!("only nonempty partial intervals need tests"),
    }
  }
}
