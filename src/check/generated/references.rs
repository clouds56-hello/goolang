//! Walk expressions before checking their types. For default arguments,
//! collect earlier parameter names mentioned in an initializer. Passing a
//! shadowed name is harmless. Normal lexical checking decides its meaning.
//! A wide declaration with independent defaults needs no quadratic argument
//! lists, even when all defaults are omitted.

use crate::{package::Scopes, resolve::Environment, syntax::*};
use std::collections::{BTreeMap, BTreeSet};

// Omitted callbacks can refer to earlier inputs without spelling them
// in a default expression. Free names use file and block imports.
// A member's owner is not yet known, so keep the possible names for
// that selector. Actual method selection still uses the receiver type.
pub(super) struct Callbacks<'a> {
  scopes: &'a Scopes,
  functions: BTreeMap<&'a str, BTreeSet<&'a str>>,
  members: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

impl<'a> Callbacks<'a> {
  pub(super) fn new(env: &Environment<'a>) -> Self {
    let mut names = Self {
      scopes: env.scopes,
      functions: BTreeMap::new(),
      members: BTreeMap::new(),
    };
    for sig in &env.functions {
      for default in sig.defaults {
        let ParameterDefault::Using(callback) = default else {
          continue;
        };
        let key = sig.name.value.as_str();
        if let Some(role) = sig.protocol {
          names
            .members
            .entry(&role.value)
            .or_default()
            .insert(&callback.value);
        }
        let set = if env.by_name.contains_key(key) {
          names.functions.entry(key).or_default()
        } else {
          let (_, selector) = key
            .rsplit_once("::")
            .expect("qualified associated function");
          names.members.entry(selector).or_default()
        };
        set.insert(&callback.value);
      }
    }
    names
  }
}

pub(super) fn parameters(
  expr: &Expr,
  earlier: &BTreeMap<&str, usize>,
  callbacks: &Callbacks<'_>,
) -> Vec<usize> {
  if earlier.is_empty() {
    return vec![];
  }
  let mut slots = BTreeSet::new();
  let mut add = |name: &str| {
    if let Some(&slot) = earlier.get(name) {
      slots.insert(slot);
    }
  };
  let mut observe = |reference: Reference<'_>| match reference {
    Reference::Read(name) => add(&name.value),
    Reference::Call(name) => {
      if callbacks.functions.is_empty() && callbacks.members.is_empty() {
        return;
      }
      let free = callbacks
        .scopes
        .ident(name)
        .and_then(|key| callbacks.functions.get(key));
      let members = callbacks.members.get(name.value.as_str());
      for input in free.into_iter().chain(members).flatten() {
        add(input);
      }
    }
  };
  visit(expr, &mut Scan::Names(&mut observe));
  slots.into_iter().collect()
}

enum Reference<'a> {
  Read(&'a Ident),
  Call(&'a Ident),
}

// A default initializer may capture a parameter through a lambda. By
// contrast, propagation always belongs to the innermost function.
enum Scan<'a> {
  Names(&'a mut dyn FnMut(Reference<'_>)),
  Assignments(&'a mut dyn FnMut(&Expr)),
  Propagation(&'a mut Propagation),
}

/// A `with` can propagate via its exit or a Result tail. Only checking
/// the receiver and body can distinguish that case from plain cleanup.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::check) enum Propagation {
  None,
  Context,
  Direct,
}

impl Scan<'_> {
  fn observe(&mut self, reference: Reference<'_>) {
    if let Self::Names(found) = self {
      found(reference);
    }
  }
}

pub(in crate::check) fn assignments(body: &Block, mut write: impl FnMut(&Expr)) {
  block(body, &mut Scan::Assignments(&mut write));
}

pub(in crate::check) fn body_propagation(body: &Block) -> Propagation {
  let mut kind = Propagation::None;
  block(body, &mut Scan::Propagation(&mut kind));
  kind
}

pub(in crate::check) fn expr_propagation(expr: &Expr) -> Propagation {
  let mut kind = Propagation::None;
  visit(expr, &mut Scan::Propagation(&mut kind));
  kind
}

fn conditions(tests: &[Condition], found: &mut Scan<'_>) {
  for test in tests {
    visit(test.input(), found);
  }
}

fn iteration(iter: &Iteration, found: &mut Scan<'_>) {
  visit(&iter.iter, found);
  if let Some((_, end)) = &iter.end {
    visit(end, found);
  } else {
    // A source can select an earlier callback parameter as its iterator.
    let name = iter.protocol_span().at("iter".to_owned());
    found.observe(Reference::Read(&name));
    found.observe(Reference::Call(&name));
  }
}

fn block(body: &Block, found: &mut Scan<'_>) {
  use StmtKind as S;
  for stmt in &body.stmts {
    match &stmt.value {
      S::Let { init, .. } | S::Eval(init) | S::Return(Some(init)) | S::Break(_, Some(init)) => {
        visit(init, found)
      }
      S::LetElse(_, init, otherwise) => {
        visit(init, found);
        block(otherwise, found);
      }
      S::Assign(name, _, rhs) => {
        found.observe(Reference::Read(name));
        visit(rhs, found);
      }
      S::AssignAccess(target, _, rhs) => {
        if let Scan::Assignments(write) = found {
          write(target);
        }
        visit(target, found);
        visit(rhs, found);
      }
      S::While(_, test, body) => {
        conditions(test, found);
        block(body, found);
      }
      S::For(_, iter, body) => {
        iteration(iter, found);
        block(body, found);
      }
      S::With(manager, _, body) => {
        if let Scan::Propagation(kind) = found
          && **kind == Propagation::None
        {
          **kind = Propagation::Context;
        }
        visit(manager, found);
        for method in ["enter", "exit"] {
          let name = manager.protocol_span(stmt.span).at(method.to_owned());
          found.observe(Reference::Read(&name));
          found.observe(Reference::Call(&name));
        }
        block(body, found);
      }
      S::Return(None) | S::Break(_, None) | S::Continue(_) => (),
    }
  }
  if let Some(tail) = &body.tail {
    visit(tail, found);
  }
}

fn visit(expr: &Expr, found: &mut Scan<'_>) {
  use ExprKind as E;
  if let Scan::Propagation(seen) = found {
    if matches!(expr.value, E::Try(..)) {
      **seen = Propagation::Direct;
    }
    if **seen == Propagation::Direct || matches!(expr.value, E::Lambda(..)) {
      return;
    }
  }
  match &expr.value {
    E::Var(name) => found.observe(Reference::Read(name)),
    E::Lambda(_, body) => match body.as_ref() {
      LambdaBody::Expression(expr) => visit(expr, found),
      LambdaBody::Block { body, .. } => block(body, found),
    },
    E::Block(body) | E::Loop(_, body) => block(body, found),
    E::If(test, yes, no) => {
      conditions(test, found);
      block(yes, found);
      if let Some(e) = no {
        visit(e, found);
      }
    }
    E::Match(value, arms) => {
      visit(value, found);
      for arm in arms {
        conditions(&arm.guard, found);
        visit(&arm.body, found);
      }
    }
    E::Comprehension(output, generators) => {
      for generator in generators {
        iteration(&generator.iteration, found);
        conditions(&generator.guards, found);
      }
      match output.as_ref() {
        Projection::List(e) | Projection::Set(e) => visit(e, found),
        Projection::Dict(k, v) => {
          visit(k, found);
          visit(v, found);
        }
      }
    }
    _ => {
      // A dot call can use an earlier callback parameter. Include the
      // selector in the initializer's scope even when a method or field
      // might later win. A plain field read has no such dependency.
      if let Some(call) = expr.value.call_site() {
        match &call.callee.value {
          E::Field(_, name) | E::Selector(_, name) => {
            found.observe(Reference::Read(name));
            found.observe(Reference::Call(name));
          }
          E::Var(name) | E::Variant(_, name) => found.observe(Reference::Call(name)),
          _ => {}
        }
      }
      expr.value.visit_operands(|e| {
        visit(e, found);
        true
      });
    }
  }
}
