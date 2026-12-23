//! A capture is parsed only within a template. Resolve dollar names to
//! slots now so unused templates get syntax diagnostics too.

use super::*;

#[derive(Default)]
pub(super) struct Template {
  types: BTreeMap<String, (Span, usize)>,
  params: BTreeMap<String, (Span, Option<usize>)>,
  body_use: Option<Span>,
}

impl Parser<'_> {
  pub(super) fn macro_invocation(&mut self, receiver: Option<Expr>) -> Result<ExprKind> {
    self.macro_calls = true;
    self.pos += 1;
    let name = self.path_name(PathUse::Type)?;
    let types = self.type_arguments()?;
    self.expect("(")?;
    let mut call = self.macro_arguments(name, types)?;
    // Splice the syntax before expansion. The template decides whether
    // and where to evaluate the first argument, just as in a prefix call.
    if let Some(expr) = receiver {
      call.positional.insert(0, expr);
    }
    Ok(ExprKind::Macro(Box::new(call)))
  }

  pub(super) fn macro_arguments(&mut self, name: Ident, types: Vec<Type>) -> Result<MacroCall> {
    let (positional, named) = self.arguments(false)?;
    Ok(MacroCall {
      name,
      types,
      positional,
      named,
    })
  }

  pub(super) fn macro_definition(&mut self) -> Result<(Ident, ItemKind)> {
    let name = self.ident()?;
    if name.value == "_" {
      return Err(name.span.error("a macro needs a name"));
    }
    let mut template = Template::default();
    let type_params = self.angle_list(|p| {
      p.expect("$")?;
      let name = p.ident()?;
      if name.value == "_" {
        return Err(name.span.error("a macro type parameter needs a name"));
      }
      let slot = template.types.len();
      if let Some((first, _)) = template.types.insert(name.value.clone(), (name.span, slot)) {
        return Err(
          name
            .span
            .error(format!("duplicate macro parameter `${}`", name.value))
            .previous(first),
        );
      }
      Ok(name)
    })?;
    self.expect("(")?;
    let mut declaration = false;
    let mut params = vec![];
    self.comma_list(")", |p| {
      p.expect("$")?;
      let arg = p.word()?;
      if arg.value == "_" {
        return Err(arg.span.error("a macro parameter needs a name"));
      }
      if let Some(first) = template
        .params
        .get(&arg.value)
        .map(|v| v.0)
        .or_else(|| template.types.get(&arg.value).map(|v| v.0))
      {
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
        type_params,
        declaration,
        params,
        body,
      }),
    ))
  }

  pub(super) fn macro_type_capture(&mut self) -> Result<TypeKind> {
    let name = self.word()?;
    let template = self.template.as_ref().unwrap();
    let Some(&(_, slot)) = template.types.get(&name.value) else {
      return Err(
        name
          .span
          .error(format!("unknown macro type `${}`", name.value)),
      );
    };
    Ok(TypeKind::Capture(slot))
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
