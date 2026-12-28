//! Protocols alias a receiver method for method lookup only. Record the
//! written name so all call paths share its signature and visibility.

use super::*;

const EXIT_STATUS: &str = "protocol `exit` with a status requires a `Result<(), E>` or `Outcome<E>` input and a `Result<(), F>` return";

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
  if name == "property" {
    if sig.params.len() != 1 {
      return Err(span.error("a property requires only `self`"));
    }
    return Ok(());
  }
  if name == "setitem" {
    if sig.params.len() != 3 || !sig.defaults.is_empty() || sig.result != Ty::NoneType {
      return Err(
        span.error("protocol `setitem` requires `self`, a key, a value and a `()` result"),
      );
    }
    return Ok(());
  }
  if matches!(
    name,
    "eq" | "add" | "sub" | "mul" | "div" | "lt" | "le" | "gt" | "ge" | "getitem"
  ) {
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
    "exit" if sig.required() == 2 => {
      if sig.params[1].exit_input_error().is_none() {
        return Err(span.error(EXIT_STATUS));
      }
      return Ok(());
    }
    "exit" => None,
    // A cursor's next role can be declared later in the package.
    "iter" => None,
    "next" => {
      if sig.params.len() != 1 || sig.result.step_item(&sig.params[0]).is_none() {
        return Err(
          span
            .error("protocol `next` requires only `self` and a result of `Option<(Item, Self)>`")
            .help("Return `Option::Some((item, successor))` for each item and `Option::None` at the end."),
        );
      }
      return Ok(());
    }
    "len" => Some(Ty::I32),
    "str" => Some(Ty::Str),
    "float" | "int" | "i32" if sig.params.len() != 1 => {
      return Err(span.error(format!("protocol `{name}` requires only `self`")));
    }
    "float" => Some(Ty::Float),
    "int" => Some(Ty::Int),
    "i32" => Some(Ty::I32),
    _ => {
      return Err(
        span
          .error(format!("unknown protocol `{name}`"))
          .help("Choose `enter`, `exit`, `iter`, `next`, `len`, `str`, `float`, `int`, `i32`, `add`, `sub`, `mul`, `div`, `lt`, `le`, `gt`, `ge`, `getitem`, `setitem` or `eq`."),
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

// Both forms need the final result. A status hook can itself use `!`
// to forward an error and infer its outgoing Result.
pub(super) fn check_exit_result(sig: &Signature<'_>) -> Result<()> {
  let Some(role) = sig.protocol.filter(|r| r.value == "exit") else {
    return Ok(());
  };
  if sig.required() == 2 {
    if sig.result.status_error().is_none() {
      return Err(role.span.error(EXIT_STATUS));
    }
  } else if sig.result != Ty::NoneType {
    return Err(role.span.error(format!(
      "protocol `exit` must return None, found {}",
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
      if name == "property" {
        if self
          .structs
          .get(owner)
          .is_some_and(|fields| fields.iter().any(|(field, _)| field == member))
        {
          return Err(
            role
              .span
              .error(format!("property `{member}` conflicts with a stored field")),
          );
        }
        continue;
      }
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
      self.has_comparison |= matches!(name, "lt" | "le" | "gt" | "ge");
      self.private_equality |= name == "eq" && !methods[member].public;
    }
    for sig in &self.functions {
      if let Some(role) = sig.protocol
        && role.value == "iter"
        && !sig.result.is_python()
        && !matches!(sig.result, Ty::Dict(..) | Ty::Set(..))
        && sig.result.sequence_element().is_none()
        && !self.is_cursor(&sig.result)
      {
        return Err(
          role
            .span
            .error(format!(
              "`iter` must return an iterable, found {}",
              sig.result
            ))
            .help("Return a built-in iterable or a type with `#[protocol(next)]`."),
        );
      }
    }
    Ok(())
  }

  pub(crate) fn is_cursor(&self, ty: &Ty) -> bool {
    matches!(ty, Ty::Struct(owner, _) | Ty::Enum(owner, _) if self.protocol_method(owner, "next").is_some())
  }

  // A receiver iter method takes precedence over directly pulling values.
  // A lexical adapter cannot override an explicit next role.
  pub(crate) fn direct_cursor(&self, ty: &Ty) -> bool {
    let (Ty::Struct(owner, _) | Ty::Enum(owner, _)) = ty else {
      return false;
    };
    self.is_cursor(ty)
      && self.protocol_method(owner, "iter").is_none()
      && !self.associated[owner.as_str()]
        .get("iter")
        .is_some_and(|group| group.receiver)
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
