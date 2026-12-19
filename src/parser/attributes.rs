use super::*;

#[derive(Default)]
pub(super) struct Attributes {
  pub(super) test: bool,
  pub(super) kernel: Option<KernelOptions>,
  pub(super) protocol: Option<Ident>,
}

impl Parser<'_> {
  pub(super) fn attributes(&mut self) -> Result<Attributes> {
    let mut attrs = Attributes::default();
    while self.eat("#") {
      self.expect("[")?;
      let name = self.ident()?;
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
        _ => {
          return Err(
            name
              .span
              .error(format!("unknown attribute `{}`", name.value)),
          );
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
