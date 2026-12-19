//! A capture is parsed only within a template. Resolve dollar names to
//! slots now so unused templates get syntax diagnostics too.

use super::*;

#[derive(Default)]
pub(super) struct Template {
  params: BTreeMap<String, (Span, Option<usize>)>,
  body_use: Option<Span>,
}

impl Parser<'_> {
  pub(super) fn macro_arguments(&mut self, name: Ident) -> Result<MacroCall> {
    let (positional, named) = self.arguments(false)?;
    Ok(MacroCall {
      name,
      positional,
      named,
    })
  }

  pub(super) fn macro_definition(&mut self) -> Result<(Ident, ItemKind)> {
    let name = self.ident()?;
    if name.value == "_" {
      return Err(name.span.error("a macro needs a name"));
    }
    self.expect("(")?;
    let mut template = Template::default();
    let mut declaration = false;
    let mut params = vec![];
    self.comma_list(")", |p| {
      p.expect("$")?;
      let arg = p.word()?;
      if arg.value == "_" {
        return Err(arg.span.error("a macro parameter needs a name"));
      }
      if let Some(&(first, _)) = template.params.get(&arg.value) {
        return Err(
          arg
            .span
            .error(format!("duplicate macro parameter `${}`", arg.value))
            .previous(first),
        );
      }
      let kind = p.eat(":").then(|| p.ident()).transpose()?;
      let slot = match kind.as_ref().map(|k| k.value.as_str()) {
        None | Some("Expr") => {
          params.push(arg.clone());
          Some(params.len() - 1)
        }
        Some("FunctionDecl") if template.params.is_empty() => {
          declaration = true;
          None
        }
        Some("FunctionDecl") => {
          return Err(
            arg
              .span
              .error("`FunctionDecl` must be the first macro parameter"),
          );
        }
        Some(other) => {
          return Err(
            kind
              .as_ref()
              .unwrap()
              .span
              .error(format!("unknown macro parameter kind `{other}`"))
              .help("Use `Expr` or a leading `FunctionDecl`."),
          );
        }
      };
      template.params.insert(arg.value, (arg.span, slot));
      Ok(())
    })?;
    self.template = Some(Box::new(template));
    let body = self.block()?;
    let template = self.template.take().unwrap();
    if declaration && template.body_use.is_none() {
      return Err(
        name
          .span
          .error("a declaration macro must include the function body")
          .help("Use the declaration parameter's `.body` once in the template."),
      );
    }
    Ok((
      name,
      ItemKind::Macro(MacroDefinition {
        declaration,
        params,
        body,
      }),
    ))
  }

  pub(super) fn macro_capture(&mut self) -> Result<ExprKind> {
    let start = self.span();
    self.expect("$")?;
    let name = self.word()?;
    let Some(template) = &self.template else {
      return Err(start.error("`$` is only valid in a macro template"));
    };
    let Some(&(_, slot)) = template.params.get(&name.value) else {
      return Err(
        name
          .span
          .error(format!("unknown macro variable `${}`", name.value)),
      );
    };
    if let Some(index) = slot {
      return Ok(ExprKind::Capture(Capture::Argument(index)));
    }
    let invalid = || {
      name.span.error(format!(
        "expected `${}.name` or `${}.body`",
        name.value, name.value
      ))
    };
    if !self.eat(".") {
      return Err(invalid());
    }
    let member = self.word()?;
    let capture = match member.value.as_str() {
      "name" => Capture::FunctionName,
      "body" => {
        let template = self.template.as_mut().unwrap();
        if let Some(first) = template.body_use.replace(member.span) {
          return Err(
            member
              .span
              .error("a declaration macro can include the function body only once")
              .previous(first),
          );
        }
        Capture::FunctionBody
      }
      _ => return Err(invalid()),
    };
    Ok(ExprKind::Capture(capture))
  }
}
