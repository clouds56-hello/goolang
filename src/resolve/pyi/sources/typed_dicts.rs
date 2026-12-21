//! A TypedDict value has a nominal declaration and one runtime
//! class, builtins.dict. Resolve the annotation of only the requested
//! field, so recursive declarations and unused fields cost no checks.

use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub(super) enum Dictionary {
  Other,
  // At least one base is a TypedDict, but the fields are uncertain.
  Incomplete,
  Known(Arc<BTreeSet<ClassId>>),
}

impl Sources {
  pub(in crate::resolve::pyi) fn typed_dict(&self, path: &str) -> Option<Ty> {
    let mut index = self.0.lock().ok()?;
    if index.roots.is_empty() {
      return None;
    }
    let (module, name) = index.definition(path)?;
    index.dict_type(&module, &name)
  }

  pub(in crate::resolve::pyi) fn dict_item(&self, path: &str, key: &str) -> Signature {
    let mut index = self.0.lock().ok()?;
    let id = (path.to_owned(), key.to_owned());
    if let Some(sig) = index.dict_items.get(&id) {
      return sig.clone();
    }
    let sig = index.dict_item(path, key).map(Arc::new);
    index.dict_items.insert(id, sig.clone());
    sig
  }

  pub(in crate::resolve::pyi) fn dict_get(&self, path: &str, key: &str, default: Ty) -> Signature {
    let field = self.dict_item(path, key)?;
    // Both integer widths cross into Python as int. The method can
    // return either the current value or the supplied default, even
    // for a required key in a dictionary that has since been edited.
    let mut arms = match default {
      Ty::Union(arms) => arms,
      value => vec![value],
    };
    for arm in &mut arms {
      if *arm == Ty::I32 {
        *arm = Ty::Int;
      }
    }
    arms.push(field.result.clone());
    let result = Ty::union(arms);
    if !result.valid_python_item() {
      return None;
    }
    TypeSize::default().include(&result, Span::default()).ok()?;
    Some(Arc::new(Callable {
      name: format!("{path}.get({key:?})"),
      params: None,
      result,
      alternatives: Vec::new(),
      source: field.source.clone(),
    }))
  }
}

impl Index {
  pub(super) fn dict_type(&mut self, module: &Module, name: &str) -> Option<Ty> {
    let Definition::Class { bases, dict, .. } = module.definitions.get(name)? else {
      return None;
    };
    if !dict.root && (bases.is_empty() || !dict.valid) {
      return None;
    }
    let id = ClassId::new(module, name);
    if matches!(self.dictionary(&id), Dictionary::Other) {
      return None;
    }
    Some(Ty::PythonTypedDict(
      format!("{}.{name}", module.name).into(),
    ))
  }

  fn dictionary(&mut self, id: &ClassId) -> Dictionary {
    if let Some(dict) = self.dictionaries.get(id) {
      return dict.clone();
    }
    // Failed intermediate lookups are local to this search. The same
    // base may be reachable with more budget from another declaration.
    let dict = self.dict_bases(id, &mut BTreeMap::new(), &mut 64);
    self.dictionaries.insert(id.clone(), dict.clone());
    dict
  }

  fn dict_bases(
    &mut self,
    id: &ClassId,
    seen: &mut BTreeMap<ClassId, Dictionary>,
    budget: &mut usize,
  ) -> Dictionary {
    if let Some(dict) = seen.get(id) {
      return dict.clone();
    }
    let Some(module) = self.module(&id.module) else {
      return Dictionary::Other;
    };
    let Some(Definition::Class { bases, dict, .. }) = module.definitions.get(&id.name) else {
      return Dictionary::Other;
    };
    let mut dictionary = dict.root;
    if !dict.valid {
      return if dictionary {
        Dictionary::Incomplete
      } else {
        Dictionary::Other
      };
    }
    // A cycle supplies no proof of inheritance. Visiting a shared
    // ancestor twice in a diamond still contributes only one origin.
    seen.insert(id.clone(), Dictionary::Other);
    let mut owners = BTreeSet::from([id.clone()]);
    let mut complete = true;
    for base in bases {
      let Some(left) = budget.checked_sub(1) else {
        complete = false;
        break;
      };
      *budget = left;
      let parent = module
        .resolve_path(base, ClassSource::Constructor)
        .and_then(|path| self.find(&path, budget).flatten())
        .map(|(module, name)| ClassId::new(&module, &name));
      let Some(parent) = parent else {
        complete = false;
        continue;
      };
      match self.dict_bases(&parent, seen, budget) {
        Dictionary::Known(ids) => {
          dictionary = true;
          owners.extend(ids.iter().cloned());
        }
        Dictionary::Incomplete => {
          dictionary = true;
          complete = false;
        }
        Dictionary::Other => complete = false,
      }
    }
    let dict = if !dictionary {
      Dictionary::Other
    } else if !complete {
      Dictionary::Incomplete
    } else {
      Dictionary::Known(Arc::new(owners))
    };
    seen.insert(id.clone(), dict.clone());
    dict
  }

  fn dict_item(&mut self, path: &str, key: &str) -> Option<Callable> {
    let (module, name) = self.definition(path)?;
    let Dictionary::Known(owners) = self.dictionary(&ClassId::new(&module, &name)) else {
      return None;
    };
    let mut field = None;
    for id in owners.iter() {
      let owner = self.module(&id.module)?;
      if owner.member(&id.name, key).is_some() && field.replace((owner, id)).is_some() {
        return None;
      }
    }
    let (owner, id) = field?;
    let Member::Attribute(expr) = owner.member(&id.name, key)? else {
      return None;
    };
    let mut annotations = Annotations {
      index: self,
      module: &owner,
      imported: path,
      view: None,
      receiver: None,
    };
    let result = annotations.dict_field(expr, 32)?;
    Some(Callable {
      name: format!("{path}[{key:?}]"),
      params: None,
      result,
      alternatives: Vec::new(),
      source: Some(owner.source.clone()),
    })
  }
}

impl Annotations<'_> {
  fn dict_field(&mut self, expr: &Expr, depth: usize) -> Option<Ty> {
    let depth = depth.checked_sub(1)?;
    if let Expr::Constant(c) = expr
      && let Constant::Str(text) = &c.value
    {
      return self.dict_field(&reader::quoted(text)?, depth);
    }
    // A presence qualifier affects whether a key exists. Python
    // already raised KeyError if the subscription did not succeed.
    let value = match expr {
      Expr::Subscript(s)
        if matches!(
          self.module.typing_name(&s.value),
          Some("Required" | "NotRequired")
        ) =>
      {
        &s.slice
      }
      _ => expr,
    };
    self.annotation(Some(value)).filter(Ty::live_python_read)
  }
}
