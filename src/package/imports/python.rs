//! Python imports share lexical binding with Goo imports, but never
//! inspect the build machine's Python installation.

use super::*;

impl Import {
  // When the python namespace is active, this one binding denotes a
  // Goo type. Its member paths must use ordinary associated lookup.
  pub(crate) fn python_object_type(&self) -> bool {
    self.dependency.value == "python"
      && self
        .name
        .as_ref()
        .is_some_and(|name| name.value == "PyObject")
  }
}

impl Scopes {
  pub(crate) fn python_path(&self, path: &Ident) -> bool {
    path.value.split("::").next() == Some("python")
      && self
        .files
        .get(path.span.file)
        // Standalone syntax parsing has no file or competing namespace.
        .is_none_or(|file| !self.has_namespace(file.unit, "python"))
  }

  pub(super) fn python_import(&self, import: &Import) -> Result<Target, Diagnostic> {
    let path = &import.dependency;
    if import.public {
      return Err(
        path
          .span
          .error("a Python import cannot be re-exported")
          .help("Expose a public Goo wrapper with an explicit signature."),
      );
    }
    let Some(member) = &import.name else {
      return Err(
        path
          .span
          .error("a Python import does not take `mod`")
          .help("Use `use python::math;` for a Python module."),
      );
    };
    let local = &import.local;
    if import.python_object_type() {
      return Ok(Target::Declaration(Definition {
        key: "$PyObject".into(),
        span: member.span,
        public: false,
        origin: self.files[local.span.file].unit,
        kind: DefinitionKind::Type,
      }));
    }
    if matches!(local.value.as_str(), "package" | "Self") {
      return Err(
        local
          .span
          .error(format!("reserved Python alias `{}`", local.value)),
      );
    }
    let name = match path.value.strip_prefix("python::") {
      Some(parent) => format!("{}.{}", parent.replace("::", "."), member.value),
      None => match member.value.as_str() {
        "List" | "PyList" => "builtins.list".to_owned(),
        "Dict" | "PyDict" => "builtins.dict".to_owned(),
        "Set" | "PySet" => "builtins.set".to_owned(),
        _ => member.value.clone(),
      },
    };
    Ok(Target::Python(name))
  }

  pub(super) fn python_aliases(&mut self, module: &Module) -> Result<(), Diagnostic> {
    // Resolve all sources against ordinary imports before installing
    // aliases. A signature cannot depend on another alias's position.
    let mut aliases = Vec::new();
    for stub in &module.python_stubs {
      if let crate::syntax::StubTarget::Function(Some(source)) = &stub.target {
        let path = self
          .python_member_path(&source.value, source.span)
          .ok_or_else(|| source.span.error("expected an imported Python function"))?;
        aliases.push((&stub.name, Target::Python(path)));
      }
    }
    for (name, target) in aliases {
      self.bind_import(name, target, None)?;
    }
    Ok(())
  }

  pub(crate) fn python_name<'a>(&'a self, name: &'a Ident) -> Option<(&'a str, Option<&'a str>)> {
    self.python_parts(&name.value, name.span)
  }

  // A member can be written as an imported alias or as a qualified
  // name. A top-level module alone does not name a class or function.
  pub(crate) fn python_member_path(&self, name: &str, span: Span) -> Option<String> {
    let (path, member) = self.python_parts(name, span)?;
    match member {
      Some(attr) => Some(format!("{path}.{}", attr.replace("::", "."))),
      None => path.contains('.').then(|| path.to_owned()),
    }
  }

  fn python_parts<'a>(&'a self, name: &'a str, span: Span) -> Option<(&'a str, Option<&'a str>)> {
    self.python_imports.as_ref()?;
    let file = self.files.get(span.file)?;
    let (head, member) = name
      .split_once("::")
      .map_or((name, None), |(head, member)| (head, Some(member)));
    let Target::Python(path) = &file.imported(head, span.start)?.target else {
      return None;
    };
    Some((path, member))
  }
}
