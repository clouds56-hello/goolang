use super::*;

#[derive(Default)]
pub(super) struct Attributes {
  pub(super) test: bool,
  pub(super) kernel: Option<KernelOptions>,
  pub(super) tile: Option<Box<crate::tilelang::Declaration>>,
  pub(super) target: Option<FunctionTarget>,
  pub(super) protocol: Option<Ident>,
  pub(super) native_status: Option<Span>,
  pub(super) transparent: Option<Span>,
  pub(super) python_defaults: Option<Span>,
  pub(super) python_method: Option<Span>,
  pub(super) custom: Vec<MacroCall>,
}

impl Parser<'_> {
  pub(super) fn tile_size(&mut self) -> Result<u32> {
    if let Token::Int(n @ 1..=2147483647) = self.token() {
      let n = *n as u32;
      self.pos += 1;
      return Ok(n);
    }
    Err(
      self
        .span()
        .error("expected a positive `i32` tile size literal"),
    )
  }

  pub(super) fn tile_parameter(&mut self) -> Result<(Ident, u32)> {
    self.expect("const")?;
    let name = self.ident()?;
    self.expect(":")?;
    self.expect("i32")?;
    if !self.eat("=") {
      return Err(self.span().error("a tile constant needs a default size"));
    }
    Ok((name, self.tile_size()?))
  }

  pub(super) fn tile_options(&mut self) -> Result<crate::tilelang::Declaration> {
    use crate::tilelang::{Declaration, Device, Framework};
    let span = self.span();
    let mut tile = Declaration::default();
    let options = &mut tile.options;
    while self.eat(",") && self.text() != ")" {
      let key = self.ident()?;
      self.expect(":")?;
      let at = self.span();
      let string = || match self.token() {
        Token::Str(s) => Ok(s.as_str()),
        _ => Err(at.error(format!("expected a string for `{}`", key.value))),
      };
      match key.value.as_str() {
        "framework" if options.framework.is_none() => {
          options.framework = Some(Framework::parse(string()?).map_err(|e| at.error(e))?);
        }
        "device" if options.device.is_none() => {
          options.device = Some(Device::parse(string()?).map_err(|e| at.error(e))?);
        }
        "tune" if tile.candidates.is_empty() => {
          self.expect("[")?;
          tile.candidates = self.comma_list("]", |p| {
            let start = p.span();
            p.expect("(")?;
            let values = p.comma_list(")", Self::tile_size)?;
            Ok(p.since(start).at(values))
          })?;
          if tile.candidates.is_empty() {
            return Err(at.error("`tune` needs at least one additional schedule"));
          }
          continue;
        }
        "threads" => {
          return Err(
            key
              .span
              .error("set `threads` on `tile::kernel(...)` inside the kernel body"),
          );
        }
        "framework" | "device" | "tune" => {
          return Err(
            key
              .span
              .error(format!("duplicate tile option `{}`", key.value)),
          );
        }
        _ => {
          return Err(
            key
              .span
              .error(format!("unknown tile option `{}`", key.value)),
          );
        }
      }
      self.pos += 1;
    }
    self.expect(")")?;
    options.validate().map_err(|e| span.error(e))?;
    Ok(tile)
  }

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
        "kernel" if attrs.kernel.is_none() => {
          attrs.kernel = Some(self.kernel_options(&mut attrs.tile)?);
        }
        "target" if attrs.target.is_none() => {
          self.expect("(")?;
          attrs.target = Some(match self.text() {
            "native" => FunctionTarget::Native,
            "wasm" => FunctionTarget::Wasm,
            _ => {
              return Err(
                self
                  .span()
                  .error("expected `native` or `wasm` in `#[target(...)]`")
                  .help("Ordinary functions use the host. Use `#[kernel(tile)]` for TileLang."),
              );
            }
          });
          self.pos += 1;
          self.expect(")")?;
        }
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
        "test" | "kernel" | "protocol" | "transparent" | "target" => {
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
