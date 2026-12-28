use super::*;

#[derive(Default)]
pub(super) struct Attributes {
  pub(super) test: bool,
  pub(super) kernel: Option<KernelOptions>,
  pub(super) protocol: Option<Ident>,
  pub(super) native_status: Option<Span>,
  pub(super) transparent: Option<Span>,
  pub(super) python_defaults: Option<Span>,
  pub(super) python_method: Option<Span>,
  pub(super) custom: Vec<MacroCall>,
}

impl Parser<'_> {
  // Reserve just the exact unqualified forms. Other uses of a macro
  // named python still follow the normal macro argument grammar.
  fn python_attribute(&self) -> Option<&str> {
    let [open, option, close] = self.tokens.get(self.pos..)?.get(..3)? else {
      return None;
    };
    match (open.value.text(), option.value.text(), close.value.text()) {
      ("(", name @ ("defaults" | "method" | "raises"), ")") => Some(name),
      _ => None,
    }
  }

  pub(super) fn attributes(&mut self) -> Result<Attributes> {
    let mut attrs = Attributes::default();
    while self.eat("#") {
      if !self.eat("[") {
        return Err(
          self
            .span()
            .error("expected `[` after `#` on a declaration")
            .help("Write `#[name]` above a function. Use `#name(...)` inside an expression."),
        );
      }
      let name = self.path_name(PathUse::Type)?;
      match name.value.as_str() {
        "test" if !attrs.test => attrs.test = true,
        "transparent" if attrs.transparent.is_none() => attrs.transparent = Some(name.span),
        "kernel" if attrs.kernel.is_none() => attrs.kernel = Some(self.kernel_options()?),
        "native"
          if self
            .tokens
            .get(self.pos..self.pos + 3)
            .is_some_and(|tokens| {
              tokens
                .iter()
                .map(|t| t.value.text())
                .eq(["(", "status", ")"])
            }) =>
        {
          if let Some(first) = attrs.native_status.replace(name.span) {
            return Err(
              name
                .span
                .error("duplicate `#[native(status)]` attribute")
                .previous(first),
            );
          }
          self.pos += 3;
        }
        "property" if attrs.protocol.is_none() && self.text() == "]" => {
          attrs.protocol = Some(name.clone());
        }
        "protocol" if attrs.protocol.is_none() => {
          self.expect("(")?;
          attrs.protocol = Some(self.ident()?);
          self.expect(")")?;
        }
        "test" | "kernel" | "protocol" | "transparent" => {
          return Err(
            name
              .span
              .error(format!("duplicate `#[{}]` attribute", name.value)),
          );
        }
        "python" if let Some(option) = self.python_attribute() => {
          let attribute = match option {
            "defaults" => &mut attrs.python_defaults,
            "method" => &mut attrs.python_method,
            _ => {
              return Err(
                name
                  .span
                  .error("Python now raises returned Result errors automatically")
                  .help("Remove this attribute. Keep the Result return type."),
              );
            }
          };
          if let Some(first) = attribute.replace(name.span) {
            return Err(
              name
                .span
                .error(format!("duplicate `#[python({option})]` attribute"))
                .previous(first),
            );
          }
          self.pos += 3;
        }
        _ => {
          let types = self.type_arguments()?;
          let call = if self.eat("(") {
            self.macro_arguments(name.clone(), types)?
          } else {
            MacroCall {
              name: name.clone(),
              types,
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
