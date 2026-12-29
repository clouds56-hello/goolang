//! Derive diagnostics only for Python-facing error types. A Goo function
//! is still valid when its error has no display implementation, for
//! example when a record contains a closure.

use super::*;

pub(in crate::check) fn python_errors(env: &Environment<'_>, program: &mut Program) {
  let callbacks = program.python_callbacks();
  let mut requests = BTreeMap::new();
  for (id, f) in program.functions.iter().enumerate() {
    if (f.python_export() || Some(id) == program.entry || callbacks.contains(&id))
      && let Some((_, error)) = f.result.result_parts()
    {
      request(&mut requests, id, error);
    }
  }
  if requests.is_empty() {
    return;
  }

  // Keep the generated function indices in the same namespace that
  // derived_call uses. Share formatters across exports and callbacks.
  let base = env.functions.len();
  let mut generated = Generated {
    functions: program.functions.split_off(base),
    ..Generated::default()
  };
  for (ty, users) in requests {
    let span = if users[0] < base {
      program.functions[users[0]].span
    } else {
      generated.functions[users[0] - base].span
    };
    let start = generated.functions.len();
    let index = generated.request(Derived::Display, ty.clone(), span);
    if generated.finish(env).is_err() {
      // Discard every helper requested by the failed derivation. No
      // source-level display requirement should leak into the type.
      generated.functions.truncate(start);
      generated.helpers.retain(|_, slot| *slot < start);
      generated.pending.clear();
      continue;
    }
    for id in users {
      let function = if id < base {
        &mut program.functions[id]
      } else {
        &mut generated.functions[id - base]
      };
      function
        .python_error_formats
        .push((ty.clone(), base + index));
    }
  }
  program.functions.extend(generated.functions);
}

fn request(requests: &mut BTreeMap<Ty, Vec<usize>>, id: usize, error: &Ty) {
  if let Ty::Union(arms) = error {
    for arm in arms {
      request(requests, id, arm);
    }
  } else if !error.is_none_error() && !error.python_output() {
    requests.entry(error.clone()).or_default().push(id);
  }
}
