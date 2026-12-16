//! For a particular length, suffix tests can be compared to prefix tests
//! on the very same element. Beyond the last possible overlap, all longer
//! lists have identical coverage, including all nested element patterns.

use super::*;

fn shape(test: &Test) -> Shape {
  let Case::Length(shape) = test.case else {
    unreachable!("same list projection")
  };
  shape
}

pub(super) fn bounds(rows: &[Cursor], candidate: &Cursor, path: &[Step]) -> (u32, u32) {
  let mut start = 0;
  let mut prefix = 0;
  let mut suffix = 0;
  let mut after_exact = 0;
  if let Ok(i) = candidate.binary_search_by(|test| test.path.as_slice().cmp(path)) {
    let current = shape(&candidate[i]);
    start = current.width();
    if current.exact {
      return (start, start);
    }
    prefix = current.prefix;
    suffix = current.suffix;
  }
  for row in rows {
    if row[0].path == path {
      let prior = shape(&row[0]);
      if prior.exact {
        after_exact = after_exact.max(prior.width() + 1);
      } else {
        prefix = prefix.max(prior.prefix);
        suffix = suffix.max(prior.suffix);
      }
    }
  }
  (start, after_exact.max(prefix + suffix))
}

pub(super) fn specialize(
  rows: &mut Vec<Cursor>,
  candidate: &mut Cursor,
  path: &[Step],
  len: u32,
  charge: &mut impl FnMut(usize) -> Result<()>,
) -> Result<()> {
  charge(rows.len())?;
  rows.retain(|row| row[0].path != path || shape(&row[0]).accepts(len));
  for row in rows {
    if row[0].path == path {
      resolve_suffix(row, 0, len, charge)?;
      row.start += 1;
    }
  }
  if let Ok(i) = candidate.binary_search_by(|test| test.path.as_slice().cmp(path)) {
    resolve_suffix(candidate, i, len, charge)?;
  }
  Ok(())
}

// Each row has only one pattern at this position. Its own prefix and
// suffix are disjoint. Different rows may use different projections for
// the same item, so rewrite suffixes to absolute positions and re-sort.
fn resolve_suffix(
  row: &mut Cursor,
  index: usize,
  len: u32,
  charge: &mut impl FnMut(usize) -> Result<()>,
) -> Result<()> {
  let parent = &row[index];
  if shape(parent).suffix == 0 {
    return Ok(());
  }
  let path = &parent.path;
  let tail = &row[index + 1..];
  let count = tail.partition_point(|test| test.path.starts_with(path));
  if count == 0 {
    return Ok(());
  }
  charge(row.tests.len())?;
  let depth = path.len();
  let start = row.start + index + 1;
  let tests = &mut Rc::make_mut(&mut row.tests)[start..start + count];
  for test in &mut *tests {
    if let Step::FromEnd(offset) = test.path[depth] {
      charge(test.path.len())?;
      Rc::make_mut(test).path[depth] = Step::Item(len - offset);
    }
  }
  tests.sort_unstable_by(|a, b| a.path.cmp(&b.path));
  Ok(())
}
