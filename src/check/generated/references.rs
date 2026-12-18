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
    found(&iter.iter.span.at("iter".to_owned()));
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
        found(name);
        visit(rhs, found);
      }
      S::AssignIndex(name, index, _, rhs) => {
        found(name);
        visit(index, found);
        visit(rhs, found);
      }
      S::AssignSlice(name, bounds, rhs) => {
        found(name);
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
    E::Var(name) => found(name),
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
      if let Some(call) = expr.value.call_site()
        && let E::Field(_, name) = &call.callee.value
      {
        found(name);
      }
      expr.value.visit_operands(|e| {
        visit(e, found);
        true
      });
    }
  }
}
