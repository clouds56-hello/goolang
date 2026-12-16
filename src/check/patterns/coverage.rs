//! A row is the conjunction of tests in one unguarded arm. Omitted
//! projections are wildcards. Processing paths lexicographically decides
//! parent tags before any children, so two variants may reuse a slot.

use super::*;
use std::collections::BTreeSet;

const WORK_LIMIT: usize = 4_000_000;

#[derive(Default)]
pub(super) struct Coverage {
  rows: Vec<Vec<Test>>,
  // An open scalar at the root cannot have any subpatterns. Keep large
  // literal switches linear in the number of arms apart from set lookup.
  literals: BTreeSet<Case>,
  work: usize,
}

type Witness<'a> = Vec<(&'a [u32], usize)>;

impl Coverage {
  pub(super) fn add(&mut self, mut tests: Vec<Test>, guarded: bool, span: Span) -> Result<()> {
    tests.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    let unreachable = || span.error("unreachable match arm");
    if let [test] = tests.as_slice()
      && test.path.is_empty()
      && test.choices == 0
    {
      if !self.rows.is_empty() || self.literals.contains(&test.case) {
        return Err(unreachable());
      }
      if !guarded {
        self.literals.insert(tests.pop().unwrap().case);
      }
      return Ok(());
    }
    if self.uncovered(&tests, span)?.is_none() {
      return Err(unreachable());
    }
    if !guarded {
      self.rows.push(tests);
    }
    Ok(())
  }

  pub(super) fn missing(
    &mut self,
    env: &Environment<'_>,
    ty: &Ty,
    span: Span,
  ) -> Result<Option<String>> {
    let Some(witness) = self.uncovered(&[], span)? else {
      return Ok(None);
    };
    let mut example = Example::default();
    for (path, index) in witness {
      let mut cursor = &mut example;
      for &i in path {
        cursor = cursor.fields.entry(i).or_default();
      }
      cursor.choice = Some(index);
    }
    Ok(Some(example.render(env, ty, span)?))
  }

  // Look for one assignment compatible with the candidate and with none
  // of the earlier rows. An empty row covers all remaining assignments.
  // Use an explicit stack: even a shallow tuple may have many fields.
  fn uncovered(&mut self, candidate: &[Test], span: Span) -> Result<Option<Witness<'_>>> {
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
    let initial: Vec<_> = self.rows.iter().map(Vec::as_slice).collect();
    let mut pending = vec![(initial, Vec::new())];
    while let Some((mut rows, mut witness)) = pending.pop() {
      if rows.is_empty() {
        return Ok(Some(witness));
      }
      if rows.iter().any(|row| row.is_empty()) {
        continue;
      }
      let first = rows.iter().map(|r| &r[0]).min_by_key(|t| &t.path).unwrap();
      let path = &first.path;
      if let Ok(i) = candidate.binary_search_by(|test| test.path.cmp(path)) {
        // A fixed test restricts the search to its own value.
        specialize(&mut rows, path, Some(&candidate[i].case));
        charge(rows.len())?;
        pending.push((rows, witness));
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
              Case::Tag(i) => i,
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
          witness.push((path.as_slice(), index));
        }
        specialize(&mut rows, path, None);
        charge(rows.len())?;
        pending.push((rows, witness));
        continue;
      }

      // Every choice was mentioned. Search each independently and stop
      // as soon as any one of them has an uncovered combination.
      for (index, case) in choices.into_iter().rev() {
        charge(rows.len() + witness.len())?;
        let mut branch = rows.clone();
        specialize(&mut branch, path, Some(case));
        let mut example = witness.clone();
        example.push((path.as_slice(), index));
        pending.push((branch, example));
      }
    }
    Ok(None)
  }
}

// A retained row either had no test for this field or consumed a
// matching test. None selects a value distinct from all listed cases.
fn specialize(rows: &mut Vec<&[Test]>, path: &[u32], selected: Option<&Case>) {
  rows.retain_mut(|row| {
    if row[0].path != path {
      return true;
    }
    if Some(&row[0].case) != selected {
      return false;
    }
    *row = &row[1..];
    true
  });
}

// Only paths used to prove a hole in the match are expanded. In
// particular, printing an example never unfolds a recursive type forever.
#[derive(Default)]
struct Example {
  choice: Option<usize>,
  fields: BTreeMap<u32, Example>,
}

impl Example {
  fn render(&self, env: &Environment<'_>, ty: &Ty, span: Span) -> Result<String> {
    let index = self.choice.unwrap_or(0);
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
      Ty::Unit => "()".to_owned(),
      Ty::Union(members) => {
        let member = &members[index];
        if *member == Ty::NoneType {
          "None".to_owned()
        } else {
          format!("{}: {member}", field(1, member, &[])?)
        }
      }
      Ty::Enum(name, args) => {
        let (variant, fields) = &env.enums[name][index];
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
        let fields = &env.structs[name];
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
