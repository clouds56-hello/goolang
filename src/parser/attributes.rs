use super::*;

#[derive(Default)]
pub(super) struct Attributes {
  pub(super) test: bool,
  pub(super) kernel: Option<KernelOptions>,
  pub(super) protocol: Option<Ident>,
  pub(super) python_defaults: Option<Span>,
  pub(super) custom: Vec<MacroCall>,
}

impl Parser<'_> {
  pub(super) fn attributes(&mut self) -> Result<Attributes> {
    let mut attrs = Attributes::default();
    while self.eat("#") {
      self.expect("[")?;
      let name = self.path_name(PathUse::Type)?;
      match name.value.as_str() {
        "test" if !attrs.test => attrs.test = true,
        "kernel" if attrs.kernel.is_none() => attrs.kernel = Some(self.kernel_options()?),
        "protocol" if attrs.protocol.is_none() => {
          self.expect("(")?;
          attrs.protocol = Some(self.ident()?);
          self.expect(")")?;
        }
        "test" | "kernel" | "protocol" => {
          return Err(
            name
              .span
              .error(format!("duplicate `#[{}]` attribute", name.value)),
          );
        }
        // Leave other uses of a declaration macro named python alone.
        "python"
          if self.tokens[self.pos..]
            .iter()
            .take(3)
            .map(|t| t.value.text())
            .eq(["(", "defaults", ")"]) =>
        {
          if let Some(first) = attrs.python_defaults {
            return Err(
              name
                .span
                .error("duplicate `#[python(defaults)]` attribute")
                .previous(first),
            );
          }
          self.pos += 3;
          attrs.python_defaults = Some(name.span);
        }
        _ => {
          let call = if self.eat("(") {
            self.macro_arguments(name.clone())?
          } else {
            MacroCall {
              name: name.clone(),
              positional: vec![],
              named: vec![],
            }
          };
          attrs.custom.push(call);
        }
      }
      if attrs.test && attrs.kernel.is_some() {
        return Err(
          name
            .span
            .error("a function cannot be both a test and a kernel"),
        );
      }
      self.expect("]")?;
    }
    Ok(attrs)
  }
}
