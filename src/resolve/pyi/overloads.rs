//! Choose only from evidence available before a Python call. A shared
//! result never authorizes applying one alternative's argument hints.

use super::*;

pub(crate) struct Selection<'a> {
  pub name: &'a str,
  pub inputs: Vec<&'a Input>,
  pub result: &'a Ty,
  pub discard: bool,
}

const MAX_COMBINATIONS: usize = 64;

impl Callable {
  pub fn overloaded(&self) -> bool {
    !self.alternatives.is_empty()
  }

  // A regular dynamic call can defer an unknown overload to Python.
  // For an interface, also rule out a known set with no possible match.
  pub fn requirement(
    &self,
    params: &[Ty],
    span: Span,
    accepts: impl Fn(&str, &str) -> bool,
  ) -> Result<Selection<'_>> {
    if self.overloaded()
      && !self.alternatives.iter().any(|case| {
        self
          .arguments(case.params.as_deref(), params.len(), &[], span)
          .is_ok_and(|inputs| {
            inputs
              .iter()
              .zip(params)
              .all(|(input, actual)| match input {
                Input::Python(expected) => compatible(actual, expected, &accepts) != Fit::No,
                _ => true,
              })
          })
      })
    {
      return Err(span.error(format!("no compatible Python overload of `{}`", self.name)));
    }
    let evidence = params.iter().cloned().map(Some).collect::<Vec<_>>();
    self.select(params.len(), &[], span, &evidence, accepts)
  }
  fn fallback(&self) -> Selection<'_> {
    Selection {
      name: &self.name,
      inputs: Vec::new(),
      result: &self.result,
      discard: self.discard,
    }
  }

  pub fn expanded(&self) -> Selection<'_> {
    let mut choice = self.fallback();
    if let Some(first) = self.alternatives.first()
      && self
        .alternatives
        .iter()
        .all(|other| other.result == first.result)
    {
      choice.result = &first.result;
    }
    choice
  }

  pub fn select(
    &self,
    positional: usize,
    named: &[(Ident, Expr)],
    span: Span,
    evidence: &[Option<Ty>],
    accepts: impl Fn(&str, &str) -> bool,
  ) -> Result<Selection<'_>> {
    if !self.overloaded() {
      return Ok(Selection {
        inputs: self.arguments(self.params.as_deref(), positional, named, span)?,
        ..self.fallback()
      });
    }
    // Check all combinations of union arguments, including mixed pairs.
    let mut covered = [false; MAX_COMBINATIONS];
    let mut count = 1;
    for ty in evidence.iter().flatten() {
      if let Ty::Union(items) = ty {
        count *= items.len();
        if count > covered.len() {
          return Ok(self.fallback());
        }
      }
    }
    let covered = &mut covered[..count];
    let mut choice: Option<Selection<'_>> = None;
    for case in &self.alternatives {
      let Ok(inputs) = self.arguments(case.params.as_deref(), positional, named, span) else {
        continue;
      };
      if !cover_cases(&inputs, evidence, covered, &accepts) {
        continue;
      }
      if let Some(current) = &mut choice {
        if current.result != &case.result {
          return Ok(self.fallback());
        }
        current.inputs.clear();
      } else {
        choice = Some(Selection {
          name: &self.name,
          inputs,
          result: &case.result,
          discard: false,
        });
      }
    }
    if covered.contains(&false) {
      return Ok(self.fallback());
    }
    Ok(choice.unwrap_or_else(|| self.fallback()))
  }
}

// A case can contribute a conflicting result without covering the
// entire argument. For example, list[int] is possible for a list of
// int | str, but the list could also contain a mixture of both.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
  No,
  Partial,
  Full,
}

// Python receives the original object or the usual collection conversion.
// An unclassified live object may be iterable. Probing it for an item to
// decide between overloads could run user code and consume that item.
fn sequence_items(actual: &Ty, fits: impl Fn(&Ty) -> Fit) -> Fit {
  match actual {
    Ty::PythonSequence(ty) | Ty::PythonList(ty) => fits(ty),
    Ty::Tuple(fields) => fields.iter().map(fits).min().unwrap_or(Fit::Full),
    ty if ty.is_python() => Fit::Partial,
    ty => ty.sequence_element().map_or(Fit::No, fits),
  }
}

pub(crate) fn supplies_collection(
  actual: &Ty,
  target: &Ty,
  accepts: &impl Fn(&str, &str) -> bool,
) -> bool {
  target.has_collection_input() && compatible(actual, target, accepts) == Fit::Full
}

fn cover_cases(
  inputs: &[&Input],
  evidence: &[Option<Ty>],
  covered: &mut [bool],
  accepts: &impl Fn(&str, &str) -> bool,
) -> bool {
  let mut fits = [Fit::Full; MAX_COMBINATIONS];
  let fits = &mut fits[..covered.len()];
  // The first union varies fastest. Each arm of the next union
  // spans a block of all combinations of the preceding arguments.
  let mut width = 1;
  for (input, known) in inputs.iter().zip(evidence) {
    let Some(actual) = known else { continue };
    let arms = match actual {
      Ty::Union(items) => items.as_slice(),
      ty => std::slice::from_ref(ty),
    };
    if let Input::Python(expected) = input {
      for (index, arm) in arms.iter().enumerate() {
        let fit = compatible(arm, expected, accepts);
        if fit == Fit::Full {
          continue;
        }
        if arms.len() == 1 && fit == Fit::No {
          return false;
        }
        for block in fits.chunks_mut(width).skip(index).step_by(arms.len()) {
          for slot in block {
            *slot = (*slot).min(fit);
          }
        }
      }
    }
    width *= arms.len();
  }
  for (&fit, hit) in fits.iter().zip(covered) {
    *hit |= fit == Fit::Full;
  }
  fits.iter().any(|fit| *fit != Fit::No)
}

fn compatible(actual: &Ty, expected: &Ty, accepts: &impl Fn(&str, &str) -> bool) -> Fit {
  use Fit::*;
  if actual == expected {
    return Full;
  }
  let item_fit = |a: &Ty, b: &Ty| {
    if *b == Ty::PyObject {
      Full
    } else {
      compatible(a, b, accepts)
    }
  };
  match (actual, expected) {
    (Ty::PyObject | Ty::Never, _) | (Ty::I32, Ty::Int) => Full,
    (Ty::Union(items), _) => {
      let mut fits = items.iter().map(|ty| compatible(ty, expected, accepts));
      let first = fits.next().unwrap();
      if fits.all(|fit| fit == first) {
        first
      } else {
        Partial
      }
    }
    (_, Ty::Union(items)) => items
      .iter()
      .map(|ty| compatible(actual, ty, accepts))
      .max()
      .unwrap(),
    (ty, target) if ty.widens_python_to(target) || ty.python_subclass_of(target, accepts) => Full,
    (_, Ty::PythonIterable(item)) => match actual {
      Ty::PythonIterator(ty)
      | Ty::PythonIterable(ty)
      | Ty::PythonMapping(ty, _)
      | Ty::PythonDict(ty, _)
      | Ty::PythonSet(ty)
      | Ty::Dict(ty, _)
      | Ty::Set(ty, _) => item_fit(ty, item),
      _ => sequence_items(actual, |ty| item_fit(ty, item)),
    },
    (_, Ty::PythonSequence(item)) => sequence_items(actual, |ty| item_fit(ty, item)),
    (Ty::List(a) | Ty::PythonList(a), Ty::PythonList(b))
    | (Ty::Set(a, false) | Ty::PythonSet(a), Ty::PythonSet(b)) => item_fit(a, b),
    (Ty::List(a), Ty::List(b)) => compatible(a, b, accepts),
    (Ty::Dict(ak, av), Ty::Dict(bk, bv)) => {
      compatible(ak, bk, accepts).min(compatible(av, bv, accepts))
    }
    (Ty::Dict(ak, av) | Ty::PythonDict(ak, av), Ty::PythonDict(bk, bv))
    | (
      Ty::Dict(ak, av) | Ty::PythonDict(ak, av) | Ty::PythonMapping(ak, av),
      Ty::PythonMapping(bk, bv),
    ) => item_fit(ak, bk).min(item_fit(av, bv)),
    // Known concrete containers distinguish overloads without probing
    // a single element. An arbitrary Python class still needs a check.
    (
      Ty::PythonDict(..) | Ty::PythonList(_) | Ty::PythonSet(_),
      Ty::PythonDict(..) | Ty::PythonList(_) | Ty::PythonSet(_),
    ) => No,
    (ty, Ty::PythonMapping(..) | Ty::PythonDict(..) | Ty::PythonList(_) | Ty::PythonSet(_))
      if ty.is_python() =>
    {
      Partial
    }
    (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => a
      .iter()
      .zip(b)
      .map(|(a, b)| compatible(a, b, accepts))
      .min()
      .unwrap_or(Full),
    _ => No,
  }
}
