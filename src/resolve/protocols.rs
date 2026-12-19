//! Protocols alias a receiver method for method lookup only. Record the
//! written name so all call paths share its signature and visibility.

use super::*;

pub(super) fn check(
  role: &Ident,
  imp: &Implementation,
  multi: bool,
  sig: &Signature<'_>,
) -> Result<()> {
  let span = role.span;
  if !imp.receiver {
    return Err(
      span
        .error("`#[protocol]` requires a receiver method")
        .help("Use `self` as the first parameter of the method."),
    );
  }
  if multi || sig.generics.len() != imp.slots {
    return Err(
      span
        .error("a protocol method cannot be overloaded or declare type parameters")
        .help("Use one method for the role. Type parameters on the `impl` are allowed."),
    );
  }
  let name = role.value.as_str();
  if matches!(name, "eq" | "add" | "getitem") {
    if sig.params.len() != 2 || !sig.defaults.is_empty() {
      return Err(
        span
          .error(format!(
            "protocol `{name}` requires `self` and one required argument"
          ))
          .help("Use two parameters without defaults or `using` callbacks."),
      );
    }
    if name == "eq" && (sig.params[1] != sig.params[0] || sig.result != Ty::Bool) {
      return Err(
        span
          .error("protocol `eq` requires a second `Self` and a `bool` result")
          .help("Use `fn same(self, other: Self) -> bool { ... }`."),
      );
    }
    return Ok(());
  }
  let expected = match name {
    "enter" => None,
    "exit" => Some(Ty::Unit),
    "iter" => {
      if !matches!(sig.result, Ty::Dict(..) | Ty::Set(..))
        && sig.result.sequence_element().is_none()
      {
        return Err(
          span
            .error(format!(
              "`iter` must return an iterable, found {}",
              sig.result
            ))
            .help("Return a list, range or another built-in iterable."),
        );
      }
      None
    }
    "len" => Some(Ty::I32),
    "str" => Some(Ty::Str),
    _ => {
      return Err(
        span
          .error(format!("unknown protocol `{name}`"))
          .help("Choose `enter`, `exit`, `iter`, `len`, `str`, `add`, `getitem` or `eq`."),
      );
    }
  };
  if !sig.accepts_count(1) {
    return Err(
      span
        .error(format!(
          "protocol `{name}` must accept a call with only `self`"
        ))
        .help("Remove extra parameters or give them defaults."),
    );
  }
  if let Some(expected) = expected
    && sig.result != expected
  {
    return Err(span.error(format!(
      "protocol `{name}` must return {expected}, found {}",
      sig.result
    )));
  }
  Ok(())
}

impl<'a> Environment<'a> {
  // See every ordinary method before checking for conflicting roles.
  pub(super) fn collect_protocols(&mut self) -> Result<()> {
    for sig in &self.functions {
      let Some(role) = sig.protocol else { continue };
      let (owner, member) = sig.name.value.rsplit_once("::").unwrap();
      let name = role.value.as_str();
      let methods = &self.associated[owner];
      if let Some(other) = self
        .protocols
        .entry(owner)
        .or_default()
        .insert(name, member)
      {
        return Err(
          role
            .span
            .error(format!("duplicate protocol `{name}`"))
            .previous(methods[other].declaration),
        );
      }
      if name != member
        && let Some(group) = methods.get(name)
        && group.receiver
      {
        return Err(
          role
            .span
            .error(format!(
              "protocol `{name}` conflicts with an existing method"
            ))
            .previous(group.declaration)
            .help("Keep a single receiver method for this role."),
        );
      }
      self.method_names.insert(name);
      self.has_addition |= name == "add";
      self.private_equality |= name == "eq" && !methods[member].public;
    }
    Ok(())
  }

  pub(crate) fn protocol_method(&self, owner: &str, role: &str) -> Option<&'a str> {
    self.protocols.get(owner)?.get(role).copied()
  }

  // A generated comparison can descend into a component with a private
  // method, even when the outer type is a list or a tuple.
  pub(crate) fn equality_scope(&self, span: Span) -> usize {
    if self.private_equality {
      self.scopes.package_id(span)
    } else {
      0
    }
  }
}
