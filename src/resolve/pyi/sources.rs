//! Demand-driven lookup of Python interfaces. The cache belongs to one
//! package in one compilation. A missed lookup leaves the call dynamic.

mod hierarchy;
mod typed_dicts;

use super::{
  Alternative, Callable, Input, Parameter, Passing, Span, Ty, TypeSize,
  reader::{self, Definition, Function, Member, Module},
};
use hierarchy::{ClassId, Order};
use rustpython_parser::ast::{Constant, Expr};
use std::{
  collections::BTreeMap,
  path::PathBuf,
  sync::{Arc, Mutex},
};

#[derive(Debug)]
pub(super) struct Sources(Mutex<Index>);

type Signature = Option<Arc<Callable>>;

#[derive(Clone, Copy, Eq, PartialEq)]
enum ClassSource {
  Annotation,
  Constructor,
}

fn scalar(name: &str) -> Option<Ty> {
  Some(match name {
    "bool" => Ty::Bool,
    "int" => Ty::Int,
    "float" => Ty::Float,
    "complex" => Ty::Complex,
    "str" => Ty::Str,
    "bytes" => Ty::Bytes,
    "bytearray" => Ty::ByteArray,
    _ => return None,
  })
}

fn imported_scalar(path: &str) -> Option<Ty> {
  scalar(path.strip_prefix("builtins.")?)
}

// A declaration containing typing.Self can give two different results
// for the same Python path. Keep the static receiver in the cache key.
type Receiver = (String, Option<Ty>);

#[derive(Default, Debug)]
struct Index {
  roots: Vec<PathBuf>,
  modules: BTreeMap<String, Option<Arc<Module>>>,
  orders: BTreeMap<ClassId, Option<Order>>,
  dictionaries: BTreeMap<ClassId, typed_dicts::Dictionary>,
  dict_items: BTreeMap<(String, String), Signature>,
  attributes: BTreeMap<(Receiver, String), Option<Ty>>,
  calls: BTreeMap<(Receiver, Option<String>), Signature>,
}

impl Sources {
  pub fn new(roots: &[PathBuf]) -> Self {
    Self(Mutex::new(Index {
      roots: roots.to_vec(),
      ..Index::default()
    }))
  }

  pub fn accepts(&self, actual: &str, expected: &str) -> bool {
    self
      .0
      .lock()
      .is_ok_and(|mut index| index.accepts(actual, expected))
  }

  pub fn attribute(&self, path: &str, name: &str, view: Option<&Ty>) -> Option<Ty> {
    let mut index = self.0.lock().ok()?;
    if index.roots.is_empty() {
      return None;
    }
    let key = ((path.to_owned(), view.cloned()), name.to_owned());
    if let Some(ty) = index.attributes.get(&key) {
      return ty.clone();
    }
    let ty = index.attribute(path, name, view);
    index.attributes.insert(key, ty.clone());
    ty
  }

  pub(super) fn has_static_method(&self, path: &str, member: &str) -> bool {
    self
      .0
      .lock()
      .is_ok_and(|mut index| index.has_static_method(path, member))
  }

  pub fn lookup(&self, path: &str, method: Option<&str>, view: Option<&Ty>) -> Signature {
    let mut index = self.0.lock().ok()?;
    if index.roots.is_empty() {
      return None;
    }
    let key = ((path.to_owned(), view.cloned()), method.map(str::to_owned));
    if let Some(sig) = index.calls.get(&key) {
      return sig.clone();
    }
    let mut signature = index.signature(path, method, view);
    if signature.is_none()
      && method.is_none()
      && let Some((class, member)) = path.rsplit_once('.')
      && index.has_static_method(class, member)
    {
      signature = index.signature(class, Some(member), None);
    }
    let sig = signature.map(Arc::new);
    index.calls.insert(key, sig.clone());
    sig
  }
}

impl Index {
  fn module(&mut self, name: &str) -> Option<Arc<Module>> {
    self
      .modules
      .entry(name.to_owned())
      .or_insert_with(|| Module::load(&self.roots, name).map(Arc::new))
      .clone()
  }

  // Share a budget across star imports. A cycle, an unreadable
  // re-export or two sources for one name gives no reliable signature.
  // Some(None) is a definite miss, safe to skip in a star import.
  fn find(&mut self, path: &str, budget: &mut usize) -> Option<Option<(Arc<Module>, String)>> {
    self.find_name(path, budget, false)
  }

  fn find_name(
    &mut self,
    path: &str,
    budget: &mut usize,
    binding: bool,
  ) -> Option<Option<(Arc<Module>, String)>> {
    *budget = budget.checked_sub(1)?;
    let (parent, name) = path.rsplit_once('.')?;
    let module = self.module(parent)?;
    if binding && !module.stable_binding(name) {
      return None;
    }
    match module.definitions.get(name) {
      // A built-in needs no source file. Keep its importing declaration
      // so it participates in the same ambiguity checks as a class.
      Some(Definition::Import(target)) if imported_scalar(target).is_none() => {
        return self.find_name(target, budget, binding);
      }
      Some(_) => return Some(Some((module, name.to_owned()))),
      None => {}
    }
    let mut found = None;
    for source in &module.stars {
      *budget = budget.checked_sub(1)?;
      if self.module(source)?.exports(name)
        && let Some(value) = self.find(&format!("{source}.{name}"), budget)?
        && found.replace(value).is_some()
      {
        return None;
      }
    }
    Some(found)
  }

  fn definition(&mut self, path: &str) -> Option<(Arc<Module>, String)> {
    self.find(path, &mut 32)?
  }

  // This is only for arguments of Python operations. A Goo binding
  // retains its nominal type, even if two paths are re-exports.
  fn accepts(&mut self, actual: &str, expected: &str) -> bool {
    let Some((parent, target)) = self.definition(expected) else {
      return false;
    };
    let mut pending = vec![actual.to_owned()];
    let mut seen = std::collections::BTreeSet::new();
    let mut budget = 32;
    while let Some(path) = pending.pop() {
      if budget == 0 {
        break;
      }
      if !seen.insert(path.clone()) {
        continue;
      }
      let Some(Some((module, name))) = self.find(&path, &mut budget) else {
        continue;
      };
      if module.name == parent.name && name == target {
        return true;
      }
      if let Some(Definition::Class { bases, .. }) = module.definitions.get(&name) {
        pending.extend(
          bases
            .iter()
            .filter_map(|base| module.path(base))
            .take(budget),
        );
      }
    }
    false
  }

  fn attribute(&mut self, path: &str, member: &str, view: Option<&Ty>) -> Option<Ty> {
    let (module, name) = self.definition(path)?;
    let receiver = ClassId::new(&module, &name);
    let (owner, class) = self.member_owner(&receiver, member)?;
    let field = owner.member(&class, member)?;
    if matches!(field, Member::Constructed(_)) {
      // An override may skip the base initializer altogether. Only
      // inherit a constructed field with the initializer that made it.
      let (initializer, name) = self.member_owner(&receiver, "__init__")?;
      if initializer.name != owner.name || name != class {
        return None;
      }
    }
    let mut annotations = Annotations {
      index: self,
      module: &owner,
      imported: path,
      view,
      receiver: Some(&receiver),
    };
    match field {
      Member::Attribute(expr) | Member::Property(expr) => annotations
        .annotation(Some(expr))
        .filter(Ty::live_python_read),
      // A call needs a bound name and a class definition. An unknown
      // factory or an unbound dotted path supplies no instance type.
      Member::Constructed(callee) => {
        let source = ClassSource::Constructor;
        annotations.class(owner.resolve_path(callee, source)?, source)
      }
      Member::Method(_) | Member::Static(_) | Member::Assigned { .. } | Member::Unknown => None,
    }
  }

  fn has_static_method(&mut self, path: &str, member: &str) -> bool {
    if self.roots.is_empty() {
      return false;
    }
    let Some((module, name)) = self.definition(path) else {
      return false;
    };
    let class = ClassId::new(&module, &name);
    self
      .member_owner(&class, member)
      .is_some_and(|(module, name)| matches!(module.member(&name, member), Some(Member::Static(_))))
  }

  fn signature(&mut self, path: &str, method: Option<&str>, view: Option<&Ty>) -> Option<Callable> {
    let (module, name) = self.definition(path)?;
    if let Some(result) = self.dict_type(&module, &name) {
      // TypedDict constructors have dict's dynamic arguments. A key
      // named __init__ cannot supply a constructor signature.
      return method.is_none().then(|| Callable {
        name: path.to_owned(),
        params: None,
        alternatives: Vec::new(),
        discard: false,
        result,
        source: Some(module.source.clone()),
      });
    }
    let receiver = match module.definitions.get(&name)? {
      Definition::Class { .. } => Some(ClassId::new(&module, &name)),
      Definition::Function { .. } if method.is_none() => None,
      _ => return None,
    };
    let member = method.unwrap_or("__init__");
    let declaration = receiver
      .as_ref()
      .and_then(|class| self.member_owner(class, member));
    if method.is_some()
      && let Some((parent, class)) = &declaration
      && let Some(Member::Assigned { root, suffix }) = parent.member(class, member)
    {
      self.unshadowed(receiver.as_ref()?, member)?;
      let target = parent.assigned_target(root, suffix)?;
      return self.assigned_method(path, member, &target);
    }
    let mut annotations = Annotations {
      index: self,
      module: declaration.as_ref().map_or(&module, |(parent, _)| parent),
      imported: path,
      view,
      receiver: receiver.as_ref(),
    };
    let mut bind_receiver = receiver.is_some();
    let functions = if receiver.is_some() {
      declaration
        .as_ref()
        .and_then(|(parent, class)| match parent.member(class, member)? {
          Member::Static(f) if method.is_some() => {
            bind_receiver = false;
            Some(std::slice::from_ref(f))
          }
          Member::Method(f) => Some(f.as_slice()),
          _ => None,
        })
    } else if let Some(Definition::Function { functions, .. }) = module.definitions.get(&name) {
      Some(functions.as_slice())
    } else {
      return None;
    };
    let constructor = receiver.is_some() && method.is_none();
    let fallback = if constructor {
      Ty::PythonClass(path.into())
    } else {
      Ty::PyObject
    };
    let mut case = |f: &Function| Alternative {
      params: annotations.params(f, bind_receiver),
      result: if constructor {
        fallback.clone()
      } else {
        annotations.result(f)
      },
    };
    let (params, result, alternatives) = match functions {
      Some([function]) => {
        let single = case(function);
        if function.generator
          && !matches!(single.result, Ty::PythonIterator(_) | Ty::PythonIterable(_))
        {
          return None;
        }
        (single.params, single.result, Vec::new())
      }
      Some(functions) => (None, fallback.clone(), functions.iter().map(case).collect()),
      None if constructor => (None, fallback, Vec::new()),
      None => return None,
    };
    Some(Callable {
      name: match method {
        Some(member) => format!("{path}.{member}"),
        None => path.to_owned(),
      },
      params,
      alternatives,
      discard: false,
      result,
      source: Some(annotations.module.source.clone()),
    })
  }

  fn assigned_method(&mut self, path: &str, member: &str, target: &str) -> Option<Callable> {
    if matches!(
      member,
      "__init__" | "__new__" | "__init_subclass__" | "__class_getitem__"
    ) {
      return None;
    }
    let (module, name) = self.find_name(target, &mut 32, true)??;
    let Definition::Function {
      functions,
      binds: true,
    } = module.definitions.get(&name)?
    else {
      return None;
    };
    let [function] = functions.as_slice() else {
      return None;
    };
    // Binding supplies one positional input. Annotations, including
    // any class aliases, still refer to the defining function's module.
    let mut annotations = Annotations {
      index: self,
      module: &module,
      imported: target,
      view: None,
      receiver: None,
    };
    let params = annotations.params(function, true)?;
    let result = annotations.result(function);
    if function.generator && !matches!(result, Ty::PythonIterator(_) | Ty::PythonIterable(_)) {
      return None;
    }
    Some(Callable {
      name: format!("{path}.{member}"),
      params: Some(params),
      alternatives: Vec::new(),
      discard: false,
      result,
      source: Some(module.source.clone()),
    })
  }
}

impl Module {
  fn assigned_target(&self, root: &str, suffix: &str) -> Option<String> {
    // Recheck the root after reading the entire module. A later
    // definition or a star import can invalidate the reference.
    if !self.stable_binding(root) {
      return None;
    }
    match self.definitions.get(root)? {
      Definition::Import(target) => Some(format!("{target}{suffix}")),
      Definition::Function { .. } => Some(format!("{}.{root}", self.name)),
      _ => None,
    }
  }

  fn member(&self, class: &str, name: &str) -> Option<&Member> {
    let Definition::Class { members, .. } = self.definitions.get(class)? else {
      return None;
    };
    members.get(name)
  }

  pub(super) fn path(&self, expr: &Expr) -> Option<String> {
    self.resolve_path(expr, ClassSource::Annotation)
  }

  fn resolve_path(&self, expr: &Expr, source: ClassSource) -> Option<String> {
    let mut expr = expr;
    let mut members = Vec::new();
    while let Expr::Attribute(attr) = expr {
      members.push(attr.attr.as_str());
      expr = &attr.value;
    }
    let Expr::Name(name) = expr else { return None };
    let name = name.id.as_str();
    let mut path = match self.definitions.get(name) {
      Some(Definition::Import(target)) => target.clone(),
      Some(Definition::Class { .. }) => format!("{}.{name}", self.name),
      None if source == ClassSource::Annotation => name.to_owned(),
      _ => return None,
    };
    for member in members.into_iter().rev() {
      path.push('.');
      path.push_str(member);
    }
    Some(path)
  }
}

struct Annotations<'a> {
  index: &'a mut Index,
  module: &'a Module,
  imported: &'a str,
  view: Option<&'a Ty>,
  receiver: Option<&'a ClassId>,
}

impl Annotations<'_> {
  fn result(&mut self, function: &Function) -> Ty {
    self
      .annotation(function.returns.as_deref())
      .unwrap_or(Ty::PyObject)
  }

  fn params(&mut self, function: &Function, mut bound: bool) -> Option<Vec<Parameter>> {
    let args = &function.args;
    if args.vararg.is_some() || args.kwarg.is_some() {
      return None;
    }
    let mut params = Vec::new();
    for (group, passing) in [
      (&args.posonlyargs, Passing::Positional),
      (&args.args, Passing::Either),
      (&args.kwonlyargs, Passing::Keyword),
    ] {
      for arg in group {
        if bound {
          if passing == Passing::Keyword {
            return None;
          }
          bound = false;
          continue;
        }
        params.push(Parameter {
          name: arg.def.arg.to_string(),
          ty: self
            .annotation(arg.def.annotation.as_deref())
            .map_or(Input::Dynamic, Input::Python),
          optional: arg.default.is_some(),
          passing,
        });
      }
    }
    (!bound).then_some(params)
  }

  fn annotation(&mut self, expr: Option<&Expr>) -> Option<Ty> {
    let ty = self.ty(expr?, 32)?;
    if !ty.checked_python_value() {
      return None;
    }
    TypeSize::default().include(&ty, Span::default()).ok()?;
    Some(ty)
  }

  fn class(&mut self, path: String, source: ClassSource) -> Option<Ty> {
    let path = if path.contains('.') {
      path
    } else {
      format!("{}.{}", self.module.name, path)
    };
    let (module, class) = self.index.definition(&path)?;
    match module.definitions.get(&class)? {
      Definition::Class { .. } => {}
      Definition::Import(target) if source == ClassSource::Annotation => {
        return imported_scalar(target);
      }
      _ => return None,
    }
    if let Some(dict) = self.index.dict_type(&module, &class) {
      return Some(dict);
    }
    if self
      .receiver
      .is_some_and(|id| id.module == module.name && id.name == class)
    {
      return Some(Ty::PythonClass(self.imported.into()));
    }
    // A public API can expose a model and its layers from different
    // submodules. Keep explicitly imported annotation paths intact.
    let parent = self.imported.rsplit_once('.')?.0;
    let child = source == ClassSource::Constructor
      && module
        .name
        .strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('.'));
    if parent != module.name && (module.name == self.module.name || child) {
      let public = format!("{parent}.{class}");
      if let Some((export, name)) = self.index.definition(&public)
        && export.name == module.name
        && name == class
      {
        return Some(Ty::PythonClass(public.into()));
      }
    }
    Some(Ty::PythonClass(path.into()))
  }

  // An explicit Any describes a dynamic item. The enclosing Python
  // collection still has a known class and keeps its identity.
  fn live_part(&mut self, expr: &Expr, depth: usize) -> Option<Ty> {
    if let Expr::Constant(value) = expr
      && let Constant::Str(text) = &value.value
    {
      return self.live_part(&reader::quoted(text)?, depth.checked_sub(1)?);
    }
    if matches!(
      self.module.path(expr).as_deref(),
      Some("typing.Any" | "typing_extensions.Any")
    ) {
      return Some(Ty::PyObject);
    }
    self.ty(expr, depth).filter(Ty::valid_python_item)
  }

  fn ty(&mut self, expr: &Expr, depth: usize) -> Option<Ty> {
    let depth = depth.checked_sub(1)?;
    match expr {
      Expr::Constant(value) => match &value.value {
        Constant::None => Some(Ty::NoneType),
        Constant::Str(text) => self.ty(&reader::quoted(text)?, depth),
        _ => None,
      },
      Expr::BinOp(b) if b.op == rustpython_parser::ast::Operator::BitOr => Some(Ty::union(vec![
        self.ty(&b.left, depth)?,
        self.ty(&b.right, depth)?,
      ])),
      Expr::Subscript(sub) => {
        let path = self.module.path(&sub.value)?;
        let fields = match sub.slice.as_ref() {
          Expr::Tuple(tuple) => &tuple.elts[..],
          item => std::slice::from_ref(item),
        };
        if let (Some(kind), [item]) = (Ty::python_iteration_type(&path), fields) {
          return Some(kind(Box::new(self.live_part(item, depth)?)));
        }
        match (path.as_str(), fields) {
          (path, [key, value]) if Ty::is_python_mapping_path(path) => Some(Ty::python_mapping(
            self.live_part(key, depth)?,
            self.live_part(value, depth)?,
          )),
          (path, [key, value]) if Ty::is_python_dict_path(path) => Some(Ty::python_dict(
            self.live_part(key, depth)?,
            self.live_part(value, depth)?,
          )),
          ("typing.Optional" | "typing_extensions.Optional", [inner]) => {
            Some(Ty::union(vec![self.ty(inner, depth)?, Ty::NoneType]))
          }
          ("typing.Union" | "typing_extensions.Union", [_, ..]) => {
            let arms = fields
              .iter()
              .map(|field| self.ty(field, depth))
              .collect::<Option<_>>()?;
            Some(Ty::union(arms))
          }
          ("tuple" | "builtins.tuple" | "typing.Tuple", [_, ..]) => {
            let fields = fields
              .iter()
              .map(|field| self.ty(field, depth))
              .collect::<Option<_>>()?;
            Some(Ty::Tuple(fields))
          }
          _ => None,
        }
      }
      Expr::Name(_) | Expr::Attribute(_) => {
        let path = self.module.path(expr)?;
        let name = path.strip_prefix("builtins.").unwrap_or(&path);
        if let Some(ty) = scalar(name) {
          return Some(ty);
        }
        Some(match name {
          "typing.Self" | "typing_extensions.Self" | "Self" => {
            self.receiver?;
            match self.view {
              Some(ty) => ty.clone(),
              None => Ty::PythonClass(self.imported.into()),
            }
          }
          _ if name.starts_with("typing.") || name.starts_with("typing_extensions.") => {
            return None;
          }
          _ => self.class(path, ClassSource::Annotation)?,
        })
      }
      _ => None,
    }
  }
}
