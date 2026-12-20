//! Read Python syntax without interpreting expressions or importing modules.
//! Keep only module bindings and the argument and return annotations.

use super::*;
use rustpython_parser::{
  Parse, Tok,
  ast::{self, Constant, Expr, Ranged, Stmt},
  text_size::TextSize,
};
use std::{fs, path::PathBuf};

#[derive(Debug)]
pub(super) struct Function {
  pub args: Box<ast::Arguments>,
  pub returns: Option<Box<Expr>>,
}

#[derive(Debug)]
pub(super) enum Member {
  Method(Function),
  Unknown,
}

#[derive(Debug)]
pub(super) enum Definition {
  Class {
    bases: Vec<Expr>,
    members: BTreeMap<String, Member>,
    custom: bool,
  },
  Function(Function),
  Import(String),
  Unknown,
}

#[derive(Debug, Default)]
pub(super) struct Module {
  pub name: String,
  pub source: PathBuf,
  pub definitions: BTreeMap<String, Definition>,
  pub stars: Vec<String>,
  exports: Option<BTreeSet<String>>,
}

// Bound both the input and the depth of structures produced by the
// parser. A comprehension or annotation can span several physical lines.
fn parse<T: Parse>(source: &str) -> Option<(T, Vec<TextSize>)> {
  let mut tokens = Vec::new();
  let mut yields = Vec::new();
  let mut depth = 0usize;
  let mut line = 0;
  for token in T::lex_starts_at(source, 0.into()) {
    let (kind, range) = token.ok()?;
    match kind {
      Tok::Indent | Tok::Lpar | Tok::Lsqb | Tok::Lbrace => depth += 1,
      Tok::Dedent | Tok::Rpar | Tok::Rsqb | Tok::Rbrace => depth = depth.checked_sub(1)?,
      Tok::Newline => line = 0,
      Tok::Yield => yields.push(range.start()),
      _ => {}
    }
    line += 1;
    if depth > 64 || line > 2048 || tokens.len() >= 262_144 {
      return None;
    }
    tokens.push(Ok((kind, range)));
  }
  Some((T::parse_tokens(tokens, "<Python type input>").ok()?, yields))
}

pub(super) fn quoted(source: &str) -> Option<Expr> {
  let (expr, _) = parse(source.trim())?;
  Some(expr)
}

fn function(def: ast::StmtFunctionDef, yields: &[TextSize], stub: bool) -> Option<Function> {
  // A generator returns an iterator even when a yield is nested in a
  // loop. Conservatively skip a nested generator in a local function too.
  let first = yields.partition_point(|at| *at < def.start());
  if yields.get(first).is_some_and(|at| *at < def.end())
    || !def.decorator_list.is_empty()
    || !def.type_params.is_empty()
  {
    return None;
  }
  let args = def.args;
  if !stub
    && def.returns.is_none()
    && args
      .posonlyargs
      .iter()
      .chain(&args.args)
      .chain(&args.kwonlyargs)
      .all(|p| p.def.annotation.is_none())
  {
    return None;
  }
  Some(Function {
    args,
    returns: def.returns,
  })
}

fn class(def: ast::StmtClassDef, yields: &[TextSize], stub: bool) -> Definition {
  if !def.decorator_list.is_empty() {
    return Definition::Unknown;
  }
  let mut members = BTreeMap::new();
  let mut define = |name: String, member| {
    members
      .entry(name)
      .and_modify(|v| *v = Member::Unknown)
      .or_insert(member);
  };
  for stmt in def.body {
    // Keep a shadow even if this declaration has no usable type.
    match stmt {
      Stmt::FunctionDef(f) => {
        let name = f.name.to_string();
        define(
          name,
          function(f, yields, stub).map_or(Member::Unknown, Member::Method),
        );
      }
      Stmt::AsyncFunctionDef(f) => define(f.name.to_string(), Member::Unknown),
      Stmt::ClassDef(c) => define(c.name.to_string(), Member::Unknown),
      Stmt::Assign(a) => {
        for target in a.targets {
          if let Expr::Name(name) = target {
            define(name.id.to_string(), Member::Unknown);
          }
        }
      }
      Stmt::AnnAssign(ref a) if let Expr::Name(name) = a.target.as_ref() => {
        define(name.id.to_string(), Member::Unknown);
      }
      _ => {}
    }
  }
  Definition::Class {
    bases: def.bases,
    members,
    custom: !def.keywords.is_empty(),
  }
}

fn import_from(name: &str, package: bool, import: &ast::StmtImportFrom) -> Option<String> {
  let level = import.level.as_ref().map_or(0, |n| n.to_usize());
  let module = import.module.as_ref().map(|name| name.as_str());
  if level == 0 {
    return module.map(str::to_owned);
  }
  let mut base = name;
  for _ in 0..(level - usize::from(package)) {
    base = base.rsplit_once('.')?.0;
  }
  Some(match module {
    None => base.to_owned(),
    Some(module) => format!("{base}.{module}"),
  })
}

fn exports(value: &Expr) -> Option<BTreeSet<String>> {
  let elements = match value {
    Expr::List(list) => &list.elts,
    Expr::Tuple(tuple) => &tuple.elts,
    _ => return None,
  };
  elements
    .iter()
    .map(|e| match e {
      Expr::Constant(c) if let Constant::Str(s) = &c.value => Some(s.clone()),
      _ => None,
    })
    .collect()
}

impl Module {
  pub fn load(roots: &[PathBuf], name: &str) -> Option<Self> {
    let relative = name.split('.').collect::<PathBuf>();
    let mut parts = name.split('.');
    let mut stubs = PathBuf::from(format!("{}-stubs", parts.next()?));
    stubs.extend(parts);
    for root in roots {
      for (path, extension) in [(&relative, "pyi"), (&stubs, "pyi"), (&relative, "py")] {
        let module = root.join(path);
        for package in [true, false] {
          let base = if package {
            module.join("__init__")
          } else {
            module.clone()
          };
          let file = base.with_extension(extension);
          let Ok(info) = file.metadata() else { continue };
          if !info.is_file() || info.len() > 2 * 1024 * 1024 {
            return None;
          }
          let text = fs::read_to_string(&file).ok()?;
          return Self::read(name, package, extension == "pyi", file, &text);
        }
      }
    }
    None
  }

  fn define(&mut self, name: &str, value: Definition) {
    // Two definitions can be overloads or a rebinding. Neither gives
    // one statically reliable signature.
    self
      .definitions
      .entry(name.to_owned())
      .and_modify(|def| *def = Definition::Unknown)
      .or_insert(value);
  }

  pub fn exports(&self, name: &str) -> bool {
    self
      .exports
      .as_ref()
      .map_or_else(|| !name.starts_with('_'), |names| names.contains(name))
  }

  fn assigned(&mut self, target: &Expr, value: Option<&Expr>) {
    if let Expr::Name(n) = target {
      if n.id.as_str() == "__all__" {
        self.exports = value.and_then(exports);
      }
      self.define(n.id.as_str(), Definition::Unknown);
    }
  }

  fn read(name: &str, package: bool, stub: bool, source: PathBuf, text: &str) -> Option<Self> {
    let (body, yields) = parse::<ast::Suite>(text)?;
    let mut module = Self {
      name: name.to_owned(),
      source,
      ..Self::default()
    };
    for stmt in body {
      match stmt {
        Stmt::Import(import) => {
          for alias in import.names {
            let (local, path) = match &alias.asname {
              Some(local) => (local.as_str(), alias.name.as_str()),
              None => {
                let first = alias.name.split('.').next()?;
                (first, first)
              }
            };
            module.define(local, Definition::Import(path.to_owned()));
          }
        }
        Stmt::ImportFrom(import) => {
          let Some(base) = import_from(name, package, &import) else {
            continue;
          };
          for alias in import.names {
            if alias.name.as_str() == "*" {
              module.stars.push(base.clone());
              continue;
            }
            let local = alias.asname.as_ref().unwrap_or(&alias.name);
            module.define(
              local.as_str(),
              Definition::Import(format!("{base}.{}", alias.name)),
            );
          }
        }
        Stmt::ClassDef(def) => {
          let name = def.name.to_string();
          module.define(&name, class(def, &yields, stub));
        }
        Stmt::FunctionDef(def) => {
          let name = def.name.to_string();
          let value =
            function(def, &yields, stub).map_or(Definition::Unknown, Definition::Function);
          module.define(&name, value);
        }
        Stmt::AsyncFunctionDef(def) => module.define(def.name.as_str(), Definition::Unknown),
        Stmt::Assign(def) => {
          for target in &def.targets {
            module.assigned(target, Some(&def.value));
          }
        }
        Stmt::AnnAssign(def) => module.assigned(&def.target, def.value.as_deref()),
        _ => {}
      }
    }
    Some(module)
  }
}
