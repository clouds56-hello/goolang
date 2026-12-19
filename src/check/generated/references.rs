//! Collect earlier parameter names mentioned in an initializer. Passing a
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
  visit(expr, &mut |reference| match reference {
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
  });
  slots.into_iter().collect()
}

enum Reference<'a> {
  Read(&'a Ident),
  Call(&'a Ident),
}

type Use<'a> = &'a mut dyn FnMut(Reference<'_>);

fn conditions(tests: &[Condition], found: Use<'_>) {
  for test in tests {
    visit(test.input(), found);
  }
}

fn iteration(iter: &Iteration, found: Use<'_>) {
  visit(&iter.iter, found);
  if let Some((_, end)) = &iter.end {
    visit(end, found);
  } else {
    // A source can select an earlier callback parameter as its iterator.
    let name = iter.protocol_span().at("iter".to_owned());
    found(Reference::Read(&name));
    found(Reference::Call(&name));
  }
}

fn block(body: &Block, found: Use<'_>) {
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
        found(Reference::Read(name));
        visit(rhs, found);
      }
      S::AssignIndex(name, index, _, rhs) => {
        found(Reference::Read(name));
        visit(index, found);
        visit(rhs, found);
      }
      S::AssignSlice(name, bounds, rhs) => {
        found(Reference::Read(name));
        for bound in bounds.expressions() {
          visit(bound, found);
        }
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
        visit(manager, found);
        for method in ["enter", "exit"] {
          let name = manager.protocol_span(stmt.span).at(method.to_owned());
          found(Reference::Read(&name));
          found(Reference::Call(&name));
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

fn visit(expr: &Expr, found: Use<'_>) {
  use ExprKind as E;
  match &expr.value {
    E::Var(name) => found(Reference::Read(name)),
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
          E::Field(_, name) => {
            found(Reference::Read(name));
            found(Reference::Call(name));
          }
          E::Var(name) | E::Variant(_, name) => found(Reference::Call(name)),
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
