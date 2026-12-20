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

  pub(super) fn pyi(&mut self, stubs: &mut Vec<PythonStub>) -> Result<()> {
    self.pos += 4;
    if self.eat("impl") {
      let owner = self.path_name(PathUse::Type)?;
      self.expect("{")?;
      if self.text() == "}" {
        return Err(
          self
            .span()
            .error("a `#[pyi] impl` needs at least one signature"),
        );
      }
      self.implementation = Some((owner.clone(), Vec::new()));
      while !self.eat("}") {
        stubs.push(self.python_member(&owner)?);
      }
      self.implementation = None;
    } else if self.text() == "fn" {
      stubs.push(self.python_signature(None)?);
    } else {
      return Err(
        self
          .span()
          .error("`#[pyi]` requires a Python function signature or impl block"),
      );
    }
    Ok(())
  }

  fn python_member(&mut self, owner: &Ident) -> Result<PythonStub> {
    // A Python attribute name can itself be a Goo keyword.
    if self
      .tokens
      .get(self.pos + 1)
      .is_none_or(|t| t.value.text() != ":")
    {
      return self.python_signature(Some(owner));
    }
    let name = self.word()?;
    if name.value == "_" {
      return Err(name.span.error("a Python attribute needs a name"));
    }
    self.expect(":")?;
    let result = self.ty()?;
    if !self.eat(";") {
      return Err(
        self
          .span()
          .error("a Python attribute ends with `;` and has no initializer"),
      );
    }
    Ok(PythonStub {
      name,
      target: StubTarget::Attribute(owner.clone()),
      params: Vec::new(),
      result,
    })
  }

  fn python_signature(&mut self, owner: Option<&Ident>) -> Result<PythonStub> {
    let call = owner.is_some() && self.eat("#");
    if call {
      self.expect("[")?;
      self.expect("protocol")?;
      self.expect("(")?;
      self.expect("call")?;
      self.expect(")")?;
      self.expect("]")?;
    }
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
    let constructor = owner.is_some() && !call && name.value == "new" && self.text() != "self";
    if owner.is_some() && !constructor {
      if !self.eat("self") {
        return Err(self.span().error("a Python method needs `self` first"));
      }
      if self.text() != ")" {
        self.expect(",")?;
      }
    }
    let mut optional = false;
    let params = self.comma_list(")", |p| {
      let name = p.word()?;
      if name.value == "self" {
        return Err(name.span.error("`self` belongs first in a Python method"));
      }
      p.expect(":")?;
      let ty = p.ty()?;
      if p.eat("=") {
        if !p.eat("...") {
          return Err(p.span().error("write `= ...` to use the Python default"));
        }
        optional = true;
      } else if optional {
        return Err(
          name
            .span
            .error("a required parameter cannot follow a Python default"),
        );
      }
      Ok(StubParameter { name, ty, optional })
    })?;
    let result = if self.eat("->") {
      self.ty()?
    } else {
      name.span.at(TypeKind::Tuple(Vec::new()))
    };
    let target = match owner {
      Some(owner) if constructor => StubTarget::Constructor(owner.clone()),
      Some(owner) if call => StubTarget::Call(owner.clone()),
      Some(owner) => StubTarget::Method(owner.clone()),
      None if self.eat("=") => {
        if name.value.contains("::") {
          return Err(
            name
              .span
              .error("a Python alias must be an unqualified name"),
          );
        }
        StubTarget::Function(Some(self.path_name(PathUse::Type)?))
      }
      None => StubTarget::Function(None),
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
}
