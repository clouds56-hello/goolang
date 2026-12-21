//! Direct references in a class body can bind an ordinary function
//! to an instance. Do not evaluate expressions or call descriptors.

use super::*;
use rustpython_ast::{ExprContext, Visitor};

const MAX_DEPTH: usize = 64;

/// A direct reference must survive module control flow. Collect
/// possible replacements without adding speculative declarations to
/// the ordinary function and class tables.
#[derive(Debug, Default)]
pub(super) struct Shadows {
  names: BTreeSet<String>,
  unknown: bool,
  depth: usize,
}

impl Module {
  pub(in crate::resolve::pyi) fn stable_binding(&self, name: &str) -> bool {
    self.stars.is_empty() && !self.shadows.unknown && !self.shadows.names.contains(name)
  }
}

impl Visitor for Shadows {
  fn visit_stmt(&mut self, stmt: Stmt) {
    if self.unknown || self.depth >= MAX_DEPTH {
      self.unknown = true;
      return;
    }
    let name = match stmt {
      Stmt::FunctionDef(f) => f.name,
      Stmt::AsyncFunctionDef(f) => f.name,
      Stmt::ClassDef(c) => c.name,
      Stmt::Match(_) | Stmt::With(_) | Stmt::AsyncWith(_) => {
        self.unknown = true;
        return;
      }
      other => {
        self.depth += 1;
        self.generic_visit_stmt(other);
        self.depth -= 1;
        return;
      }
    };
    self.names.insert(name.to_string());
  }

  fn visit_alias(&mut self, alias: ast::Alias) {
    let name = alias.asname.unwrap_or(alias.name);
    if name.as_str() == "*" {
      self.unknown = true;
    } else if let Some(root) = name.split('.').next() {
      self.names.insert(root.to_owned());
    }
  }

  fn visit_excepthandler_except_handler(&mut self, handler: ast::ExceptHandlerExceptHandler) {
    if let Some(name) = &handler.name {
      self.names.insert(name.to_string());
    }
    self.generic_visit_excepthandler_except_handler(handler);
  }

  fn visit_keyword(&mut self, node: ast::Keyword) {
    self.visit_expr(node.value);
  }

  fn visit_expr(&mut self, expr: Expr) {
    if self.unknown || self.depth >= MAX_DEPTH {
      self.unknown = true;
      return;
    }
    if let Expr::Name(n) = &expr
      && n.ctx != ExprContext::Load
    {
      self.names.insert(n.id.to_string());
    }
    self.depth += 1;
    self.generic_visit_expr(expr);
    self.depth -= 1;
  }
}

// An unknown class binding or initializer could replace a method
// inherited from another file. Preserve the ordinary lookup of fields
// and declared methods even if this extra inference is unavailable.
pub(super) fn check_scope(def: &ast::StmtClassDef, single_init: bool) -> Option<BTreeSet<String>> {
  let ordinary = |expr: &Expr| matches!(expr, Expr::Name(n) if n.id.as_str() != "__init__");
  let clear = def.keywords.is_empty()
    && def.type_params.is_empty()
    && def.body.iter().all(|stmt| match stmt {
      Stmt::FunctionDef(f) => {
        f.name.as_str() != "__init__"
          || (single_init && f.decorator_list.is_empty() && f.type_params.is_empty())
      }
      Stmt::AsyncFunctionDef(f) => f.name.as_str() != "__init__",
      Stmt::ClassDef(c) => c.name.as_str() != "__init__",
      Stmt::Assign(a) => a.targets.iter().all(ordinary),
      Stmt::AnnAssign(a) => ordinary(&a.target),
      Stmt::Pass(_) => true,
      Stmt::Expr(e) => matches!(e.value.as_ref(), Expr::Constant(_)),
      _ => false,
    });
  clear.then(BTreeSet::new)
}

pub(super) fn read(module: &Module, members: &Members, mut expr: &Expr) -> Option<Member> {
  let mut parts = Vec::new();
  while let Expr::Attribute(attr) = expr {
    if parts.len() >= MAX_DEPTH {
      return None;
    }
    parts.push(attr.attr.as_str());
    expr = &attr.value;
  }
  let Expr::Name(name) = expr else { return None };
  let root = name.id.as_str();
  if members.contains_key(root) {
    return None;
  }
  match module.definitions.get(root)? {
    Definition::Import(_) => {}
    Definition::Function { .. } if parts.is_empty() => {}
    _ => return None,
  }
  let mut suffix = String::new();
  for part in parts.into_iter().rev() {
    suffix.push('.');
    suffix.push_str(part);
  }
  Some(Member::Assigned {
    root: root.to_owned(),
    suffix,
  })
}
