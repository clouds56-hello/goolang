//! Collect earlier parameter names mentioned in an initializer. Passing a
//! shadowed name is harmless. Normal lexical checking decides its meaning.
//! A wide declaration with independent defaults needs no quadratic argument
//! lists, even when all defaults are omitted.

use crate::syntax::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn parameters(expr: &Expr, earlier: &BTreeMap<&str, usize>) -> Vec<usize> {
  let mut slots = BTreeSet::new();
  visit(expr, &mut |name| {
    if let Some(&slot) = earlier.get(name.value.as_str()) {
      slots.insert(slot);
    }
  });
  slots.into_iter().collect()
}

type Use<'a> = &'a mut dyn FnMut(&Ident);

fn condition(test: &Condition, found: Use<'_>) {
  let (Condition::Bool(e) | Condition::Let(_, e)) = test;
  visit(e, found);
}

fn iteration(iter: &Iteration, found: Use<'_>) {
  visit(&iter.iter, found);
  if let Some((_, end)) = &iter.end {
    visit(end, found);
  }
}

fn block(body: &Block, found: Use<'_>) {
  use StmtKind as S;
  for stmt in &body.stmts {
    match &stmt.value {
      S::Let { init, .. } | S::Eval(init) | S::Return(Some(init)) | S::Break(Some(init)) => {
        visit(init, found)
      }
      S::LetElse(_, init, otherwise) => {
        visit(init, found);
        block(otherwise, found);
      }
      S::Assign(name, _, rhs) => {
        found(name);
        visit(rhs, found);
      }
      S::AssignIndex(name, index, rhs) => {
        found(name);
        visit(index, found);
        visit(rhs, found);
      }
      S::While(test, body) => {
        condition(test, found);
        block(body, found);
      }
      S::For(iter, body) => {
        iteration(iter, found);
        block(body, found);
      }
      S::Return(None) | S::Break(None) | S::Continue => (),
    }
  }
  if let Some(tail) = &body.tail {
    visit(tail, found);
  }
}

fn visit(expr: &Expr, found: Use<'_>) {
  use ExprKind as E;
  match &expr.value {
    E::Var(name) => found(name),
    E::Literal(_) | E::Int(_) | E::Bool(_) | E::Str(_) | E::Variant(..) => (),
    E::Specialize(e, _)
    | E::Field(e, _)
    | E::Lambda(_, e)
    | E::Try(e)
    | E::Is(e, _)
    | E::Unary(_, e) => visit(e, found),
    E::Binary(_, a, b) | E::Index(a, b) => {
      visit(a, found);
      visit(b, found);
    }
    E::Tuple(items) | E::List(items) | E::Set(items) => {
      for item in items {
        visit(item, found);
      }
    }
    E::Dict(pairs) => {
      for (k, v) in pairs {
        visit(k, found);
        visit(v, found);
      }
    }
    E::Record(_, fields, base) => {
      for (_, e) in fields {
        visit(e, found);
      }
      if let Some(expr) = base {
        visit(expr, found);
      }
    }
    E::Interpolate(parts) => {
      for part in parts {
        visit(&part.value, found);
      }
    }
    E::Call(callee, args) => {
      visit(callee, found);
      for e in args {
        visit(e, found);
      }
    }
    E::NamedCall(call) => {
      visit(&call.callee, found);
      for e in &call.positional {
        visit(e, found);
      }
      for (_, e) in &call.named {
        visit(e, found);
      }
    }
    E::Slice(base, from, to) => {
      visit(base, found);
      for e in from.iter().chain(to) {
        visit(e, found);
      }
    }
    E::Block(body) | E::Loop(_, body) => block(body, found),
    E::If(test, yes, no) => {
      condition(test, found);
      block(yes, found);
      if let Some(e) = no {
        visit(e, found);
      }
    }
    E::Match(value, arms) => {
      visit(value, found);
      for arm in arms {
        if let Some(e) = &arm.guard {
          visit(e, found);
        }
        visit(&arm.body, found);
      }
    }
    E::Comprehension(output, generators) => {
      for generator in generators {
        iteration(&generator.iteration, found);
        for test in &generator.guards {
          condition(test, found);
        }
      }
      match output.as_ref() {
        Projection::List(e) | Projection::Set(e) => visit(e, found),
        Projection::Dict(k, v) => {
          visit(k, found);
          visit(v, found);
        }
      }
    }
  }
}
