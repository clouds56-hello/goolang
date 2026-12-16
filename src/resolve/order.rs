//! Order package aliases and constants without recursing into the next item.
//! Nominal types and function signatures are already known and may be cyclic.

use super::*;

#[derive(Default)]
pub(super) struct Dependencies<'a>(BTreeMap<&'a str, Vec<(&'a str, Span)>>);

impl<'a> Dependencies<'a> {
  pub fn alias(&mut self, name: &'a str, ty: &'a Type, scopes: &'a Scopes) {
    let refs = self.0.entry(name).or_default();
    let mut work = vec![ty];
    while let Some(t) = work.pop() {
      match &t.value {
        TypeKind::Named(target, args) => {
          if let Some(key) = scopes.key(target, t.span) {
            refs.push((key, t.span));
          }
          work.extend(args);
        }
        TypeKind::List(inner) => work.push(inner),
        TypeKind::Tuple(items) | TypeKind::Union(items) => work.extend(items),
        TypeKind::Function(args, ret) => {
          work.push(ret);
          work.extend(args);
        }
      }
    }
  }

  pub fn constant(&mut self, name: &'a str, expr: &'a Expr, scopes: &'a Scopes) {
    let refs = self.0.entry(name).or_default();
    let mut work = vec![expr];
    while let Some(e) = work.pop() {
      match &e.value {
        ExprKind::Var(ident) => {
          if let Some(key) = scopes.ident(ident) {
            refs.push((key, e.span));
          }
        }
        ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => work.push(inner),
        ExprKind::Interpolate(parts) => {
          work.extend(parts.iter().rev().map(|part| &part.value));
        }
        ExprKind::Call(callee, args) => {
          work.extend(args);
          if let ExprKind::Field(base, _) = &callee.value {
            work.push(base);
          }
        }
        ExprKind::Binary(_, lhs, rhs) => {
          work.push(rhs);
          work.push(lhs);
        }
        _ => (),
      }
    }
  }

  pub fn ordered(self, what: &str) -> Result<Vec<&'a str>> {
    let mut result = Vec::with_capacity(self.0.len());
    let mut active = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&name, edges) in &self.0 {
      if ready.contains(name) {
        continue;
      }
      active.insert(name, 0);
      let mut stack = vec![(name, edges.iter())];
      while let Some((item, next)) = stack.last_mut() {
        if let Some(&(target, span)) = next.next() {
          if ready.contains(target) {
            continue;
          }
          let Some(edges) = self.0.get(target) else {
            continue;
          };
          if let Some(&first) = active.get(target) {
            let mut cycle = stack[first..].iter().map(|&(s, _)| s).collect::<Vec<_>>();
            cycle.push(target);
            return Err(span.error(format!("{what} cycle: {}", cycle.join(" -> "))));
          }
          active.insert(target, stack.len());
          stack.push((target, edges.iter()));
        } else {
          result.push(*item);
          active.remove(*item);
          ready.insert(*item);
          stack.pop();
        }
      }
    }
    Ok(result)
  }
}
