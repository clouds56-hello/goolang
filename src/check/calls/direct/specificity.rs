//! Compare *signatures*, including the repeated variables in a generic
//! signature. A runtime hierarchy question is relevant only if the two
//! candidates match and no other argument already rules out coverage.

use super::*;
use std::collections::BTreeSet;

pub(super) type ClassPair = (String, String);

pub(super) enum Coverage {
  Never,
  Always,
  // Each specific member must have at least one covering general member.
  Classes(BTreeSet<BTreeSet<ClassPair>>),
}

pub(super) enum Preference {
  First,
  Second,
  Neither,
  Runtime(Coverage, Coverage),
}

fn members(ty: &Ty) -> &[Ty] {
  match ty {
    Ty::Union(items) => items,
    _ => std::slice::from_ref(ty),
  }
}

// An exact scalar is narrower than a live class accepting that built-in.
// The reverse is never true, since a class can also admit subclasses.
fn class_path(ty: &Ty) -> Option<String> {
  Some(match ty {
    Ty::NoneType => "types.NoneType".to_owned(),
    Ty::Bool | Ty::Int | Ty::Str | Ty::Float | Ty::Bytes | Ty::Complex => format!("builtins.{ty}"),
    Ty::Exception(kind) => format!("builtins.{}", kind.name()),
    _ => ty.python_class()?.to_string(),
  })
}

impl Candidate<'_> {
  fn covers(&self, other: &Self, b: &Builder<'_, '_>, span: Span) -> Result<Coverage> {
    let mut bindings = Substitution::new();
    let mut checks = BTreeSet::new();
    for (general, specific) in self.layout.formal.iter().zip(other.layout.formal.iter()) {
      if b
        .env
        .transparent
        .accepts_argument(general, specific, &mut bindings, span)?
      {
        continue;
      }
      if general.has_param() || specific.has_param() {
        return Ok(Coverage::Never);
      }
      'member: for child in members(specific) {
        let mut alternatives = BTreeSet::new();
        for parent in members(general) {
          if crate::types::accepts(parent, child, &mut Substitution::new())
            || b.shared_dictionary_matches(child, parent, span)
            || (*parent == Ty::PyObject && runtime::testable(parent, child))
          {
            continue 'member;
          }
          let (Some(parent_path), Some(child_path)) = (parent.python_class(), class_path(child))
          else {
            continue;
          };
          if parent_path.as_str() == child_path {
            // Only an exact built-in supplies extra information here.
            // The same class cannot order two erased item contracts.
            if child.python_class().is_none() {
              continue 'member;
            }
          } else if runtime::compatible_items(child, parent) {
            alternatives.insert((child_path, parent_path.to_string()));
          }
        }
        if alternatives.is_empty() {
          return Ok(Coverage::Never);
        }
        checks.insert(alternatives);
      }
    }
    Ok(if checks.is_empty() {
      Coverage::Always
    } else {
      Coverage::Classes(checks)
    })
  }

  pub(super) fn compare(
    &self,
    other: &Self,
    b: &Builder<'_, '_>,
    span: Span,
  ) -> Result<Preference> {
    use Coverage::*;
    use Preference::*;
    use std::cmp::Ordering;
    // A known strict inclusion such as List<int> in Sequence<int> takes
    // precedence over evaluating a speculative reverse subclass test.
    Ok(
      match (self.covers(other, b, span)?, other.covers(self, b, span)?) {
        (Always, Always) => match self.layout.omitted.len().cmp(&other.layout.omitted.len()) {
          Ordering::Less => First,
          Ordering::Greater => Second,
          Ordering::Equal => Neither,
        },
        (Always, _) => Second,
        (_, Always) => First,
        (Never, Never) => Neither,
        (a, b) => Runtime(a, b),
      },
    )
  }
}
