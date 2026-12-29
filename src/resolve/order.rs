//! Order package aliases, type defaults and constants iteratively.
//! Nominal types and function signatures may be cyclic.

use super::*;

pub(super) struct Dependencies<K>(BTreeMap<K, Vec<(K, Span)>>);

impl<K> Default for Dependencies<K> {
  fn default() -> Self {
    Self(BTreeMap::new())
  }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TypePart<'a> {
  Alias(&'a str),
  Default(&'a str, usize),
}

impl<'a> Dependencies<TypePart<'a>> {
  // Only omitted arguments depend on defaults. Each default includes
  // the remaining suffix so even a long parameter list needs one edge
  // per application. A reference with every argument skips that chain.
  pub fn type_part(
    &mut self,
    part: TypePart<'a>,
    ty: &'a Type,
    positions: &templates::Positions<'_>,
    scopes: &'a Scopes,
  ) -> Result<()> {
    use TypePart::*;
    let refs = self.0.entry(part).or_default();
    if let Default(name, index) = part
      && index + 1 < positions.len()
    {
      refs.push((Default(name, index + 1), ty.span));
    }
    let mut work = vec![ty];
    while let Some(t) = work.pop() {
      match &t.value {
        TypeKind::Const(_) | TypeKind::ImplicitPython | TypeKind::OmittedResult => {}
        TypeKind::Capture(_) => return Err(t.span.error("unexpanded macro type")),
        TypeKind::Named(target, args) => {
          if let Some(&(slot, span)) = positions.get(target.as_str()) {
            if let Default(_, index) = part
              && slot >= index
            {
              return Err(
                t.span
                  .error(format!("type default cannot refer to `{target}`"))
                  .previous(span)
                  .help("A default may use earlier type parameters and types in scope."),
              );
            }
          } else if let Some(key) = scopes.key(target, t.span) {
            refs.push((Alias(key), t.span));
            refs.push((Default(key, args.len()), t.span));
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
    Ok(())
  }

  pub fn types(self) -> Result<Vec<TypePart<'a>>> {
    self.order(|cycle| {
      let mut what = "type alias";
      let path = cycle
        .iter()
        .map(|node| match node {
          TypePart::Alias(name) => name.to_string(),
          TypePart::Default(name, index) => {
            what = "type default";
            format!("{name} (argument {})", index + 1)
          }
        })
        .collect::<Vec<_>>();
      format!("{what} cycle: {}", path.join(" -> "))
    })
  }
}

impl<'a> Dependencies<&'a str> {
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
          if let ExprKind::Field(base, _) | ExprKind::Selector(Some(base), _) = &callee.value {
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
    self.order(|cycle| format!("{what} cycle: {}", cycle.join(" -> ")))
  }
}

impl<K: Copy + Ord> Dependencies<K> {
  fn order(self, describe: impl Fn(&[K]) -> String) -> Result<Vec<K>> {
    let mut result = Vec::with_capacity(self.0.len());
    let mut active = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&name, edges) in &self.0 {
      if ready.contains(&name) {
        continue;
      }
      active.insert(name, 0);
      let mut stack = vec![(name, edges.iter())];
      while let Some((item, next)) = stack.last_mut() {
        if let Some(&(target, span)) = next.next() {
          if ready.contains(&target) {
            continue;
          }
          let Some(edges) = self.0.get(&target) else {
            continue;
          };
          if let Some(&first) = active.get(&target) {
            let mut cycle = stack[first..].iter().map(|&(s, _)| s).collect::<Vec<_>>();
            cycle.push(target);
            return Err(span.error(describe(&cycle)));
          }
          active.insert(target, stack.len());
          stack.push((target, edges.iter()));
        } else {
          result.push(*item);
          active.remove(item);
          ready.insert(*item);
          stack.pop();
        }
      }
    }
    Ok(result)
  }
}
