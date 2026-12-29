//! Parse class bodies with the ordinary Goo method grammar. Keep methods
//! out of the file's value namespace, just like members of an impl.
use super::*;

impl Parser<'_> {
  pub(super) fn starts_python_class(&self) -> bool {
    self.text() == "#"
      && self.tokens[self.pos..]
        .iter()
        .take(7)
        .map(|t| t.value.text())
        .eq(["#", "[", "python", "(", "class", ")", "]"])
  }

  pub(super) fn python_class(&mut self, module: &mut Module) -> Result<()> {
    self.pos += 7;
    let public = self.eat("pub");
    self.expect("type")?;
    let owner = self.ident()?;
    if self.text() == "<" {
      return Err(
        self
          .span()
          .error("Python classes cannot declare type parameters"),
      );
    }
    self.expect(":")?;
    let base = self.ty()?;
    if self.text() == "," {
      return Err(
        self
          .span()
          .error("a Python class supports one imported base"),
      );
    }
    self.expect("{")?;
    module.items.push(Item {
      name: owner.clone(),
      public,
      kind: ItemKind::PythonClass(base),
      macro_calls: false,
    });
    self.implementation = Some((owner.clone(), Vec::new()));
    while !self.eat("}") {
      let init = self.eat("#");
      if init {
        self.expect("[")?;
        self.expect("protocol")?;
        self.expect("(")?;
        if !self.eat("init") {
          return Err(
            self
              .span()
              .error("expected `#[protocol(init)]` on a Python initializer"),
          );
        }
        self.expect(")")?;
        self.expect("]")?;
      }
      if self.text() != "fn" {
        return Err(
          self
            .span()
            .error("expected an instance method in the Python class"),
        );
      }
      let mut item = self.item()?;
      let ItemKind::Function {
        implementation: Some(method),
        binding,
        generics,
        defaults,
        python_method,
        python_defaults,
        result,
        ..
      } = &mut item.kind
      else {
        unreachable!("parsed an instance method")
      };
      if !method.receiver || binding.is_some() || !generics.is_empty() {
        return Err(
          item
            .name
            .span
            .error("a Python method requires a non-generic body and `self` first"),
        );
      }
      if defaults
        .iter()
        .any(|d| matches!(d, ParameterDefault::Using(_)))
      {
        return Err(
          item
            .name
            .span
            .error("Python methods cannot have `using` parameters"),
        );
      }
      let member = item.name.value.rsplit("::").next().unwrap();
      if member.starts_with("__") && member.ends_with("__") {
        return Err(item.name.span.error(
          "use `#[protocol(init)]` for Python initialization and ordinary names for other methods",
        ));
      }
      if init {
        item.name.value = format!("{}::__init__", owner.value);
        if matches!(
          result.value,
          TypeKind::OmittedResult | TypeKind::ImplicitPython
        ) {
          result.value = TypeKind::Tuple(vec![]);
        }
      }
      *python_method = true;
      *python_defaults = !defaults.is_empty();
      module.items.push(item);
    }
    self.implementation = None;
    Ok(())
  }
}
