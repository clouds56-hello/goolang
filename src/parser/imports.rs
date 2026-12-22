//! Import declarations are scoped to a file or an entire statement block.
//! A type imported after a member path may still determine how to parse it.

use super::*;

impl Parser<'_> {
  pub(super) fn starts_reexport(&self) -> bool {
    self.text() == "pub" && self.tokens[self.pos + 1].value.text() == "use"
  }

  // Leave calls, paths and variable references named `use` alone.
  pub(super) fn starts_import(&self) -> bool {
    self.text() == "use" && valid_identifier(self.tokens[self.pos + 1].value.text())
  }

  // Record path heads before parsing uses above imports. The lexer keeps
  // braces in comments and literal text out of this token stream. A group
  // import consumes both of its braces in one step.
  pub(super) fn collect_imports(&mut self) {
    let mut braces = Vec::new();
    while !self.eof() {
      if self.starts_import() {
        self.pos += 1;
        let saved = self.pos;
        let mut imports = Vec::new();
        if self.imports(&mut imports, false).is_ok() {
          for import in imports {
            let head = if import.name.is_none() {
              PathHead::Module
            } else if self.scopes.python_path(&import.dependency) && !import.python_object_type() {
              PathHead::Python
            } else {
              PathHead::Item
            };
            let names = match braces.last() {
              Some(&open) => self.block_heads.entry(open).or_default(),
              None => &mut self.path_heads,
            };
            names.insert(import.local.value, head);
          }
        } else {
          // The ordinary parse will issue a diagnostic at this declaration.
          self.pos = saved;
        }
        continue;
      }
      match self.text() {
        "{" => braces.push(self.span().start),
        "}" => {
          braces.pop();
        }
        _ => (),
      }
      self.pos += 1;
    }
    self.pos = 0;
  }

  pub(super) fn braced(&mut self, allow_collection: bool) -> Result<ExprKind> {
    let Some(names) = self.block_heads.remove(&self.span().start) else {
      return self.braced_body(allow_collection);
    };
    let mut saved = Vec::with_capacity(names.len());
    for (name, head) in names {
      let previous = self.path_heads.insert(name.clone(), head);
      saved.push((name, previous));
    }
    let result = self.braced_body(allow_collection);
    for (name, previous) in saved {
      match previous {
        Some(head) => {
          self.path_heads.insert(name, head);
        }
        None => {
          self.path_heads.remove(&name);
        }
      }
    }
    result
  }

  pub(super) fn check_block_names(&self, start: usize, generics: &[Ident]) -> Result<()> {
    let blocks = &self.block_imports[start..];
    if blocks.is_empty() {
      return Ok(());
    }
    let params: BTreeSet<_> = generics.iter().map(|n| n.value.as_str()).collect();
    for import in blocks.iter().flat_map(|block| &block.imports) {
      let local = &import.local;
      let name = local.value.as_str();
      let reason = if params.contains(name) {
        "a type parameter"
      } else if self.implementation.as_ref().is_some_and(|(owner, _)| {
        name == "Self"
          || name == owner.value
          || owner.value.split_once("::").is_some_and(|(head, _)| {
            head == name
              && (import.name.is_none()
                || self.path_heads.get(head).is_some_and(PathHead::is_module))
          })
      }) {
        "the implementation type"
      } else {
        continue;
      };
      return Err(
        local
          .span
          .error(format!("import `{name}` shadows {reason}"))
          .help("Choose a different local name with `as`."),
      );
    }
    Ok(())
  }

  pub(super) fn imports(&mut self, imports: &mut Vec<Import>, public: bool) -> Result<()> {
    // A file called mod still permits an ordinary use mod::value.
    if self.text() == "mod" && valid_identifier(self.tokens[self.pos + 1].value.text()) {
      if public {
        return Err(
          self
            .span()
            .error("a public re-export must name a declaration")
            .help("Use `pub use path::{name, other};` to expose selected names."),
        );
      }
      self.pos += 1;
      let mut last = self.ident()?;
      let mut path = last.clone();
      while self.eat("::") {
        if self.text() == "{" {
          return Err(
            self
              .span()
              .error("a module import names one file")
              .help("Use a separate declaration import for each group of names."),
          );
        }
        last = self.ident()?;
        path.value.push_str("::");
        path.value.push_str(&last.value);
        path.span = path.span.through(last.span);
      }
      let local = if self.eat("as") { self.ident()? } else { last };
      self.expect(";")?;
      imports.push(Import {
        public,
        dependency: path,
        name: None,
        local,
      });
      return Ok(());
    }
    let mut dependency = self.ident()?;
    let python = self.scopes.python_path(&dependency);
    self.expect("::")?;
    while !self.eof() && self.tokens[self.pos + 1].value.text() == "::" {
      let segment = if python { self.word()? } else { self.ident()? };
      dependency.value.push_str("::");
      dependency.value.push_str(&segment.value);
      dependency.span = dependency.span.through(segment.span);
      self.expect("::")?;
    }
    let one = |p: &mut Self| -> Result<Import> {
      let name = if python {
        p.word()?
      } else {
        p.type_or_variant()?
      };
      let local = if p.eat("as") {
        p.ident()?
      } else if KEYWORDS.contains(&name.value.as_str()) {
        let kind = if python { "Python name" } else { "keyword" };
        return Err(
          name
            .span
            .error(format!("{kind} `{}` needs a local alias", name.value))
            .help("Use `as` to give the import a local name that is not a Goo keyword."),
        );
      } else {
        name.clone()
      };
      Ok(Import {
        public,
        dependency: dependency.clone(),
        name: Some(name),
        local,
      })
    };
    if self.eat("{") {
      if self.text() == "}" {
        return Err(self.span().error("an import group needs at least one name"));
      }
      imports.extend(self.comma_list("}", one)?);
    } else {
      imports.push(one(self)?);
    }
    self.expect(";")
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn public_imports_keep_individual_names_and_allow_a_file_called_mod() {
    let source = r#"
      pub use mod::{A as First, B,};
      use data::C;
      pub use data::use as value;
      fn use() { use other::D; }
    "#;
    let parsed = parse(source).unwrap();
    let [a, b, c, value] = parsed.imports.as_slice() else {
      panic!("expected four imports");
    };
    let slice = |s: Span| &source[s.start..s.end];
    assert!(a.public && b.public && value.public);
    assert!(!c.public && !parsed.block_imports[0].imports[0].public);
    assert_eq!(slice(a.dependency.span), "mod");
    assert_eq!(slice(a.name.as_ref().unwrap().span), "A");
    assert_eq!(slice(a.local.span), "First");
    assert_eq!(slice(b.local.span), "B");
    assert_eq!(slice(value.name.as_ref().unwrap().span), "use");
    assert_eq!(slice(value.local.span), "value");
  }

  #[test]
  fn module_aliases_keep_the_file_and_local_spans_separate() {
    let source = r#"
      use mod::rate as price;
      fn run() {
        rates::charge(price(1));
        use mod store::rates;
      }
      use mod tools::当日 as today;
    "#;
    let syntax = parse(source).unwrap();
    let slice = |span: Span| &source[span.start..span.end];
    let [value, file] = syntax.imports.as_slice() else {
      panic!("expected two imports");
    };
    assert_eq!(slice(value.dependency.span), "mod");
    assert_eq!(slice(value.name.as_ref().unwrap().span), "rate");
    assert_eq!(slice(value.local.span), "price");
    assert!(file.name.is_none());
    assert_eq!(slice(file.dependency.span), "tools::当日");
    assert_eq!(slice(file.local.span), "today");
    let local = &syntax.block_imports[0].imports[0];
    assert!(local.name.is_none());
    assert_eq!(slice(local.dependency.span), "store::rates");
    assert_eq!(slice(local.local.span), "rates");
  }

  #[test]
  fn block_imports_keep_source_boundaries_and_do_not_become_statements() {
    let source = r#"
      use root::outer;
      fn run() {
        let s = "one}";
        let x = { use lookup::{key, name as label}; key(label) };
        use lookup::key as pair;
        pair(x)
      }
      fn after() { use root::test; }
    "#;
    let module = parse(source).unwrap();
    let [first, nested, next] = module.block_imports.as_slice() else {
      panic!("expected exactly three local import scopes");
    };
    let slice = |span: Span| &source[span.start..span.end];
    let ItemKind::Function { body, .. } = &module.items[0].kind else {
      panic!("expected run");
    };
    assert_eq!(module.imports.len(), 1);
    assert_eq!(first.span, body.span);
    assert_eq!(body.stmts.len(), 2);
    assert_eq!(slice(body.tail.as_ref().unwrap().span), "pair(x)");
    assert_eq!(first.imports[0].local.value, "pair");
    assert_eq!(
      slice(nested.span),
      "{ use lookup::{key, name as label}; key(label) }"
    );
    assert_eq!(nested.imports.len(), 2);
    assert_eq!(slice(nested.imports[1].local.span), "label");
    assert_eq!(slice(next.span), "{ use root::test; }");

    let standalone = parse("fn f() { use other::x; }").unwrap();
    let err = crate::check(&standalone).unwrap_err();
    assert!(
      err.message.contains("unknown dependency `other`"),
      "{err:?}"
    );
  }
}
