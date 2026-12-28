//! Python interface declarations contain types and labels only. A
//! missing optional argument is passed through to the Python default.

use super::*;

impl Parser<'_> {
  pub(super) fn starts_pyi(&self) -> bool {
    self.text() == "#"
      && self.tokens[self.pos..]
        .iter()
        .take(4)
        .map(|t| t.value.text())
        .eq(["#", "[", "pyi", "]"])
  }

  pub(super) fn pyi(&mut self, module: &mut Module) -> Result<()> {
    self.pos += 4;
    if self.eat("impl") {
      let owner = self.path_name(PathUse::Type)?;
      module
        .python_stubs
        .extend(self.python_members(&owner, false)?);
    } else if self.text() == "fn" {
      module.python_stubs.push(self.python_signature(None)?);
    } else if matches!(self.text(), "pub" | "type") {
      let public = self.eat("pub");
      self.expect("type")?;
      let name = self.ident()?;
      if self.text() == "<" {
        return Err(
          self
            .span()
            .error("Python views cannot declare type parameters"),
        );
      }
      self.expect(":")?;
      let base = self.ty()?;
      let members = self.python_members(&name, true)?;
      module.items.push(Item {
        name,
        public,
        kind: ItemKind::PythonView(PythonView { base, members }),
        macro_calls: false,
      });
    } else {
      return Err(
        self
          .span()
          .error("`#[pyi]` requires a Python function signature, impl block or type"),
      );
    }
    Ok(())
  }

  fn python_members(&mut self, owner: &Ident, view: bool) -> Result<Vec<PythonStub>> {
    self.expect("{")?;
    if self.text() == "}" {
      let kind = if view {
        "a Python view"
      } else {
        "a `#[pyi] impl`"
      };
      return Err(
        self
          .span()
          .error(format!("{kind} needs at least one signature")),
      );
    }
    self.implementation = Some((owner.clone(), Vec::new()));
    let mut members = Vec::new();
    while !self.eat("}") {
      let member = self.python_member(owner)?;
      if view && matches!(member.target, StubTarget::Constructor(_)) {
        return Err(
          member
            .name
            .span
            .error("a Python view cannot declare a constructor")
            .help("Construct the underlying class and check it with `$ViewName`."),
        );
      }
      members.push(member);
    }
    self.implementation = None;
    Ok(members)
  }

  fn python_member(&mut self, owner: &Ident) -> Result<PythonStub> {
    let (name, target, kind) = if let Token::Str(key) = self.token() {
      let name = self.span().at(key.clone());
      self.pos += 1;
      (name, StubTarget::Key(owner.clone()), "key")
    } else if matches!(
      self.token(),
      Token::Int(_) | Token::Literal(_) | Token::FormatStart
    ) {
      return Err(self.span().error("a Python key needs a string literal"));
    } else if self
      .tokens
      .get(self.pos + 1)
      .is_some_and(|t| t.value.text() == ":")
    {
      // A Python attribute name can itself be a Goo keyword.
      let name = self.word()?;
      if name.value == "_" {
        return Err(name.span.error("a Python attribute needs a name"));
      }
      (name, StubTarget::Attribute(owner.clone()), "attribute")
    } else {
      return self.python_signature(Some(owner));
    };
    self.expect(":")?;
    let result = self.ty()?;
    if !self.eat(";") {
      return Err(self.span().error(format!(
        "a Python {kind} ends with `;` and has no initializer"
      )));
    }
    Ok(PythonStub {
      name,
      target,
      params: Vec::new(),
      result,
    })
  }

  fn python_signature(&mut self, owner: Option<&Ident>) -> Result<PythonStub> {
    let protocol = if let Some(owner) = owner
      && self.eat("#")
    {
      self.expect("[")?;
      self.expect("protocol")?;
      self.expect("(")?;
      let role = self.word()?;
      let target = match role.value.as_str() {
        "call" => StubTarget::Call(owner.clone()),
        "getitem" => StubTarget::GetItem(owner.clone()),
        "iter" => StubTarget::Iter(owner.clone()),
        _ => {
          return Err(
            role
              .span
              .error("a Python signature supports `call`, `getitem` or `iter`"),
          );
        }
      };
      self.expect(")")?;
      self.expect("]")?;
      Some(target)
    } else {
      None
    };
    self.expect("fn")?;
    let name = if owner.is_some() {
      self.word()?
    } else {
      self.path_name(PathUse::Type)?
    };
    if name.value == "_" {
      return Err(name.span.error("a Python signature needs a name"));
    }
    if self.text() == "<" {
      return Err(
        self
          .span()
          .error("Python signatures cannot declare type parameters"),
      );
    }
    self.expect("(")?;
    let constructor =
      owner.is_some() && protocol.is_none() && name.value == "new" && self.text() != "self";
    if owner.is_some() && !constructor {
      if !self.eat("self") {
        return Err(self.span().error("a Python method needs `self` first"));
      }
      if self.text() != ")" {
        self.expect(",")?;
      }
    }
    let params = self.python_parameters()?;
    let result = if self.eat("->") {
      self.ty()?
    } else {
      name.span.at(TypeKind::OmittedResult)
    };
    let target = match (owner, protocol) {
      (_, Some(target)) => target,
      (Some(owner), _) if constructor => StubTarget::Constructor(owner.clone()),
      (Some(owner), _) => StubTarget::Method(owner.clone()),
      (None, _) if self.eat("=") => {
        if name.value.contains("::") {
          return Err(
            name
              .span
              .error("a Python alias must be an unqualified name"),
          );
        }
        StubTarget::Function(Some(self.path_name(PathUse::Type)?))
      }
      (None, _) => StubTarget::Function(None),
    };
    if !self.eat(";") {
      return Err(
        self
          .span()
          .error("a Python signature ends with `;` and has no body"),
      );
    }
    Ok(PythonStub {
      name,
      target,
      params,
      result,
    })
  }

  fn python_parameters(&mut self) -> Result<Vec<StubParameter>> {
    let mut keyword_only = false;
    let mut positional_default = false;
    self.comma_list(")", |p| {
      let at = p.span();
      if p.eat("*") {
        if keyword_only {
          return Err(at.error("a Python signature allows only one `*` separator"));
        }
        if !p.eat(",") || p.text() == ")" {
          return Err(at.error("expected a keyword-only parameter after `*,`"));
        }
        keyword_only = true;
      }
      let name = p.word()?;
      if name.value == "self" {
        return Err(name.span.error("`self` belongs first in a Python method"));
      }
      if keyword_only && name.value == "_" {
        return Err(name.span.error("a keyword-only parameter needs a name"));
      }
      let ty = p.eat(":").then(|| p.ty()).transpose()?;
      let optional = p.eat("=");
      if optional && !p.eat("...") {
        return Err(p.span().error("write `= ...` to use the Python default"));
      }
      if !keyword_only {
        if positional_default && !optional {
          return Err(
            name
              .span
              .error("a required parameter cannot follow a Python default"),
          );
        }
        positional_default = optional;
      }
      Ok(StubParameter {
        name,
        ty,
        keyword_only,
        optional,
      })
    })
  }
}
