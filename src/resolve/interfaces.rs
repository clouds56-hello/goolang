//! An interface describes receiver operations. Resolve its method types
//! here, where aliases, imports and type parameters have their usual scope.

use super::*;
use crate::types::substitute;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InterfaceRole {
  Len,
  GetItem,
}

impl InterfaceRole {
  pub fn name(self) -> &'static str {
    match self {
      Self::Len => "len",
      Self::GetItem => "getitem",
    }
  }

  fn check(role: &Ident, args: &[Ty], result: &Ty) -> Result<Self> {
    match role.value.as_str() {
      "len" if args.is_empty() && matches!(result, Ty::I32 | Ty::Int) => Ok(Self::Len),
      "getitem" if args.len() == 1 => Ok(Self::GetItem),
      "len" => Err(
        role
          .span
          .error("interface protocol `len` requires only `self` and an `i32` or `int` result"),
      ),
      "getitem" => Err(
        role
          .span
          .error("interface protocol `getitem` requires `self` and one key"),
      ),
      _ => Err(
        role
          .span
          .error(format!("unsupported interface protocol `{}`", role.value))
          .help("Use `len` or `getitem` on an interface method."),
      ),
    }
  }
}

#[derive(Debug)]
pub(crate) struct Requirement<'a> {
  pub name: &'a Ident,
  pub role: Option<InterfaceRole>,
  /// A bound method type. The caller supplies its receiver separately.
  pub signature: Ty,
}

impl Requirement<'_> {
  pub fn operation(&self, span: Span) -> Ident {
    span.at(
      self
        .role
        .map(InterfaceRole::name)
        .unwrap_or(&self.name.value)
        .to_owned(),
    )
  }

  fn matches(&self, name: &str, role: Option<InterfaceRole>) -> bool {
    // A named getitem alone does not grant bracket access.
    if role == Some(InterfaceRole::GetItem) {
      return self.role == role;
    }
    self.name.value == name || self.role.is_some_and(|r| r.name() == name)
  }

  pub fn specialize(&self, args: &[Ty], span: Span) -> Result<Ty> {
    let bound = args.iter().cloned().enumerate().collect();
    substitute(&self.signature, &bound, span)?
      .ok_or_else(|| span.error("unresolved interface arguments"))
  }
}

impl<'a> Environment<'a> {
  // Host code cannot construct or interpret a method table. Propagate this
  // through nested records and variants after resolving every declaration.
  // The reverse edges also handle cycles without recursing through fields.
  pub(super) fn check_interface_exports(&mut self) -> Result<()> {
    if self.interfaces.is_empty() {
      return Ok(());
    }
    fn names<'a>(ty: &'a Ty, visit: &mut impl FnMut(&'a str)) {
      if let Ty::Interface(key, _) | Ty::Struct(key, _) | Ty::Enum(key, _) = ty {
        visit(key.as_str());
      }
      for part in ty.parts() {
        names(part, visit);
      }
    }
    let mut users = BTreeMap::<&str, Vec<&str>>::new();
    for (owner, fields) in &self.structs {
      for (_, ty) in fields {
        names(ty, &mut |name| users.entry(name).or_default().push(owner));
      }
    }
    for (owner, variants) in &self.enums {
      for ty in variants.iter().flat_map(|(_, fields)| fields) {
        names(ty, &mut |name| users.entry(name).or_default().push(owner));
      }
    }
    let mut pending: Vec<_> = self.interfaces.keys().map(String::as_str).collect();
    let mut internal = BTreeSet::new();
    while let Some(name) = pending.pop() {
      if internal.insert(name)
        && let Some(more) = users.remove(name)
      {
        pending.extend(more);
      }
    }
    for sig in &mut self.functions {
      if !sig.public
        && sig.binding.is_none()
        && !sig.python_defaults
        && !sig.python_method
        && !sig.python_raises
      {
        continue;
      }
      let mut hidden = false;
      for ty in sig.params.iter().chain([&sig.result]) {
        names(ty, &mut |name| hidden |= internal.contains(name));
      }
      if hidden {
        if sig.python_defaults || sig.python_method || sig.python_raises || sig.binding.is_some() {
          return Err(
            sig
              .name
              .span
              .error("an interface requires a Goo function body and a separate host wrapper"),
          );
        }
        sig.public = false;
      }
    }
    Ok(())
  }

  pub(super) fn define_interface(
    &mut self,
    name: &Ident,
    params: &[Ident],
    methods: &'a [InterfaceMethod],
  ) -> Result<()> {
    if methods.is_empty() {
      return Err(name.span.error("an interface needs at least one method"));
    }
    unique(methods.iter().map(|m| &m.name), "interface method")?;
    let names: BTreeMap<_, _> = methods
      .iter()
      .map(|m| (m.name.value.as_str(), m.name.span))
      .collect();
    let mut roles = BTreeMap::new();
    let mut requirements = Vec::with_capacity(methods.len());
    for method in methods {
      if method.name.value == "_" {
        return Err(method.name.span.error("an interface method needs a name"));
      }
      self.method_names.insert(&method.name.value);
      unique(
        method
          .params
          .iter()
          .map(|(name, _)| name)
          .filter(|name| name.value != "_"),
        "parameter",
      )?;
      let mut inputs = Vec::new();
      for (input, ty) in &method.params {
        if input.value == "self" {
          return Err(input.span.error("duplicate receiver `self`"));
        }
        inputs.push(self.ty(ty, params)?);
      }
      let result = self.ty(&method.result, params)?;
      let role = if let Some(attr) = &method.protocol {
        let role = InterfaceRole::check(attr, &inputs, &result)?;
        let name = role.name();
        if let Some(previous) = roles.insert(name, attr.span) {
          return Err(
            attr
              .span
              .error(format!("duplicate interface protocol `{name}`"))
              .previous(previous),
          );
        }
        if method.name.value != name
          && let Some(&previous) = names.get(name)
        {
          return Err(
            attr
              .span
              .error(format!(
                "protocol `{name}` conflicts with an interface method"
              ))
              .previous(previous),
          );
        }
        self.method_names.insert(name);
        Some(role)
      } else {
        None
      };
      requirements.push(Requirement {
        name: &method.name,
        role,
        signature: Ty::function(inputs, result),
      });
    }
    self.interfaces.insert(name.value.clone(), requirements);
    Ok(())
  }

  pub(crate) fn interface_method(
    &self,
    ty: &Ty,
    name: &str,
    role: Option<InterfaceRole>,
    span: Span,
  ) -> Result<Option<(usize, Ty)>> {
    let Ty::Interface(key, args) = ty else {
      return Ok(None);
    };
    self.interfaces[key.as_str()]
      .iter()
      .enumerate()
      .find(|(_, req)| req.matches(name, role))
      .map(|(index, req)| Ok((index, req.specialize(args, span)?)))
      .transpose()
  }
}
