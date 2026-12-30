//! Read Python syntax without interpreting expressions or importing modules.
//! Keep declaration metadata and direct class calls on instance fields.

mod assigned;
mod constructed;
mod typed_dicts;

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
  pub generator: bool,
}

#[derive(Debug)]
pub(super) enum Member {
  Method(Vec<Function>),
  Static(Function),
  Assigned { root: String, suffix: String },
  Attribute(Box<Expr>),
  Constructed(Box<Expr>),
  Property(Box<Expr>),
  Unknown,
}

#[derive(Debug)]
pub(super) struct DictBody {
  pub root: bool,
  pub valid: bool,
}

#[derive(Debug)]
pub(super) enum ClassForm {
  Plain,
  EmptyStub,
  Metaclass(Box<Expr>),
  Custom,
}

#[derive(Debug)]
pub(super) enum Definition {
  Class {
    bases: Vec<Expr>,
    members: Members,
    instance_writes: Option<BTreeSet<String>>,
    form: ClassForm,
    dict: DictBody,
  },
  Function {
    functions: Vec<Function>,
    binds: bool,
  },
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
  shadows: assigned::Shadows,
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
  // loop. Only a resolved iterator annotation can type that result.
  let first = yields.partition_point(|at| *at < def.start());
  let generator = yields.get(first).is_some_and(|at| *at < def.end());
  if generator && (stub || def.returns.is_none())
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
    generator,
  })
}

type Members = BTreeMap<String, Member>;
type Body = std::iter::Peekable<std::vec::IntoIter<Stmt>>;

impl Module {
  fn overloaded(&self, def: &ast::StmtFunctionDef) -> bool {
    matches!(
      def.decorator_list.as_slice(),
      [expr] if matches!(self.path(expr).as_deref(), Some("typing.overload" | "typing_extensions.overload"))
    )
  }

  // Consume only adjacent declarations of this name. The implementation
  // in a .py module is the runtime dispatcher, never another alternative.
  fn overloads(
    &self,
    mut def: ast::StmtFunctionDef,
    body: &mut Body,
    yields: &[TextSize],
    stub: bool,
    members: Option<&mut Members>,
  ) -> Option<Vec<Function>> {
    let name = def.name.clone();
    let mut cases = Vec::new();
    loop {
      def.decorator_list.clear();
      cases.push(function(def, yields, true)?);
      if cases.len() > 64 {
        return None;
      }
      let Some(Stmt::FunctionDef(next)) =
        body.next_if(|stmt| matches!(stmt, Stmt::FunctionDef(f) if f.name == name))
      else {
        return (stub && cases.len() >= 2).then_some(cases);
      };
      if !self.overloaded(&next) {
        if stub || cases.len() < 2 {
          return None;
        }
        if name.as_str() == "__init__"
          && next.decorator_list.is_empty()
          && let Some(members) = members
        {
          instance_fields(members, &next);
        }
        function(next, yields, true)?;
        return Some(cases);
      }
      def = next;
    }
  }
}

fn define_member(members: &mut Members, name: String, member: Member) {
  members
    .entry(name)
    .and_modify(|v| *v = Member::Unknown)
    .or_insert(member);
}

fn receiver(args: &ast::Arguments) -> Option<&str> {
  let param = args.posonlyargs.first().or_else(|| args.args.first())?;
  Some(param.def.arg.as_str())
}

// Limit discovery to explicit, unconditional annotations on the
// constructor's receiver. A nested scope may bind that name differently.
fn instance_fields(members: &mut Members, def: &ast::StmtFunctionDef) {
  let Some(this) = receiver(&def.args) else {
    return;
  };
  for stmt in &def.body {
    if let Stmt::AnnAssign(a) = stmt
      && let Expr::Attribute(target) = a.target.as_ref()
      && matches!(target.value.as_ref(), Expr::Name(n) if n.id.as_str() == this)
    {
      define_member(
        members,
        target.attr.to_string(),
        Member::Attribute(a.annotation.clone()),
      );
    }
  }
}

// The built-in may be hidden by an ordinary class attribute or a
// module binding. An unknown decorator leaves the method dynamic.
fn static_decorator(module: &Module, members: &Members, decorator: &Expr) -> bool {
  let root = match decorator {
    Expr::Attribute(attr) => attr.value.as_ref(),
    other => other,
  };
  let Expr::Name(root) = root else { return false };
  let root = root.id.as_str();
  !members.contains_key(root)
    && module.stable_binding(root)
    && matches!(
      module.path(decorator).as_deref(),
      Some("staticmethod" | "builtins.staticmethod")
    )
}

fn method(
  module: &Module,
  members: &mut Members,
  mut def: ast::StmtFunctionDef,
  yields: &[TextSize],
  stub: bool,
) {
  let name = def.name.to_string();
  let property = match def.decorator_list.as_slice() {
    [Expr::Attribute(attr)]
      if matches!(attr.attr.as_str(), "setter" | "deleter")
        && matches!(attr.value.as_ref(), Expr::Name(n) if n.id.as_str() == name)
        && matches!(members.get(&name), Some(Member::Property(_))) =>
    {
      return;
    }
    [decorator] if static_decorator(module, members, decorator) => {
      def.decorator_list.clear();
      let member = function(def, yields, stub).map_or(Member::Unknown, Member::Static);
      define_member(members, name, member);
      return;
    }
    [decorator]
      if matches!(
        module.path(decorator).as_deref(),
        Some("property" | "builtins.property")
      ) =>
    {
      def.decorator_list.clear();
      true
    }
    _ => false,
  };
  let member = match function(def, yields, stub) {
    Some(f) if !property => Member::Method(vec![f]),
    Some(f)
      if !f.generator
        && f.args.posonlyargs.len() + f.args.args.len() == 1
        && f.args.kwonlyargs.is_empty()
        && f.args.vararg.is_none()
        && f.args.kwarg.is_none() =>
    {
      f.returns.map_or(Member::Unknown, Member::Property)
    }
    _ => Member::Unknown,
  };
  define_member(members, name, member);
}

fn class_form(def: &mut ast::StmtClassDef, stub: bool) -> ClassForm {
  if !def.keywords.is_empty() {
    if stub
      && def.keywords.len() == 1
      && let Some(kw) = def.keywords.pop()
      && kw
        .arg
        .as_ref()
        .is_some_and(|name| name.as_str() == "metaclass")
    {
      return ClassForm::Metaclass(Box::new(kw.value));
    }
    return ClassForm::Custom;
  }
  // Check the syntax before extracting members. A conditional mro
  // definition, for example, leaves the member table empty too.
  if stub
    && def.type_params.is_empty()
    && def.bases.len() == 1
    && def.body.iter().all(|stmt| match stmt {
      Stmt::Pass(_) => true,
      Stmt::Expr(e) => matches!(e.value.as_ref(), Expr::Constant(c)
        if matches!(c.value, Constant::Ellipsis)),
      _ => false,
    })
  {
    return ClassForm::EmptyStub;
  }
  ClassForm::Plain
}

fn class(
  module: &Module,
  mut def: ast::StmtClassDef,
  yields: &[TextSize],
  stub: bool,
) -> Definition {
  if !def.decorator_list.is_empty() {
    return Definition::Unknown;
  }
  let dict = module.dict_body(&mut def);
  let form = class_form(&mut def, stub && !dict.root);
  let mut members = Members::new();
  let mut inferred = Members::new();
  let single_init = def.type_params.is_empty() && constructed::single_initializer(&def.body);
  let mut instance_writes = assigned::check_scope(&def, single_init);
  let mut body = def.body.into_iter().peekable();
  while let Some(stmt) = body.next() {
    // Keep a shadow even if this declaration has no usable type.
    match stmt {
      Stmt::FunctionDef(f) if module.overloaded(&f) => {
        let name = f.name.to_string();
        let group = module.overloads(f, &mut body, yields, stub, Some(&mut members));
        define_member(
          &mut members,
          name,
          group.map_or(Member::Unknown, Member::Method),
        );
      }
      Stmt::FunctionDef(mut f) => {
        if f.name.as_str() == "__init__" && f.decorator_list.is_empty() {
          instance_fields(&mut members, &f);
          if single_init && f.type_params.is_empty() {
            let fields = constructed::infer(&mut f, &mut instance_writes);
            if !stub {
              inferred = fields;
            }
          }
        }
        method(module, &mut members, f, yields, stub);
      }
      Stmt::AsyncFunctionDef(f) => define_member(&mut members, f.name.to_string(), Member::Unknown),
      Stmt::ClassDef(c) => define_member(&mut members, c.name.to_string(), Member::Unknown),
      Stmt::Assign(a) => {
        if let [Expr::Name(name)] = a.targets.as_slice() {
          let member = assigned::read(module, &members, &a.value).unwrap_or(Member::Unknown);
          define_member(&mut members, name.id.to_string(), member);
          continue;
        }
        for target in a.targets {
          if let Expr::Name(name) = target {
            define_member(&mut members, name.id.to_string(), Member::Unknown);
          }
        }
      }
      Stmt::AnnAssign(a) => {
        if let Expr::Name(name) = *a.target {
          define_member(
            &mut members,
            name.id.to_string(),
            Member::Attribute(a.annotation),
          );
        }
      }
      _ => {}
    }
  }
  // A declaration anywhere in the class takes priority. In particular,
  // Linear.weight is annotated as Tensor but initialized with Parameter.
  for (name, member) in inferred {
    members.entry(name).or_insert(member);
  }
  Definition::Class {
    bases: def.bases,
    members,
    instance_writes,
    form,
    dict,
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
    // Overload groups have already been collected. Other repeated
    // definitions are ambiguous.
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
    use rustpython_ast::Visitor;

    let (body, yields) = parse::<ast::Suite>(text)?;
    let mut module = Self {
      name: name.to_owned(),
      source,
      ..Self::default()
    };
    let mut body = body.into_iter().peekable();
    while let Some(stmt) = body.next() {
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
          module.define(&name, class(&module, def, &yields, stub));
        }
        Stmt::FunctionDef(def) => {
          let name = def.name.to_string();
          // A stub can describe a native built-in with no descriptor
          // binding. Only a comment on the preceding line opts it in.
          let binds = !stub
            || text[..usize::from(def.start())].lines().next_back()
              == Some(crate::syntax::PYTHON_METHOD_MARKER);
          let functions = if module.overloaded(&def) {
            module.overloads(def, &mut body, &yields, stub, None)
          } else {
            function(def, &yields, stub).map(|f| vec![f])
          };
          module.define(
            &name,
            functions.map_or(Definition::Unknown, |functions| Definition::Function {
              functions,
              binds,
            }),
          );
        }
        Stmt::AsyncFunctionDef(def) => module.define(def.name.as_str(), Definition::Unknown),
        Stmt::Assign(def) => {
          if let [Expr::Name(name)] = def.targets.as_slice()
            && let Expr::Call(call) = def.value.as_ref()
            && let Some(dict) = module.functional_dict(name.id.as_str(), call)
          {
            module.define(name.id.as_str(), dict);
            continue;
          }
          for target in &def.targets {
            module.assigned(target, Some(&def.value));
          }
          module.shadows.visit_expr(*def.value);
          for target in def.targets {
            if !matches!(target, Expr::Name(_)) {
              module.shadows.visit_expr(target);
            }
          }
        }
        Stmt::AnnAssign(def) => {
          module.assigned(&def.target, def.value.as_deref());
          if let Some(value) = def.value {
            module.shadows.visit_expr(*value);
          }
        }
        other => module.shadows.visit_stmt(other),
      }
    }
    Some(module)
  }
}
