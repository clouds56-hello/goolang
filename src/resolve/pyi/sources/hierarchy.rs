//! Python's C3 order, computed on demand from class declarations.
//! Resolve aliases before comparing classes. Only the receiver path
//! supplied by the caller becomes a Goo type for Self.

use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct ClassId {
  pub(super) module: String,
  pub(super) name: String,
}

impl ClassId {
  pub fn new(module: &Module, name: &str) -> Self {
    Self {
      module: module.name.clone(),
      name: name.to_owned(),
    }
  }

  fn is_object(&self) -> bool {
    self.module == "builtins" && self.name == "object"
  }

  fn object() -> Self {
    Self {
      module: "builtins".into(),
      name: "object".into(),
    }
  }
}

pub(super) type Order = Vec<ClassId>;

impl Index {
  // Use the direct definition even when a base has no source or
  // Python may customize the order. Only consult C3 for a miss.
  pub(super) fn member_owner(
    &mut self,
    class: &ClassId,
    member: &str,
  ) -> Option<(Arc<Module>, String)> {
    let module = self.module(&class.module)?;
    if module.member(&class.name, member).is_some() {
      return Some((module, class.name.clone()));
    }
    if !self.orders.contains_key(class) {
      // Keep failed intermediate lookups local to this search. A deep
      // subclass can exhaust its budget before reaching a usable base.
      let order = self.linearize(class, &mut BTreeMap::new(), &mut 64);
      self.orders.insert(class.clone(), order);
    }
    let order = self.orders.get(class)?.as_ref()?;
    for base in order.iter().skip(1) {
      if base.is_object() {
        break;
      }
      let parent = self.modules.get(&base.module)?.as_ref()?;
      if parent.member(&base.name, member).is_some() {
        return Some((parent.clone(), base.name.clone()));
      }
    }
    None
  }

  fn linearize(
    &mut self,
    class: &ClassId,
    seen: &mut BTreeMap<ClassId, Option<Order>>,
    budget: &mut usize,
  ) -> Option<Order> {
    if class.is_object() {
      return Some(vec![class.clone()]);
    }
    if let Some(order) = seen.get(class) {
      return order.clone();
    }
    seen.insert(class.clone(), None);
    let module = self.module(&class.module)?;
    let Definition::Class {
      bases,
      custom: false,
      ..
    } = module.definitions.get(&class.name)?
    else {
      return None;
    };
    let mut parents = Vec::new();
    let mut unique = BTreeSet::new();
    let mut lists = Vec::new();
    for expr in bases {
      *budget = budget.checked_sub(1)?;
      let path = module.path(expr)?;
      let base = if matches!(path.as_str(), "object" | "builtins.object") {
        ClassId::object()
      } else {
        let path = if path.contains('.') {
          path
        } else {
          format!("{}.{}", module.name, path)
        };
        let (module, name) = self.find(&path, budget)??;
        ClassId::new(&module, &name)
      };
      if !unique.insert(base.clone()) {
        return None;
      }
      lists.push(self.linearize(&base, seen, budget)?);
      parents.push(base);
    }
    if parents.is_empty() {
      parents.push(ClassId::object());
    }
    lists.push(parents);
    let mut order = vec![class.clone()];
    let mut tails: Vec<_> = lists.iter().map(Vec::as_slice).collect();
    while tails.iter().any(|list| !list.is_empty()) {
      // Each base's own order and the written order of direct bases
      // must both be preserved. A blocked merge is inconsistent.
      let next = tails
        .iter()
        .filter_map(|list| list.first())
        .find(|head| {
          !tails
            .iter()
            .any(|list| list.get(1..).is_some_and(|tail| tail.contains(head)))
        })?
        .clone();
      for list in &mut tails {
        if list.first() == Some(&next) {
          *list = &list[1..];
        }
      }
      order.push(next);
    }
    seen.insert(class.clone(), Some(order.clone()));
    Some(order)
  }
}
