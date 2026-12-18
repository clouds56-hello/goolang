//! Names introduced by parameters belong to one scope. Check their
//! syntax before inferring a lambda or resolving a function signature.

use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Parameters {
  Function,
  Lambda,
}

pub(crate) fn refutable(pattern: &Pattern) -> Diagnostic {
  pattern.span.error("this pattern can fail to match").help(
    "Use `let ... else`, `if let`, `while let` or a `match` expression to handle the other cases.",
  )
}

impl Parameters {
  pub(crate) fn bindings<T>(self, params: &[(Pattern, T)]) -> Result<Vec<(usize, &Ident)>> {
    let kind = match self {
      Self::Function => "parameter",
      Self::Lambda => "lambda parameter",
    };
    let mut names = Vec::with_capacity(params.len());
    for (slot, (pattern, _)) in params.iter().enumerate() {
      collect(pattern, &mut |name, mutable| {
        if mutable {
          return Err(
            name
              .span
              .error(format!("{kind}s are immutable"))
              .help("Use `let mut` in the body to make a mutable local."),
          );
        }
        if name.value != "_" {
          names.push((slot, name));
        }
        Ok(())
      })?;
    }
    unique(names.iter().map(|&(_, name)| name), kind)?;
    Ok(names)
  }
}

fn collect<'a>(
  pattern: &'a Pattern,
  add: &mut impl FnMut(&'a Ident, bool) -> Result<()>,
) -> Result<()> {
  use PatternKind as P;
  match &pattern.value {
    P::Bind(name, mutable) => add(name, *mutable)?,
    P::At(name, mutable, inner) => {
      add(name, *mutable)?;
      collect(inner, add)?;
    }
    P::Tuple(parts) => {
      for part in parts {
        collect(part, add)?;
      }
    }
    P::Struct { fields, .. } => {
      for (_, field) in fields {
        collect(field, add)?;
      }
    }
    P::List(parts)
      if parts.rest.is_none() || !parts.prefix.is_empty() || !parts.suffix.is_empty() =>
    {
      return Err(refutable(pattern));
    }
    P::List(parts) | P::TupleRest(parts) => {
      for field in &parts.prefix {
        collect(field, add)?;
      }
      if let Some((name, mutable)) = parts.rest.as_ref().and_then(|r| r.binding.as_ref()) {
        add(name, *mutable)?;
      }
      for field in &parts.suffix {
        collect(field, add)?;
      }
    }
    _ => return Err(refutable(pattern)),
  }
  Ok(())
}

impl Signature<'_> {
  // Only a whole input has a label. Names projected from it are locals.
  pub(crate) fn label(&self, slot: usize) -> Option<&Ident> {
    match &self.patterns[slot].value {
      PatternKind::Bind(name, _) | PatternKind::At(name, ..) if name.value != "_" => Some(name),
      _ => None,
    }
  }

  pub(crate) fn argument_name(&self, slot: usize, implicit: usize) -> String {
    self.label(slot).map_or_else(
      || format!("positional argument {}", slot + 1 - implicit),
      |name| format!("argument `{}`", name.value),
    )
  }
}
