//! Choose only from evidence available before a Python call. A shared
//! result never authorizes applying one alternative's argument hints.

use super::*;

pub(crate) struct Selection<'a> {
  pub name: &'a str,
  pub inputs: Vec<&'a Input>,
  pub result: &'a Ty,
}

impl Callable {
  pub fn overloaded(&self) -> bool {
    !self.alternatives.is_empty()
  }

  fn fallback(&self) -> Selection<'_> {
    Selection {
      name: &self.name,
      inputs: Vec::new(),
      result: &self.result,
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
    let mut choice: Option<Selection<'_>> = None;
    for case in &self.alternatives {
      let Ok(inputs) = self.arguments(case.params.as_deref(), positional, named, span) else {
        continue;
      };
      if !inputs
        .iter()
        .zip(evidence)
        .all(|(input, known)| match (input, known) {
          (Input::Python(expected), Some(actual)) => possible(actual, expected, &accepts),
          _ => true,
        })
      {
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
        });
      }
    }
    Ok(choice.unwrap_or_else(|| self.fallback()))
  }
}

fn possible(actual: &Ty, expected: &Ty, accepts: &impl Fn(&str, &str) -> bool) -> bool {
  if actual == expected {
    return true;
  }
  match (actual, expected) {
    (Ty::PyObject | Ty::Never, _) | (Ty::I32, Ty::Int) => true,
    (Ty::Union(items), _) => items.iter().any(|ty| possible(ty, expected, accepts)),
    (_, Ty::Union(items)) => items.iter().any(|ty| possible(actual, ty, accepts)),
    (Ty::PythonClass(a), Ty::PythonClass(b)) => accepts(a, b),
    (Ty::List(a), Ty::List(b)) => possible(a, b, accepts),
    (Ty::Dict(ak, av), Ty::Dict(bk, bv)) => possible(ak, bk, accepts) && possible(av, bv, accepts),
    (Ty::Tuple(a), Ty::Tuple(b)) => {
      a.len() == b.len() && a.iter().zip(b).all(|(a, b)| possible(a, b, accepts))
    }
    _ => false,
  }
}
