//! A row is a conjunction of tests from one path through a pattern. Omitted
//! projections are wildcards. Processing paths lexicographically decides
//! parent tags before any children, so two variants may reuse a slot.

mod integers;
mod lengths;

use super::*;
use std::collections::BTreeSet;

const WORK_LIMIT: usize = 4_000_000;

#[derive(Default)]
pub(super) struct Coverage {
  rows: Vec<Cursor>,
  // An open scalar at the root cannot have any subpatterns. Keep large
  // literal switches linear in the number of arms apart from set lookup.
  literals: BTreeSet<Case>,
  numbers: integers::Runs,
  work: usize,
}

#[derive(Default)]
struct Guarded {
  literals: BTreeSet<Case>,
  numbers: integers::Runs,
}

#[derive(Clone)]
enum Choice {
  Slot(usize),
  Number(Interval),
}

type Witness = Vec<(Rc<Test>, Choice)>;

enum Next {
  Length(u32, u32),
  Numbers(integers::Partition),
}

// A search branch shares each row's tests and advances its own cursor.
// Specializing a variable-length shape can replace one branch's view
// without changing the checked projections used by the code generator.
#[derive(Clone, Default)]
struct Cursor {
  tests: Rc<Tests>,
  start: usize,
}

impl From<Tests> for Cursor {
  fn from(tests: Tests) -> Self {
    Self {
      tests: Rc::new(tests),
      start: 0,
    }
  }
}

impl std::ops::Deref for Cursor {
  type Target = [Rc<Test>];

  fn deref(&self) -> &Self::Target {
    &self.tests[self.start..]
  }
}

#[derive(Default, Clone)]
struct Row {
  tests: Tests,
  branches: Vec<Span>,
}

impl Checked<'_> {
  pub(super) fn always_matches(&self) -> Result<bool> {
    if self.groups.is_empty() {
      return Ok(self.tests.iter().all(|test| test.choices == 1));
    }
    let mut coverage = Coverage::default();
    coverage.add(self, false)?;
    Ok(coverage.uncovered(Cursor::default(), self.span)?.is_none())
  }

  // Count both rows and entries before materializing any combinations.
  // Combining two groups repeats each side once per row of the other.
  fn expansion_size(&self) -> (usize, usize) {
    let (mut rows, mut entries) = (1usize, self.tests.len());
    for group in &self.groups {
      let mut choices = 0usize;
      let mut size = 0usize;
      for branch in group {
        let (count, fields) = branch.expansion_size();
        choices = choices.saturating_add(count);
        // Each selected branch contributes a source location per row.
        size = size.saturating_add(fields).saturating_add(count);
      }
      entries = entries
        .saturating_mul(choices)
        .saturating_add(rows.saturating_mul(size));
      rows = rows.saturating_mul(choices);
    }
    (rows, entries)
  }

  fn expand(&self, rows: &mut Vec<Row>) {
    for row in &mut *rows {
      row.tests.extend_from_slice(&self.tests);
    }
    for group in &self.groups {
      let mut product = Vec::new();
      for branch in group {
        let mut selected = rows.clone();
        for row in &mut selected {
          row.branches.push(branch.span);
        }
        branch.expand(&mut selected);
        product.extend(selected);
      }
      *rows = product;
    }
  }
}

impl Coverage {
  pub(super) fn add(&mut self, plan: &Checked<'_>, guarded: bool) -> Result<()> {
    let (count, entries) = plan.expansion_size();
    if !plan.groups.is_empty() && (count > 4096 || entries > 65_536) {
      return Err(
        plan
          .span
          .error("pattern alternative expansion limit exceeded")
          .help("Split the alternatives into separate arms or test individual fields."),
      );
    }
    let mut paths = vec![Row::default()];
    plan.expand(&mut paths);
    let mut useful = false;
    let mut reached = BTreeMap::new();
    let previous = self.rows.len();
    let mut choices = Guarded::default();
    for row in paths {
      let added = self.insert(row.tests, guarded.then_some(&mut choices), plan.span)?;
      useful |= added;
      // Independent groups can have a covered combination even though
      // every branch still contributes to some other combination.
      for span in row.branches {
        let entry = reached
          .entry((span.start, span.end))
          .or_insert((span, false));
        entry.1 |= added;
      }
    }
    if guarded {
      // Earlier choices within this arm shadow later ones. A failed guard
      // makes all those inputs available to the next arm again.
      self.rows.truncate(previous);
    }
    if !useful {
      return Err(plan.span.error("unreachable match arm"));
    }
    if let Some((span, _)) = reached.into_values().find(|(_, ok)| !ok) {
      return Err(
        span
          .error("unreachable pattern alternative")
          .help("Remove this alternative or move it before the cases that cover it."),
      );
    }
    Ok(())
  }

  fn insert(
    &mut self,
    mut tests: Tests,
    temporary: Option<&mut Guarded>,
    span: Span,
  ) -> Result<bool> {
    tests.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    if let [test] = tests.as_slice()
      && test.path.is_empty()
      && test.choices == 0
      && !matches!(test.case, Case::Length(_) | Case::Exception(_))
    {
      if !self.rows.is_empty() {
        return Ok(false);
      }
      if let Some(range) = test.case.interval() {
        return Ok(match temporary {
          Some(choices) => self.numbers.guarded(range, &mut choices.numbers),
          None => self.numbers.insert(range),
        });
      }
      return Ok(match temporary {
        Some(choices) => {
          !self.literals.contains(&test.case) && choices.literals.insert(test.case.clone())
        }
        None => self.literals.insert(test.case.clone()),
      });
    }
    if temporary.is_some_and(|choices| choices.numbers.full()) {
      return Ok(false);
    }
    let tests = Cursor::from(tests);
    if self.uncovered(tests.clone(), span)?.is_none() {
      return Ok(false);
    }
    self.rows.push(tests);
    Ok(true)
  }

  pub(super) fn missing(
    &mut self,
    env: &Environment<'_>,
    ty: &Ty,
    span: Span,
  ) -> Result<Option<String>> {
    if self.rows.is_empty()
      && let Some(gap) = self.numbers.gap()
    {
      return Ok(Some(gap.example()));
    }
    let Some(witness) = self.uncovered(Cursor::default(), span)? else {
      return Ok(None);
    };
    let mut example = Example::default();
    for (test, index) in witness {
      let mut cursor = &mut example;
      for &step in &test.path {
        let i = match step {
          Step::Field(i) | Step::Item(i) => i,
          Step::Transparent(_) | Step::Present(_) | Step::Absent => 1,
          _ => unreachable!("coverage uses absolute indexes"),
        };
        cursor = cursor.fields.entry(i).or_default();
      }
      cursor.choice = Some(index);
    }
    Ok(Some(example.render(env, ty, span)?))
  }

  // Look for one assignment compatible with the candidate and with none
  // of the earlier rows. An empty row covers all remaining assignments.
  // Use an explicit stack: even a shallow tuple may have many fields.
  fn uncovered(&mut self, candidate: Cursor, span: Span) -> Result<Option<Witness>> {
    if self.numbers.full() {
      return Ok(None);
    }
    let work = &mut self.work;
    let mut charge = |count: usize| -> Result<()> {
      *work = work.saturating_add(count);
      if *work > WORK_LIMIT {
        return Err(
          span
            .error("match coverage limit exceeded")
            .help("Split the match into smaller matches on individual fields."),
        );
      }
      Ok(())
    };
    charge(self.rows.len())?;
    let mut pending = vec![(self.rows.clone(), candidate, Vec::new(), None)];
    while let Some((mut rows, mut candidate, mut witness, next)) = pending.pop() {
      if rows.is_empty() {
        return Ok(Some(witness));
      }
      if rows.iter().any(|row| row.is_empty()) {
        continue;
      }
      let first = rows
        .iter()
        .map(|r| &r[0])
        .min_by_key(|t| &t.path)
        .unwrap()
        .clone();
      let path = &first.path;
      if matches!(first.case, Case::Length(_)) {
        // Schedule one length at a time. An early missing case can end the
        // search without allocating every possible specialization.
        let (len, through) = match next {
          Some(Next::Length(len, through)) => (len, through),
          _ => lengths::bounds(&rows, &candidate, path),
        };
        if len < through {
          charge(rows.len() + witness.len() + 1)?;
          pending.push((
            rows.clone(),
            candidate.clone(),
            witness.clone(),
            Some(Next::Length(len + 1, through)),
          ));
        }
        lengths::specialize(&mut rows, &mut candidate, path, len, &mut charge)?;
        witness.push((first, Choice::Slot(len as usize)));
        pending.push((rows, candidate, witness, None));
        continue;
      }
      let partition = match next {
        Some(Next::Numbers(partition)) => Some(partition),
        _ => integers::Partition::new(&rows, &candidate, path),
      };
      if let Some(mut partition) = partition {
        charge(rows.len() + witness.len() + 1)?;
        let mut branch = rows.clone();
        let part = partition.specialize(&mut branch);
        if partition.more() {
          pending.push((
            rows,
            candidate.clone(),
            witness.clone(),
            Some(Next::Numbers(partition)),
          ));
        }
        witness.push((first, Choice::Number(part)));
        pending.push((branch, candidate, witness, None));
        continue;
      }
      if let Ok(i) = candidate.binary_search_by(|test| test.path.cmp(path)) {
        // A fixed test restricts the search to its own value.
        specialize(&mut rows, path, Some(&candidate[i].case));
        charge(rows.len())?;
        pending.push((rows, candidate, witness, None));
        continue;
      }

      // If some value is untested, the rows that do not constrain this
      // field apply to every value. Covering that one branch suffices.
      let mut choices = BTreeMap::new();
      if first.choices > 0 {
        for row in &rows {
          let test = &row[0];
          if test.path == *path {
            let index = match test.case {
              Case::Bool(b) => usize::from(!b),
              Case::Tag(i) | Case::Transparent(i, _) | Case::Nullable(_, i) => i,
              _ => unreachable!(),
            };
            choices.insert(index, &test.case);
          }
        }
      }
      if first.choices == 0 || choices.len() < first.choices {
        if first.choices > 0 {
          let index = (0..first.choices)
            .find(|i| !choices.contains_key(i))
            .unwrap();
          witness.push((first.clone(), Choice::Slot(index)));
        }
        specialize(&mut rows, path, None);
        charge(rows.len())?;
        pending.push((rows, candidate, witness, None));
        continue;
      }

      // Every choice was mentioned. Search each independently and stop
      // as soon as any one of them has an uncovered combination.
      for (index, case) in choices.into_iter().rev() {
        charge(rows.len() + witness.len())?;
        let mut branch = rows.clone();
        specialize(&mut branch, path, Some(case));
        let mut example = witness.clone();
        example.push((first.clone(), Choice::Slot(index)));
        pending.push((branch, candidate.clone(), example, None));
      }
    }
    Ok(None)
  }
}

// A retained row either had no test for this field or consumed a
// matching test. None selects a value distinct from all listed cases.
fn specialize(rows: &mut Vec<Cursor>, path: &[Step], selected: Option<&Case>) {
  rows.retain_mut(|row| {
    if row[0].path != path {
      return true;
    }
    let matches = match (&row[0].case, selected) {
      (Case::Exception(base), Some(Case::Exception(kind))) => base.accepts(*kind),
      (case, _) => Some(case) == selected,
    };
    if !matches {
      return false;
    }
    row.start += 1;
    true
  });
}

// Only paths used to prove a hole in the match are expanded. In
// particular, printing an example never unfolds a recursive type forever.
#[derive(Default)]
struct Example {
  choice: Option<Choice>,
  fields: BTreeMap<u32, Example>,
}

impl Example {
  fn render(&self, env: &Environment<'_>, ty: &Ty, span: Span) -> Result<String> {
    let index = match &self.choice {
      Some(Choice::Slot(index)) => *index,
      Some(Choice::Number(range)) => return Ok(range.example()),
      None => 0,
    };
    let field = |i: usize, ty: &Ty, args: &[Ty]| -> Result<String> {
      let Some(node) = self.fields.get(&(i as u32)) else {
        return Ok("_".to_owned());
      };
      if args.is_empty() {
        return node.render(env, ty, span);
      }
      let bound = args.iter().cloned().enumerate().collect();
      let actual =
        substitute(ty, &bound, span)?.ok_or_else(|| span.error("unresolved pattern arguments"))?;
      node.render(env, &actual, span)
    };
    Ok(match ty {
      Ty::Bool => (index == 0).to_string(),
      Ty::NoneType => "None".to_owned(),
      Ty::Union(members) => {
        let member = &members[index];
        if *member == Ty::NoneType {
          "None".to_owned()
        } else {
          format!("{}: {member}", field(1, member, &[])?)
        }
      }
      Ty::Enum(name, args) => {
        let (variant, fields) = &env.enums[name.as_str()][index];
        let mut result = format!("{name}::{variant}");
        if !fields.is_empty() {
          let parts: Vec<_> = fields
            .iter()
            .enumerate()
            .map(|(i, ty)| field(i + 1, ty, args))
            .collect::<Result<_>>()?;
          result.push_str(&format!("({})", parts.join(", ")));
        }
        result
      }
      Ty::List(elem) => {
        let parts = (0..index)
          .map(|i| field(i, elem, &[]))
          .collect::<Result<Vec<_>>>()?;
        format!("[{}]", parts.join(", "))
      }
      Ty::Tuple(types) => {
        let parts: Vec<_> = types
          .iter()
          .enumerate()
          .map(|(i, ty)| field(i, ty, &[]))
          .collect::<Result<_>>()?;
        format!(
          "({}{})",
          parts.join(", "),
          if types.len() == 1 { "," } else { "" }
        )
      }
      Ty::Struct(name, args) => {
        let mut parts = Vec::new();
        let fields = &env.structs[name.as_str()];
        for &key in self.fields.keys() {
          let i = key as usize;
          let (label, ty) = &fields[i];
          parts.push(format!("{label}: {}", field(i, ty, args)?));
        }
        if parts.len() < fields.len() {
          parts.push("..".to_owned());
        }
        format!("{name} {{ {} }}", parts.join(", "))
      }
      _ => "_".to_owned(),
    })
  }
}
