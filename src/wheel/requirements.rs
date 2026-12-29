//! Combine the numeric subset of Python requirements from bundled Goo
//! packages and the wheel command. Leave distribution resolution to pip.
use super::{normalized, valid_distribution, valid_release};
use goolang::Package;
use std::{
  cmp::Ordering,
  collections::{BTreeMap, BTreeSet},
};

#[derive(Clone, Copy)]
enum Constraint<'a> {
  Any,
  Minimum(&'a str),
  Pin(&'a str),
}

// Release components are decimal integers without leading zeros. Comparing
// length first handles arbitrary precision. Missing components are zero.
fn parts(release: &str) -> impl Iterator<Item = (usize, &str)> {
  release
    .trim_end_matches(".0")
    .split('.')
    .map(|part| (part.len(), part))
}

impl<'a> Constraint<'a> {
  fn parse(text: &'a str) -> Option<(&'a str, Self)> {
    let (name, constraint) = if let Some((name, release)) = text.split_once(">=") {
      (name, Self::Minimum(release))
    } else if let Some((name, release)) = text.split_once("==") {
      (name, Self::Pin(release))
    } else {
      (text, Self::Any)
    };
    if let Self::Minimum(version) | Self::Pin(version) = constraint
      && !valid_release(version)
    {
      return None;
    }
    valid_distribution(name).then_some((name, constraint))
  }

  // The tighter constraint wins. None means their intersection is empty.
  fn strength(self, other: Self) -> Option<Ordering> {
    use Constraint::{Any, Minimum, Pin};
    use Ordering::{Equal, Greater, Less};
    match (self, other) {
      (Any, Any) => Some(Equal),
      (Any, _) => Some(Less),
      (_, Any) => Some(Greater),
      (Minimum(a), Minimum(b)) => Some(parts(a).cmp(parts(b))),
      (Pin(a), Pin(b)) => parts(a).eq(parts(b)).then_some(Equal),
      (Pin(pin), Minimum(min)) => parts(pin).ge(parts(min)).then_some(Greater),
      (Minimum(min), Pin(pin)) => parts(pin).ge(parts(min)).then_some(Less),
    }
  }
}

struct Requirement<'a> {
  text: &'a str,
  constraint: Constraint<'a>,
  source: String,
}

pub(super) fn collect<'a>(
  package: &'a Package,
  cli: &'a [String],
  runtime: &'a [String],
) -> Result<impl Iterator<Item = &'a str>, String> {
  let mut merged = BTreeMap::<String, Requirement>::new();
  let manifests = package
    .python_requirements()
    .map(|(path, items)| (format!("[python].requires in {}", path.display()), items));
  for (source, items) in manifests.chain([
    ("--requires".to_owned(), cli),
    ("compiled runtime".to_owned(), runtime),
  ]) {
    let mut seen = BTreeSet::new();
    for item in items {
      let text = item.as_str();
      let (name, constraint) = Constraint::parse(text).ok_or_else(|| {
        format!(
          "invalid {source} {text:?}. Use a distribution name, optionally followed by >= or == and a numeric release."
        )
      })?;
      let key = normalized(name);
      if !seen.insert(key.clone()) {
        return Err(format!("duplicate Python dependency {name:?} in {source}"));
      }
      if let Some(old) = merged.get(&key) {
        match constraint.strength(old.constraint) {
          None => {
            return Err(format!(
              "conflicting Python requirements: {:?} from {} and {text:?} from {source}",
              old.text, old.source
            ));
          }
          Some(Ordering::Less) => continue,
          Some(Ordering::Equal) if text >= old.text => continue,
          _ => {}
        }
      }
      merged.insert(
        key,
        Requirement {
          text,
          constraint,
          source: source.clone(),
        },
      );
    }
  }
  Ok(merged.into_values().map(|req| req.text))
}
