//! Coverage depends only on the points where a test starts or stops.
//! For a scalar subject, keep disjoint runs. For a field of a larger
//! pattern, split the candidate at the boundaries mentioned by earlier
//! rows, retaining the other tests on each matching row.

use super::*;

#[derive(Default)]
pub(super) struct Runs(BTreeMap<Edge, Edge>);

impl Runs {
  pub fn full(&self) -> bool {
    self.0.get(&Edge::First) == Some(&Edge::End)
  }

  pub fn gap(&self) -> Option<Interval> {
    let (start, end) = self.0.first_key_value()?;
    if *start != Edge::First {
      return Some(Interval {
        start: Edge::First,
        end: start.clone(),
      });
    }
    if *end == Edge::End {
      return None;
    }
    let next = self.0.keys().nth(1).cloned().unwrap_or(Edge::End);
    Some(Interval {
      start: end.clone(),
      end: next,
    })
  }

  fn touching(&self, edge: &Edge) -> Option<(&Edge, &Edge)> {
    self
      .0
      .range(..=edge.clone())
      .next_back()
      .filter(|(_, end)| *end >= edge)
  }

  // Guarded alternatives see permanent runs and earlier alternatives
  // from this arm. Extend each new run over any permanent runs touching
  // its ends. That keeps each connected part with a new value in one
  // temporary run, without copying or rewriting the permanent map.
  pub fn guarded(&self, mut span: Interval, choices: &mut Self) -> bool {
    if let Some((start, end)) = self.touching(&span.start) {
      if *end >= span.end {
        return false;
      }
      span.start = start.clone();
    }
    if let Some((_, end)) = self.touching(&span.end) {
      span.end = end.clone();
    }
    choices.insert(span)
  }

  pub fn insert(&mut self, mut span: Interval) -> bool {
    if let Some((start, end)) = self.touching(&span.start) {
      if *end >= span.end {
        return false;
      }
      span.start = start.clone();
    }
    while let Some((key, _)) = self.0.range(span.start.clone()..=span.end.clone()).next() {
      let key = key.clone();
      span.end = span.end.max(self.0.remove(&key).unwrap());
    }
    self.0.insert(span.start, span.end);
    true
  }
}

pub(super) struct Partition {
  tests: Vec<Option<Interval>>,
  parts: std::vec::IntoIter<Interval>,
}

impl Partition {
  pub fn new(rows: &[Cursor], candidate: &Cursor, path: &[Step]) -> Option<Self> {
    let fixed = candidate
      .binary_search_by(|t| t.path.as_slice().cmp(path))
      .ok()
      .map(|i| &candidate[i].case);
    // Preserve the ordinary equality path for switches with only literals.
    if !matches!(fixed, Some(Case::Range(_)))
      && !rows
        .iter()
        .any(|row| row[0].path == path && matches!(row[0].case, Case::Range(_)))
    {
      return None;
    }
    let window = fixed.and_then(Case::interval).unwrap_or_else(Interval::all);
    let mut points = BTreeSet::from([window.start.clone(), window.end.clone()]);
    let mut tests = Vec::with_capacity(rows.len());
    for row in rows {
      if row[0].path != path {
        tests.push(None);
        continue;
      }
      let range = row[0].case.interval().expect("same integer projection");
      for edge in [&range.start, &range.end] {
        if *edge > window.start && *edge < window.end {
          points.insert(edge.clone());
        }
      }
      tests.push(Some(range));
    }
    let mut parts = Vec::with_capacity(points.len() - 1);
    let mut points = points.into_iter();
    let mut start = points.next().unwrap();
    for end in points {
      parts.push(Interval {
        start,
        end: end.clone(),
      });
      start = end;
    }
    Some(Self {
      tests,
      parts: parts.into_iter(),
    })
  }

  pub fn specialize(&mut self, rows: &mut Vec<Cursor>) -> Interval {
    let part = self.parts.next().unwrap();
    let mut tests = self.tests.iter();
    rows.retain_mut(|row| {
      let Some(test) = tests.next().unwrap() else {
        return true;
      };
      if test.start > part.start || part.start >= test.end {
        return false;
      }
      row.start += 1;
      true
    });
    part
  }

  pub fn more(&self) -> bool {
    !self.parts.as_slice().is_empty()
  }
}

#[test]
fn guarded_runs_agree_with_every_subset_of_six_integer_regions() {
  // The first and last regions also exercise the open ends.
  let edge = |i| match i {
    0 => Edge::First,
    6 => Edge::End,
    _ => Edge::At(Rc::new(Constant::I32(i))),
  };
  let span = |lo, hi| Interval {
    start: edge(lo),
    end: edge(hi),
  };
  for prior in 0..64 {
    let mut permanent = Runs::default();
    for i in 0..6 {
      if prior & (1 << i) != 0 {
        assert!(permanent.insert(span(i, i + 1)));
      }
    }
    for earlier in 0..64 {
      let mut temporary = Runs::default();
      for i in 0..6 {
        if earlier & (1 << i) != 0 {
          let useful = permanent.guarded(span(i, i + 1), &mut temporary);
          assert_eq!(useful, prior & (1 << i) == 0);
        }
      }
      for lo in 0..6 {
        for hi in lo + 1..=6 {
          let mut choices = Runs(temporary.0.clone());
          let useful = permanent.guarded(span(lo, hi), &mut choices);
          let bits = (1 << hi) - (1 << lo);
          let covered = prior | earlier;
          assert_eq!(useful, bits & !covered != 0);
          assert_eq!(permanent.full() || choices.full(), covered | bits == 63);
        }
      }
    }
  }
}
