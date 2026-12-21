//! Python's iteration protocol supplies the same item type to a loop,
//! a direct cursor call and each column of a zipped iterator.

use super::*;

impl Interfaces {
  // The iterator and subscript protocols are independent. In particular,
  // Python mappings normally yield keys while indexing returns values.
  pub fn loop_item(&self, scopes: &Scopes, ty: &Ty, span: Span) -> Ty {
    self
      .iteration_item(scopes, ty, span)
      .unwrap_or(Ty::PyObject)
  }

  fn iteration_item(&self, scopes: &Scopes, ty: &Ty, span: Span) -> Option<Ty> {
    if let Some(item) = ty.python_item() {
      return Some(item.clone());
    }
    let signature = self.protocol(scopes, ty, span, "__iter__", |m| m.iter.as_ref())?;
    let selected = signature.select(0, &[], span, &[], |_, _| false).ok()?;
    match selected.result {
      Ty::PythonIterator(item) => Some(item.as_ref().clone()),
      _ => None,
    }
  }

  // Arguments are numbered in evaluation order, with keyword values
  // after the positional arguments. Request evidence only for the
  // source columns and a possible default. Python handles start and strict.
  pub fn iteration_result(
    &self,
    scopes: &Scopes,
    span: Span,
    path: &str,
    positional: usize,
    named: &[(Ident, Expr)],
    mut argument: impl FnMut(usize) -> Option<Ty>,
  ) -> Option<Ty> {
    let mut item = |index| self.iteration_item(scopes, &argument(index)?, span);
    let row = match path {
      "builtins.iter" if positional == 1 && named.is_empty() => item(0)?,
      "builtins.next" if matches!(positional, 1 | 2) && named.is_empty() => {
        let Ty::PythonIterator(value) = argument(0)? else {
          return None;
        };
        return Some(if positional == 1 {
          *value
        } else {
          value.with_python_default(argument(1)?)
        });
      }
      "builtins.enumerate" => {
        let index = enumerate_source(positional, named)?;
        Ty::Tuple(vec![Ty::Int, item(index)?])
      }
      "builtins.zip"
        if named.is_empty() || matches!(named, [(key, _)] if key.value == "strict") =>
      {
        let mut fields = Vec::new();
        let mut size = TypeSize::default();
        let mut known = false;
        for index in 0..positional {
          let field = item(index);
          known |= field.is_some();
          let ty = field.unwrap_or(Ty::PyObject);
          size.include(&ty, span).ok()?;
          fields.push(ty);
        }
        if !known {
          return None;
        }
        Ty::Tuple(fields)
      }
      _ => return None,
    };
    Some(Ty::PythonIterator(Box::new(row)))
  }
}

fn enumerate_source(positional: usize, named: &[(Ident, Expr)]) -> Option<usize> {
  if positional > 2 {
    return None;
  }
  let mut source = (positional > 0).then_some(0);
  let mut start = positional == 2;
  for (index, (key, _)) in named.iter().enumerate() {
    match key.value.as_str() {
      "iterable" if source.is_none() => source = Some(positional + index),
      "start" if !start => start = true,
      _ => return None,
    }
  }
  source
}
