//! Infer direct calls on the right of a receiver assignment. Collect
//! potential writes across the whole initializer before trusting a name.

use super::*;
use rustpython_ast::{ExprContext, Visitor};

const MAX_DEPTH: usize = 64;

pub(super) fn single_initializer(body: &[Stmt]) -> bool {
  let binds = |expr: &Expr| matches!(expr, Expr::Name(n) if n.id.as_str() == "__init__");
  body
    .iter()
    .filter(|stmt| match stmt {
      Stmt::FunctionDef(f) => f.name.as_str() == "__init__",
      Stmt::AsyncFunctionDef(f) => f.name.as_str() == "__init__",
      Stmt::ClassDef(c) => c.name.as_str() == "__init__",
      Stmt::Assign(a) => a.targets.iter().any(binds),
      Stmt::AnnAssign(a) => binds(&a.target),
      _ => false,
    })
    .count()
    == 1
}

fn field<'a>(target: &'a Expr, this: &str) -> Option<&'a str> {
  let Expr::Attribute(attr) = target else {
    return None;
  };
  matches!(attr.value.as_ref(), Expr::Name(n) if n.id.as_str() == this)
    .then_some(attr.attr.as_str())
}

fn candidate<'a>(stmt: &'a Stmt, this: &str) -> Option<(&'a str, &'a str, &'a Expr)> {
  let Stmt::Assign(a) = stmt else { return None };
  let [target] = a.targets.as_slice() else {
    return None;
  };
  let name = field(target, this)?;
  let Expr::Call(call) = a.value.as_ref() else {
    return None;
  };
  let mut root = call.func.as_ref();
  let mut depth = MAX_DEPTH;
  while let Expr::Attribute(attr) = root {
    depth = depth.checked_sub(1)?;
    root = &attr.value;
  }
  let Expr::Name(root) = root else { return None };
  Some((name, root.id.as_str(), &call.func))
}

pub(super) fn infer(
  def: &mut ast::StmtFunctionDef,
  instance_writes: &mut Option<BTreeSet<String>>,
) -> Members {
  let Some(this) = receiver(&def.args) else {
    *instance_writes = None;
    return Members::new();
  };
  let mut calls = Vec::new();
  for stmt in &def.body {
    if let Some((name, root, expr)) = candidate(stmt, this) {
      calls.push((name.to_owned(), root.to_owned(), expr.clone()));
    }
  }
  if calls.is_empty() && instance_writes.is_none() {
    return Members::new();
  }
  let mut bindings = Bindings {
    this,
    ..Bindings::default()
  };
  // Explicit annotations have already been recorded. The signature
  // reader only needs the arguments, return type and source range.
  for stmt in std::mem::take(&mut def.body) {
    bindings.visit_stmt(stmt);
  }
  if bindings.uncertain || bindings.locals.contains(this) {
    *instance_writes = None;
    return Members::new();
  }
  if let Some(writes) = instance_writes {
    writes.extend(bindings.writes.keys().cloned());
  }
  if bindings.indirect {
    return Members::new();
  }
  let args = &def.args;
  bindings.locals.extend(
    args
      .posonlyargs
      .iter()
      .chain(&args.args)
      .chain(&args.kwonlyargs)
      .map(|a| &a.def)
      .chain(args.vararg.as_deref())
      .chain(args.kwarg.as_deref())
      .map(|arg| arg.arg.to_string()),
  );
  calls
    .into_iter()
    .filter(|(name, root, _)| {
      bindings.writes.get(name) == Some(&1) && !bindings.locals.contains(root)
    })
    .map(|(name, _, expr)| (name, Member::Constructed(Box::new(expr))))
    .collect()
}

#[derive(Default)]
struct Bindings<'a> {
  this: &'a str,
  locals: BTreeSet<String>,
  writes: BTreeMap<String, usize>,
  depth: usize,
  indirect: bool,
  uncertain: bool,
}

impl Visitor for Bindings<'_> {
  fn visit_stmt(&mut self, node: Stmt) {
    if self.uncertain || self.depth >= MAX_DEPTH {
      self.uncertain = true;
      return;
    }
    self.depth += 1;
    match node {
      // The targets of these statements are ordinary expression nodes.
      // Descend into branches to find writes, never to infer new fields.
      Stmt::Assign(_)
      | Stmt::AnnAssign(_)
      | Stmt::AugAssign(_)
      | Stmt::Delete(_)
      | Stmt::Expr(_)
      | Stmt::If(_)
      | Stmt::For(_)
      | Stmt::While(_)
      | Stmt::Assert(_)
      | Stmt::Raise(_)
      | Stmt::Pass(_)
      | Stmt::Break(_)
      | Stmt::Continue(_) => self.generic_visit_stmt(node),
      // Local imports, nested scopes, pattern bindings, early returns
      // and other control flow need more than a simple write count.
      _ => self.uncertain = true,
    }
    self.depth -= 1;
  }

  fn visit_keyword(&mut self, node: ast::Keyword) {
    self.visit_expr(node.value);
  }

  fn visit_expr(&mut self, node: Expr) {
    if self.uncertain || self.depth >= MAX_DEPTH {
      self.uncertain = true;
      return;
    }
    match &node {
      Expr::Name(n) if n.ctx != ExprContext::Load => {
        self.locals.insert(n.id.to_string());
      }
      Expr::Attribute(attr) if attr.ctx != ExprContext::Load => {
        if let Some(name) = field(&node, self.this) {
          *self.writes.entry(name.to_owned()).or_default() += 1;
        }
      }
      Expr::Call(call) if mutates_attributes(&call.func) => {
        // A literal name is enough to exclude shadowed methods. Keep
        // inference of constructed fields limited to direct writes.
        self.indirect = true;
        if let Some(name) = written_attribute(call, self.this) {
          *self.writes.entry(name.to_owned()).or_default() += 1;
        } else {
          self.uncertain = true;
        }
      }
      Expr::Lambda(_)
      | Expr::ListComp(_)
      | Expr::SetComp(_)
      | Expr::DictComp(_)
      | Expr::GeneratorExp(_)
      | Expr::Yield(_)
      | Expr::YieldFrom(_) => self.uncertain = true,
      _ => {}
    }
    self.depth += 1;
    self.generic_visit_expr(node);
    self.depth -= 1;
  }
}

fn mutates_attributes(callee: &Expr) -> bool {
  let name = match callee {
    Expr::Name(name) => name.id.as_str(),
    Expr::Attribute(attr) => attr.attr.as_str(),
    _ => return false,
  };
  matches!(name, "setattr" | "delattr" | "__setattr__" | "__delattr__")
}

fn written_attribute<'a>(call: &'a ast::ExprCall, this: &str) -> Option<&'a str> {
  let receiver = |expr: &Expr| matches!(expr, Expr::Name(n) if n.id.as_str() == this);
  let key = match call.func.as_ref() {
    Expr::Name(n)
      if matches!(n.id.as_str(), "setattr" | "delattr") && receiver(call.args.first()?) =>
    {
      call.args.get(1)?
    }
    Expr::Attribute(a) if matches!(a.attr.as_str(), "__setattr__" | "__delattr__") => {
      let parent = matches!(a.value.as_ref(), Expr::Call(c)
        if c.args.is_empty() && c.keywords.is_empty()
          && matches!(c.func.as_ref(), Expr::Name(n) if n.id.as_str() == "super"));
      if !receiver(&a.value) && !parent {
        return None;
      }
      call.args.first()?
    }
    _ => return None,
  };
  match key {
    Expr::Constant(c) if let Constant::Str(name) = &c.value => Some(name),
    _ => None,
  }
}
