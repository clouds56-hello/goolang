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
  pub(crate) fn label(pattern: &Pattern) -> Option<&Ident> {
    match &pattern.value {
      PatternKind::Bind(name, _) | PatternKind::At(name, ..) if name.value != "_" => Some(name),
      _ => None,
    }
  }

  pub(crate) fn bindings<'a, T>(
    self,
    env: &Environment<'_>,
    params: &'a [(Pattern, T)],
  ) -> Result<Vec<(usize, &'a Ident)>> {
    let kind = match self {
      Self::Function => "parameter",
      Self::Lambda => "lambda parameter",
    };
    let mut bindings = ParameterNames {
      env,
      kind,
      slot: 0,
      names: Vec::with_capacity(params.len()),
    };
    for (slot, (pattern, _)) in params.iter().enumerate() {
      bindings.slot = slot;
      bindings.collect(pattern, false)?;
    }
    unique(bindings.names.iter().map(|&(_, name)| name), kind)?;
    Ok(bindings.names)
  }
}

struct ParameterNames<'a, 'e> {
  env: &'e Environment<'e>,
  kind: &'static str,
  slot: usize,
  names: Vec<(usize, &'a Ident)>,
}

impl<'a> ParameterNames<'a, '_> {
  fn add(&mut self, name: &'a Ident, mutable: bool) -> Result<()> {
    if mutable {
      return Err(
        name
          .span
          .error(format!("{}s are immutable", self.kind))
          .help("Use `let mut` in the body to make a mutable local."),
      );
    }
    if name.value != "_" {
      self.names.push((self.slot, name));
    }
    Ok(())
  }

  fn collect(&mut self, pattern: &'a Pattern, alternative: bool) -> Result<()> {
    use PatternKind as P;
    match &pattern.value {
      P::Bind(name, mutable) => self.add(name, *mutable)?,
      P::At(name, mutable, inner) => {
        self.add(name, *mutable)?;
        self.collect(inner, alternative)?;
      }
      P::Variant(path, _, _)
        if !alternative
          && let Some(Ty::Enum(key, _)) = self.env.lookup_type(&path.name)
          && self.env.enums[key.as_str()].len() != 1 =>
      {
        return Err(refutable(pattern));
      }
      P::Tuple(parts) | P::Variant(_, _, parts) => {
        for part in parts {
          self.collect(part, alternative)?;
        }
      }
      // The type checker verifies that all alternatives introduce the
      // same bindings. Count them once for labels and later defaults.
      P::Or(choices) => {
        self.collect(&choices[0], true)?;
        let end = self.names.len();
        for choice in &choices[1..] {
          self.collect(choice, true)?;
          self.names.truncate(end);
        }
      }
      P::Typed(inner, _) if alternative => self.collect(inner, true)?,
      P::Struct { fields, .. } => {
        for (_, field) in fields {
          self.collect(field, alternative)?;
        }
      }
      P::List(parts)
        if !alternative
          && (parts.rest.is_none() || !parts.prefix.is_empty() || !parts.suffix.is_empty()) =>
      {
        return Err(refutable(pattern));
      }
      P::List(parts) | P::TupleRest(parts) => {
        for field in &parts.prefix {
          self.collect(field, alternative)?;
        }
        if let Some((name, mutable)) = parts.rest.as_ref().and_then(|r| r.binding.as_ref()) {
          self.add(name, *mutable)?;
        }
        for field in &parts.suffix {
          self.collect(field, alternative)?;
        }
      }
      // A range may cover all of i32. None can also be a singleton type.
      P::Range(_) | P::Literal(Constant::None) => {}
      _ if alternative => {}
      _ => return Err(refutable(pattern)),
    }
    Ok(())
  }
}

impl Signature<'_> {
  pub(super) fn check_python_method(&self) -> Result<()> {
    if !self.generics.is_empty() || self.required() == 0 {
      return Err(
        self
          .name
          .span
          .error("`#[python(method)]` needs a non-generic function with a required first parameter")
          .help("Use `self` or a named input such as `model: Module` for the instance."),
      );
    }
    Ok(())
  }

  pub(super) fn check_python_raises(&self) -> Result<()> {
    if !self.generics.is_empty() {
      return Err(
        self
          .name
          .span
          .error("`#[python(raises)]` needs a non-generic function"),
      );
    }
    if !matches!(
      self.result.outcome().and_then(|out| out.error),
      Some(Ty::Str | Ty::PyObject)
    ) {
      return Err(self.name.span.error(format!(
        "`#[python(raises)]` requires Result<T, str> or Result<T, PyObject>, found {}",
        self.result
      )));
    }
    Ok(())
  }

  pub(super) fn check_python_defaults(&self) -> Result<()> {
    if !self.generics.is_empty() || self.defaults.is_empty() {
      return Err(
        self
          .name
          .span
          .error("`#[python(defaults)]` needs a non-generic function with at least one default"),
      );
    }
    for slot in self.required()..self.params.len() {
      if let Some(ParameterDefault::Using(name)) = self.default_at(slot) {
        return Err(
          name
            .span
            .error("`#[python(defaults)]` cannot supply a `using` parameter"),
        );
      }
      if self.label(slot).is_none() {
        return Err(
          self.patterns[slot]
            .span
            .error("a Python default needs a parameter name")
            .help("Name the whole argument, for example `pair @ (x, y)`."),
        );
      }
    }
    Ok(())
  }

  // Only a whole input has a label. Names projected from it are locals.
  pub(crate) fn label(&self, slot: usize) -> Option<&Ident> {
    Parameters::label(self.patterns[slot])
  }

  pub(crate) fn labels(&self, implicit: usize) -> Vec<Option<String>> {
    (implicit..self.params.len())
      .map(|i| self.label(i).map(|name| name.value.clone()))
      .collect()
  }

  pub(crate) fn argument_name(&self, slot: usize, implicit: usize) -> String {
    self.label(slot).map_or_else(
      || format!("positional argument {}", slot + 1 - implicit),
      |name| format!("argument `{}`", name.value),
    )
  }
}
