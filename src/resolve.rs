//! Collect package names before resolving types, constants, or function bodies.
//! A sorted index also makes function IDs independent of source order.

mod constants;
mod interfaces;
mod order;
mod parameters;
mod protocols;
pub(crate) mod pyi;
pub(crate) mod requirements;
mod templates;
mod transparent;

pub(crate) use interfaces::InterfaceRole;
pub(crate) use parameters::{Parameters, refutable};

use crate::{
  Diagnostic, Span,
  package::Scopes,
  syntax::*,
  types::{EXIT_OUTCOME, Ty, TypeSize, covers},
};
pub use goo_runtime::Scalar as Constant;
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::{LazyLock, OnceLock},
};

type ParsedFormat = std::result::Result<goo_runtime::FormatSpec, &'static str>;

type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Clone, Debug)]
pub(crate) struct InterfaceBound {
  pub slot: usize,
  pub contract: Ty,
}

#[derive(Debug)]
pub struct Signature<'a> {
  pub name: &'a Ident,
  pub(crate) source: &'a Item,
  /// A named host export in this build. Source access is checked at lookup.
  pub public: bool,
  pub(crate) python_defaults: bool,
  pub(crate) python_method: bool,
  pub test: bool,
  pub kernel: Option<KernelOptions>,
  pub target: Option<FunctionTarget>,
  pub(crate) binding: Option<&'a FunctionBinding>,
  pub(crate) protocol: Option<&'a Ident>,
  pub generics: &'a [Ident],
  pub(crate) bounds: Vec<InterfaceBound>,
  pub(crate) requirements: Vec<(Ty, Span)>,
  pub(crate) inferred: requirements::Requirements,
  pub params: Vec<Ty>,
  /// One pattern per positional input, in declaration order.
  pub patterns: Vec<&'a Pattern>,
  /// Input position and bound name, in pattern order. Discards have no binding.
  pub bindings: Vec<(usize, &'a Ident)>,
  pub defaults: &'a [ParameterDefault],
  pub result: Ty,
  pub(crate) implicit_python_result: bool,
  pub body: &'a Block,
}

impl Signature<'_> {
  pub(crate) fn class_method(&self) -> bool {
    self.python_method && self.source.implementation().is_some()
  }

  pub(crate) fn static_method(&self) -> bool {
    self.python_method && self.source.implementation().is_some_and(|m| !m.receiver)
  }

  pub(crate) fn omitted_result(&self) -> bool {
    matches!(&self.source.kind, ItemKind::Function { result, .. }
      if matches!(result.value, TypeKind::OmittedResult | TypeKind::ImplicitPython))
  }

  pub(crate) fn required(&self) -> usize {
    self.params.len() - self.defaults.len()
  }

  pub(crate) fn default_at(&self, slot: usize) -> Option<&ParameterDefault> {
    self.defaults.get(slot.checked_sub(self.required())?)
  }

  pub(crate) fn accepts_count(&self, count: usize) -> bool {
    (self.required()..=self.params.len()).contains(&count)
  }
}

#[derive(Clone, Copy)]
pub(crate) enum BuiltinMember<'a> {
  PythonAttempt,
  PythonCallback,
  PythonNamedCallback,
  FloatFromHex,
  BytesFromHex,
  ArrayFromHex,
  IntFromBytes,
  TextMap,
  ByteMap,
  DictFromKeys(&'a Ty),
}

impl BuiltinMember<'_> {
  pub(crate) fn result_template(self) -> Ty {
    match self {
      Self::PythonAttempt => Ty::result(Ty::Never, Ty::PyObject),
      Self::PythonCallback | Self::PythonNamedCallback => Ty::PyObject,
      Self::FloatFromHex => Ty::Float,
      Self::BytesFromHex => Ty::Bytes,
      Self::ArrayFromHex => Ty::ByteArray,
      Self::IntFromBytes => Ty::Int,
      Self::TextMap => Ty::dict(Ty::I32, Ty::Str),
      Self::ByteMap => Ty::Bytes,
      Self::DictFromKeys(template) => template.clone(),
    }
  }

  pub(crate) fn accepts(self, count: usize) -> bool {
    match self {
      Self::PythonAttempt
      | Self::PythonCallback
      | Self::PythonNamedCallback
      | Self::FloatFromHex
      | Self::BytesFromHex
      | Self::ArrayFromHex => count == 1,
      Self::IntFromBytes | Self::TextMap => (1..=3).contains(&count),
      Self::ByteMap => count == 2,
      Self::DictFromKeys(_) => (1..=2).contains(&count),
    }
  }
}

pub(crate) enum MemberAccess {
  Qualified,
  Method,
}

#[derive(Debug)]
struct Associated {
  public: bool,
  receiver: bool,
  declaration: Span,
  ids: Vec<usize>,
}

#[derive(Debug)]
pub struct Environment<'a> {
  pub(crate) scopes: &'a Scopes,
  pub(crate) tiles: &'a BTreeMap<String, crate::tilelang::Kernel>,
  pub types: BTreeMap<String, Ty>,
  /// Declared parameters of named templates, independent of the shape of
  /// their expansions. Omitted built-in scalars are nullary.
  pub type_arity: BTreeMap<String, usize>,
  pub(crate) data_requirements: BTreeMap<String, requirements::Requirements>,
  type_defaults: BTreeMap<String, templates::Defaults>,
  pub structs: BTreeMap<String, Vec<(String, Ty)>>,
  pub(crate) resources: BTreeMap<String, (&'a Ident, &'a Ident)>,
  pub(crate) interfaces: BTreeMap<String, Vec<interfaces::Requirement<'a>>>,
  pub enums: BTreeMap<String, Vec<(String, Vec<Ty>)>>,
  pub(crate) transparent: transparent::TransparentEnums,
  pub constants: BTreeMap<String, Constant>,
  pub public_constants: BTreeSet<&'a str>,
  formats: BTreeMap<&'a str, OnceLock<ParsedFormat>>,
  pub functions: Vec<Signature<'a>>,
  pub by_name: BTreeMap<String, Vec<usize>>,
  pub(crate) python: pyi::Interfaces,
  associated: BTreeMap<String, BTreeMap<String, Associated>>,
  protocols: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>,
  pub(crate) protocol_roles: BTreeSet<&'a str>,
  private_equality: bool,
  method_names: BTreeSet<&'a str>,
  callable_fields: BTreeSet<&'a str>,
  pub entry: Option<usize>,
}

pub(crate) fn unique<'a>(names: impl IntoIterator<Item = &'a Ident>, what: &str) -> Result<()> {
  let mut seen = BTreeMap::new();
  for name in names {
    if let Some(previous) = seen.insert(&name.value, name.span) {
      return Err(
        name
          .span
          .error(format!("duplicate {what} `{}`", name.value))
          .previous(previous),
      );
    }
  }
  Ok(())
}

// Account for siblings as they are built. A type application replaces
// its arguments with the expanded template, which can use them repeatedly.
struct TypeResolver<'a> {
  env: &'a Environment<'a>,
  parameter: &'a dyn Fn(&str) -> Option<usize>,
  size: TypeSize,
  template: bool,
}

impl TypeResolver<'_> {
  fn parts(&mut self, fields: &[Type]) -> Result<Vec<Ty>> {
    fields.iter().map(|t| self.part(t)).collect()
  }

  fn part(&mut self, ty: &Type) -> Result<Ty> {
    Ok(match &ty.value {
      TypeKind::Const(_) => return Err(ty.span.error("a tile size cannot be used as a type")),
      TypeKind::ImplicitPython => Ty::PythonDynamic,
      TypeKind::OmittedResult => Ty::NoneType,
      TypeKind::Capture(_) => return Err(ty.span.error("unexpanded macro type")),
      TypeKind::Named(name, params) => {
        let generic = if ty.span.expansion == 0 {
          (self.parameter)(name)
        } else {
          None
        };
        let (template, slots, defaults) = if let Some(i) = generic {
          (&Ty::Param(i), 0, None)
        } else if let Some(path) = self.env.scopes.python_member_path(name, ty.span) {
          if !params.is_empty()
            && let Some(kind) = Ty::python_iteration_type(&path)
          {
            (&kind(Box::new(Ty::Param(0))), 1, None)
          } else if !params.is_empty() && Ty::is_python_mapping_path(&path) {
            (&Ty::python_mapping(Ty::Param(0), Ty::Param(1)), 2, None)
          } else if !params.is_empty() && Ty::is_python_dict_path(&path) {
            (&Ty::python_dict(Ty::Param(0), Ty::Param(1)), 2, None)
          } else {
            (
              &self
                .env
                .python
                .imported_type(self.env.scopes, ty.span, path),
              0,
              None,
            )
          }
        } else {
          let unknown = || {
            if name == "_" {
              return ty.span.error("`_` needs a whole type argument in an expression or local dictionary annotation")
                .help("Use a concrete type here. Placeholders are allowed in `make::<_, str>(value)` and `let d: dict<_, bool> = ...`.");
            }
            self.env.scopes.suggest_import(
              ty.span.error(format!("unknown type `{name}`")),
              name,
              |key| self.env.types.contains_key(key) || self.env.type_arity.contains_key(key),
            )
          };
          let key = self.env.scopes.key(name, ty.span).ok_or_else(unknown)?;
          let ty = self.env.types.get(key).ok_or_else(unknown)?;
          (
            ty,
            self.env.type_arity.get(key).copied().unwrap_or_default(),
            self.env.type_defaults.get(key),
          )
        };
        if let Some(defaults) = defaults {
          defaults.check(name, params.len(), slots, ty.span)?;
        } else if params.len() != slots {
          return Err(ty.span.error(format!(
            "`{name}` expects {slots} type arguments, found {}",
            params.len()
          )));
        }
        if slots == 0 {
          self.size.include(template, ty.span)?;
          return Ok(template.clone());
        }
        let before = self.size;
        let mut bound = self.parts(params)?.into_iter().enumerate().collect();
        if let Some(defaults) = defaults {
          defaults.fill(&mut bound, slots, &mut self.size, ty.span)?;
        }
        let expanded = crate::types::substitute(template, &bound, ty.span)?
          .ok_or_else(|| ty.span.error("unresolved type arguments"))?;
        self.size = before;
        self.size.include(&expanded, ty.span)?;
        expanded
      }
      TypeKind::Tuple(fields) => Ty::tuple(self.parts(fields)?),
      TypeKind::List(elem) => Ty::list(self.part(elem)?),
      TypeKind::Function(args, ret) => Ty::function(self.parts(args)?, self.part(ret)?),
      TypeKind::Union(members) => {
        let types = self.parts(members)?;
        let parameter = types.iter().position(Ty::has_param);
        let union = Ty::union(types);
        if !self.template
          && !matches!(union.present_members(), Some([_]))
          && let Some(i) = parameter
        {
          return Err(
            members[i]
              .span
              .error("a union member must have a concrete type"),
          );
        }
        union
      }
    })
  }
}

pub(crate) fn builtin_types() -> BTreeMap<String, Ty> {
  BTreeMap::from([
    ("i32".into(), Ty::I32),
    ("bool".into(), Ty::Bool),
    ("str".into(), Ty::Str),
    ("int".into(), Ty::Int),
    ("float".into(), Ty::Float),
    ("complex".into(), Ty::Complex),
    ("bytes".into(), Ty::Bytes),
    ("None".into(), Ty::NoneType),
    ("NoneType".into(), Ty::NoneType),
    ("NoneError".into(), Ty::none_error()),
    ("range".into(), Ty::Range),
    ("bytearray".into(), Ty::ByteArray),
    ("memoryview".into(), Ty::MemoryView),
    ("list".into(), Ty::list(Ty::Param(0))),
    ("dict".into(), Ty::dict(Ty::Param(0), Ty::Param(1))),
    ("set".into(), Ty::set(Ty::Param(0), false)),
    ("frozenset".into(), Ty::set(Ty::Param(0), true)),
    ("Option".into(), Ty::option(Ty::Param(0))),
    ("Result".into(), Ty::result(Ty::Param(0), Ty::Param(1))),
  ])
}

// These prelude types have a qualified identity and can be shadowed by a
// local declaration, including existing aliases and Python-facing exports.
static PRELUDE_TYPES: LazyLock<BTreeMap<&str, (String, Ty)>> = LazyLock::new(|| {
  let mut types = BTreeMap::new();
  types.insert(
    "Outcome",
    (
      EXIT_OUTCOME.to_owned(),
      Ty::Enum(EXIT_OUTCOME.into(), vec![Ty::Param(0)]),
    ),
  );
  for &kind in goo_runtime::ExceptionKind::ALL {
    types.insert(
      kind.name(),
      (format!("std::core::{}", kind.name()), Ty::Exception(kind)),
    );
  }
  types
});

pub(crate) fn prelude_type_key(name: &str) -> Option<&'static str> {
  PRELUDE_TYPES.get(name).map(|(key, _)| key.as_str())
}

pub(crate) fn overload_visibility(item: &Item, first: Span, public: bool) -> Result<()> {
  if item.public == public {
    return Ok(());
  }
  Err(
    item
      .name
      .span
      .error("overloads must agree on visibility")
      .previous(first)
      .help("Use `pub multi fn` for the entire group or remove `pub` from every candidate."),
  )
}

pub fn resolve(module: &Module) -> Result<Environment<'_>> {
  resolve_items(module).map_err(|e| module.trace_macro(e))
}

fn resolve_items(module: &Module) -> Result<Environment<'_>> {
  module.scopes.check_imports(module)?;
  let mut types = builtin_types();
  types.extend(PRELUDE_TYPES.values().cloned());
  if module.scopes.python_imports.is_some() {
    types.insert("$PyObject".into(), Ty::PyObject);
  }
  let mut type_arity = BTreeMap::from([
    ("list".to_owned(), 1),
    ("dict".to_owned(), 2),
    ("set".to_owned(), 1),
    ("frozenset".to_owned(), 1),
    ("Option".to_owned(), 1),
    ("Result".to_owned(), 2),
    (EXIT_OUTCOME.to_owned(), 1),
  ]);
  // A dependency called Point and a local type called Point may each
  // define Point::new. Keep the two namespaces separate. Processing
  // package declarations first makes all variants available to impls.
  let mut groups: BTreeMap<(bool, &str), Vec<&Item>> = BTreeMap::new();
  for item in &module.items {
    let name = &item.name.value;
    let associated = item.implementation().is_some();
    let group = groups.entry((associated, name)).or_default();
    if (!associated && types.contains_key(name))
      || group
        .first()
        .is_some_and(|prev| !item.is_multi() || !prev.is_multi())
    {
      if let Some(first) = group.first()
        && matches!(
          &item.kind,
          ItemKind::Function {
            python_method: true,
            implementation: Some(_),
            ..
          }
        )
      {
        return Err(
          item
            .name
            .span
            .error(format!("duplicate Python method `{name}`"))
            .previous(first.name.span),
        );
      }
      let what = if associated {
        "associated function"
      } else {
        "package name"
      };
      let error = item.name.span.error(format!("duplicate {what} `{name}`"));
      return Err(if let Some(first) = group.first() {
        error
          .previous(first.name.span)
          .help("Choose a different name or mark every overload with `multi fn`.")
      } else {
        error.help("Choose a different name. This type is built into the language.")
      });
    }
    if let Some(first) = group.first() {
      overload_visibility(item, first.name.span, first.public)?;
    }
    if name == "_" {
      return Err(item.name.span.error("a declaration needs a name"));
    }
    group.push(item);
    match &item.kind {
      ItemKind::Alias(params, _) => {
        type_arity.insert(name.clone(), params.names.len());
      }
      ItemKind::PythonView(_) | ItemKind::PythonClass(_) => {
        type_arity.insert(name.clone(), 0);
      }
      ItemKind::Enum { params, .. } => {
        type_arity.insert(name.clone(), params.names.len());
        types.insert(
          name.clone(),
          Ty::Enum(
            module.scopes.type_name(&item.name),
            (0..params.names.len()).map(Ty::Param).collect(),
          ),
        );
      }
      ItemKind::Interface(params, _) => {
        type_arity.insert(name.clone(), params.names.len());
        types.insert(
          name.clone(),
          Ty::Interface(
            module.scopes.type_name(&item.name),
            (0..params.names.len()).map(Ty::Param).collect(),
          ),
        );
      }
      ItemKind::Struct(params, ..) => {
        type_arity.insert(name.clone(), params.names.len());
        types.insert(
          name.clone(),
          Ty::Struct(
            module.scopes.type_name(&item.name),
            (0..params.names.len()).map(Ty::Param).collect(),
          ),
        );
      }
      _ => (),
    }
  }
  let mut env = Environment {
    scopes: &module.scopes,
    tiles: &module.tiles,
    types,
    type_arity,
    data_requirements: BTreeMap::new(),
    type_defaults: BTreeMap::new(),
    resources: BTreeMap::new(),
    structs: BTreeMap::from([("NoneError".into(), vec![("message".into(), Ty::Str)])]),
    interfaces: BTreeMap::new(),
    transparent: Default::default(),
    enums: BTreeMap::from([
      (
        "Option".into(),
        vec![("Some".into(), vec![Ty::Param(0)]), ("None".into(), vec![])],
      ),
      (
        "Result".into(),
        vec![
          ("Ok".into(), vec![Ty::Param(0)]),
          ("Err".into(), vec![Ty::Param(1)]),
        ],
      ),
      (
        EXIT_OUTCOME.into(),
        vec![
          ("Success".into(), vec![]),
          ("Failure".into(), vec![Ty::Param(0)]),
          ("Exception".into(), vec![Ty::EXCEPTION]),
        ],
      ),
    ]),
    constants: BTreeMap::new(),
    public_constants: BTreeSet::new(),
    formats: BTreeMap::new(),
    functions: vec![],
    by_name: BTreeMap::new(),
    associated: BTreeMap::new(),
    protocols: BTreeMap::new(),
    protocol_roles: BTreeSet::new(),
    private_equality: false,
    python: pyi::Interfaces::new(&module.scopes),
    method_names: BTreeSet::new(),
    callable_fields: BTreeSet::new(),
    entry: None,
  };
  env.resolve_templates(groups.values().map(|items| items[0]))?;
  // Resolve variant counts before collecting any parameter bindings.
  // A function may unpack an enum or alias declared in a later module.
  for items in groups.values() {
    let item = items[0];
    let ItemKind::Enum {
      params,
      variants,
      transparent,
    } = &item.kind
    else {
      continue;
    };
    if variants.is_empty() {
      return Err(item.name.span.error("an enum needs at least one variant"));
    }
    unique(variants.iter().map(|(n, _)| n), "variant")?;
    let resolved = variants
      .iter()
      .map(|(n, fields)| {
        let fields = fields
          .iter()
          .map(|t| env.ty(t, &params.names))
          .collect::<Result<_>>()?;
        Ok((n.value.clone(), fields))
      })
      .collect::<Result<Vec<_>>>()?;
    if *transparent {
      env.transparent.define(&item.name, variants, &resolved)?;
    }
    env.enums.insert(item.name.value.clone(), resolved);
  }
  let mut constants = BTreeMap::new();
  for ((associated, name), items) in groups {
    let mut signatures = vec![];
    for &item in &items {
      let root = module.scopes.is_root(item.name.span);
      let original = name.rsplit("::").next().unwrap();
      // A public group is available to source callers even with only
      // one candidate. Only an ordinary free function has a host ABI.
      let exported = match &item.kind {
        ItemKind::Function { multi, .. } => !associated && item.public && !multi,
        ItemKind::Const(..) | ItemKind::PythonClass(_) => item.public,
        _ => false,
      };
      if (exported || matches!(item.kind, ItemKind::Function { test: true, .. }))
        && (matches!(original, "_start" | "memory")
          || goo_runtime::HOST_FUNCTIONS.contains(&original)
          || (original.starts_with("__") && original.ends_with("__")))
      {
        return Err(
          item
            .name
            .span
            .error(format!("reserved host export name `{name}`")),
        );
      }
      match &item.kind {
        ItemKind::Interface(params, methods) => {
          env.define_interface(&item.name, &params.names, methods)?;
        }
        ItemKind::Struct(params, fields, resource) => {
          if let Some((library, release)) = resource {
            env.scopes.native_archive(library)?;
            env.resources.insert(name.into(), (library, release));
          }
          unique(fields.iter().map(|(n, _)| n), "field")?;
          let mut resolved = Vec::with_capacity(fields.len());
          for (n, t) in fields {
            let ty = env.ty(t, &params.names)?;
            // A generic field can become callable after specialization.
            if matches!(ty, Ty::Function(..) | Ty::Param(_)) {
              env.callable_fields.insert(&n.value);
            }
            resolved.push((n.value.clone(), ty));
          }
          env.structs.insert(name.into(), resolved);
        }
        ItemKind::Const(ty, expr) => {
          if root && exported {
            env.public_constants.insert(name);
          }
          let ty = env.ty(ty, &[])?;
          if ty == Ty::Str {
            env.formats.insert(name, OnceLock::new());
          }
          constants.insert(name, (ty, expr));
        }
        ItemKind::Function {
          implementation,
          binding,
          attributes: _,
          tile: _,
          python_defaults,
          python_method,
          test,
          kernel,
          target,
          multi,
          generics,
          bounds,
          requirements,
          params,
          defaults,
          result,
          body,
        } => {
          if let Some(implementation) = implementation
            && !python_method
          {
            env.check_implementation(&item.name, implementation)?;
            if items[0].implementation().unwrap().receiver != implementation.receiver {
              return Err(
                item
                  .name
                  .span
                  .error("overloads must agree on whether they take a receiver")
                  .previous(items[0].name.span),
              );
            }
          }
          if defaults.len() > params.len() {
            return Err(item.name.span.error("more default values than parameters"));
          }
          let bindings = Parameters::Function.bindings(&env, params)?;
          env.check_generics(generics)?;
          let mut resolved_bounds = Vec::with_capacity(bounds.len());
          for (slot, syntax) in bounds {
            let contract = env.ty(syntax, generics)?;
            if !matches!(contract, Ty::Interface(..)) {
              return Err(syntax.span.error(format!(
                "a type parameter bound must be an interface, found {contract}"
              )));
            }
            resolved_bounds.push(InterfaceBound {
              slot: *slot,
              contract,
            });
          }
          let implicit_python_result = matches!(result.value, TypeKind::ImplicitPython);
          let signature = Signature {
            name: &item.name,
            source: item,
            public: root && exported && bounds.is_empty(),
            python_defaults: *python_defaults,
            python_method: *python_method,
            test: root && *test,
            kernel: *kernel,
            target: *target,
            binding: binding.as_ref(),
            protocol: implementation
              .as_ref()
              .and_then(|imp| imp.protocol.as_ref()),
            generics,
            bounds: resolved_bounds,
            requirements: requirements
              .iter()
              .map(|ty| Ok((env.ty(ty, generics)?, ty.span)))
              .collect::<Result<_>>()?,
            inferred: Default::default(),
            params: params
              .iter()
              .map(|(_, ty)| env.ty(ty, generics))
              .collect::<Result<_>>()?,
            patterns: params.iter().map(|(pattern, _)| pattern).collect(),
            bindings,
            defaults,
            result: if implicit_python_result {
              Ty::PyObject
            } else {
              env.ty(result, generics)?
            },
            implicit_python_result,
            body,
          };
          if *python_defaults {
            signature.check_python_defaults()?;
          }
          if *python_method {
            signature.check_python_method()?;
          }
          if let Some(FunctionBinding::Host(host)) = binding {
            let (params, result) = match host {
              Host::Argument => (vec![Ty::I32], Ty::option(Ty::Bytes)),
              Host::Environment => (vec![Ty::Str], Ty::option(Ty::Bytes)),
              Host::ReadFile => (
                vec![Ty::Str, Ty::Int, Ty::I32],
                Ty::result(Ty::Bytes, Ty::I32),
              ),
              Host::WriteFile => (vec![Ty::Str, Ty::Bytes, Ty::Bool], Ty::I32),
            };
            if signature.params != params || signature.result != result {
              return Err(body.span.error(format!(
                "host::{} requires fn({}) -> {result}",
                host.name(),
                crate::types::format_types(&params, ", ")
              )));
            }
          }
          if let Some(imp) = implementation
            && let Some(role) = signature.protocol
          {
            protocols::check(role, imp, *multi, &signature)?;
          }
          if kernel.is_some()
            && (!exported
              || !generics.is_empty()
              || !defaults.is_empty()
              || !(1..=16).contains(&params.len())
              || signature.params.iter().any(|t| *t != Ty::Float)
              || signature.result != Ty::Float)
          {
            return Err(item.name.span.error("invalid kernel signature")
              .help("Use `#[kernel] pub fn name(x: float) -> float { ... }` with one to sixteen float inputs, no overloads, type parameters or defaults."));
          }
          for (slot, (_, syntax)) in params.iter().enumerate().skip(signature.required()) {
            if let Some(ParameterDefault::Using(name)) = signature.default_at(slot)
              && !matches!(signature.params[slot], Ty::Function(..))
            {
              return Err(
                syntax
                  .span
                  .error(format!("`using {}` requires a function type", name.value))
                  .help("Declare a callback such as `using score: (T) => i32`."),
              );
            }
          }
          if *test
            && (item.public
              || *multi
              || original == "main"
              || !params.is_empty()
              || !generics.is_empty()
              || signature.result != Ty::NoneType)
          {
            return Err(
              item
                .name
                .span
                .error("invalid test function")
                .help("Use `#[test] fn name() { ... }` on a private function other than main."),
            );
          }
          if !associated && original == "main" {
            if *multi || !params.is_empty() || !generics.is_empty() {
              return Err(
                item
                  .name
                  .span
                  .error("main must be a single function with no parameters"),
              );
            }
            if root {
              env.entry = Some(env.functions.len());
            }
          }
          signatures.push(signature);
        }
        ItemKind::Macro(..) => return Err(item.name.span.error("unexpanded macro definition")),
        ItemKind::Alias(..)
        | ItemKind::Enum { .. }
        | ItemKind::PythonView(_)
        | ItemKind::PythonClass(_) => (),
      }
    }
    signatures.sort_by(|a, b| a.params.cmp(&b.params));
    for (index, sig) in signatures.iter().enumerate().skip(1) {
      // Concrete duplicates are adjacent. Generic parameter order need
      // not match across declarations, so also compare symbolic patterns.
      let previous = if sig.generics.is_empty() {
        (signatures[index - 1].params == sig.params).then_some(&signatures[index - 1])
      } else {
        signatures[..index]
          .iter()
          .find(|other| covers(&other.params, &sig.params) && covers(&sig.params, &other.params))
      };
      if let Some(previous) = previous {
        let (first, second) = if (previous.name.span.file, previous.name.span.start)
          <= (sig.name.span.file, sig.name.span.start)
        {
          (previous, sig)
        } else {
          (sig, previous)
        };
        return Err(
          second
            .name
            .span
            .error(format!("duplicate overload of `{name}`"))
            .previous(first.name.span),
        );
      }
    }
    if !signatures.is_empty() {
      let ids = (env.functions.len()..env.functions.len() + signatures.len()).collect();
      if !associated {
        env.by_name.insert(name.to_owned(), ids);
      } else if !signatures[0].class_method() {
        // Python class members use late lookup through the receiver.
        // Only ordinary impls participate in static method selection.
        let (owner, member) = name.rsplit_once("::").unwrap();
        let receiver = items[0].implementation().unwrap().receiver;
        if receiver {
          env.method_names.insert(member);
        }
        let group = Associated {
          public: items[0].public,
          receiver,
          declaration: items[0].name.span,
          ids,
        };
        env
          .associated
          .entry(owner.to_owned())
          .or_default()
          .insert(member.to_owned(), group);
      }
      env.functions.extend(signatures);
    }
  }
  pyi::Interfaces::resolve(&mut env, module)?;
  env.collect_protocols()?;
  env.constants = constants::evaluate(constants, &env)?;
  crate::check::infer_signatures(&mut env)?;
  for sig in &env.functions {
    protocols::check_exit_result(sig)?;
  }
  env.infer_data_requirements(module)?;
  env.check_interface_exports()?;
  Ok(env)
}

impl Environment<'_> {
  fn check_implementation(&self, function: &Ident, implementation: &Implementation) -> Result<()> {
    let target = &implementation.target;
    let Some((owner, member)) = function.value.rsplit_once("::") else {
      return Err(
        function
          .span
          .error("expected a qualified associated function name"),
      );
    };
    if self.scopes.ident(target) != Some(owner)
      || matches!(owner, "Option" | "Result" | EXIT_OUTCOME)
      || !(self.structs.contains_key(owner) || self.enums.contains_key(owner))
    {
      return Err(target.span.error(format!(
        "impl target `{}` must be a struct or enum declared in this package",
        target.value
      )));
    }
    let expected = self.type_arity[owner];
    if implementation.slots != expected {
      let noun = if expected == 1 {
        "parameter"
      } else {
        "parameters"
      };
      return Err(target.span.error(format!(
        "impl target `{}` expects {expected} type {noun}, found {}",
        target.value, implementation.slots
      )));
    }
    if self
      .enums
      .get(owner)
      .is_some_and(|variants| variants.iter().any(|(v, _)| v == member))
    {
      return Err(function.span.error(format!(
        "associated function `{member}` conflicts with an enum variant"
      )));
    }
    Ok(())
  }

  pub(crate) fn has_method(&self, name: &Ident) -> bool {
    self.method_names.contains(name.value.as_str())
  }

  pub(crate) fn has_callable_field(&self, name: &Ident) -> bool {
    self.callable_fields.contains(name.value.as_str())
  }

  pub(crate) fn associated(
    &self,
    owner: &str,
    name: &Ident,
    access: MemberAccess,
  ) -> Result<Option<&[usize]>> {
    let member = match access {
      MemberAccess::Method => self
        .protocol_method(owner, &name.value)
        .unwrap_or(&name.value),
      MemberAccess::Qualified => &name.value,
    };
    let Some(group) = self
      .associated
      .get(owner)
      .and_then(|methods| methods.get(member))
    else {
      return Ok(None);
    };
    if matches!(access, MemberAccess::Method) && !group.receiver {
      return Ok(None);
    };
    if !group.public && !self.scopes.same_package(group.declaration, name.span) {
      let role = if group.receiver {
        "method"
      } else {
        "associated function"
      };
      return Err(
        name
          .span
          .error(format!("{role} `{member}` is private"))
          .previous(group.declaration),
      );
    }
    Ok(Some(&group.ids))
  }

  pub(crate) fn lookup_type(&self, name: &Ident) -> Option<&Ty> {
    self.types.get(self.scopes.ident(name)?)
  }

  pub(crate) fn builtin_member(
    &self,
    path: &TypePath,
    member: &Ident,
  ) -> Option<BuiltinMember<'_>> {
    Self::builtin_on(self.lookup_type(&path.name)?, member)
  }

  fn builtin_on<'t>(ty: &'t Ty, member: &Ident) -> Option<BuiltinMember<'t>> {
    match (member.value.as_str(), ty) {
      ("attempt", Ty::PyObject) => Some(BuiltinMember::PythonAttempt),
      ("callback", Ty::PyObject) => Some(BuiltinMember::PythonCallback),
      ("named_callback", Ty::PyObject) => Some(BuiltinMember::PythonNamedCallback),
      ("fromkeys", ty @ Ty::Dict(..)) => Some(BuiltinMember::DictFromKeys(ty)),
      ("fromhex", Ty::Float) => Some(BuiltinMember::FloatFromHex),
      ("fromhex", Ty::Bytes) => Some(BuiltinMember::BytesFromHex),
      ("fromhex", Ty::ByteArray) => Some(BuiltinMember::ArrayFromHex),
      ("from_bytes", Ty::Int) => Some(BuiltinMember::IntFromBytes),
      ("maketrans", Ty::Str) => Some(BuiltinMember::TextMap),
      ("maketrans", Ty::Bytes | Ty::ByteArray) => Some(BuiltinMember::ByteMap),
      _ => None,
    }
  }

  pub(crate) fn type_slots(&self, name: &Ident) -> usize {
    self
      .scopes
      .ident(name)
      .and_then(|key| self.type_arity.get(key))
      .copied()
      .unwrap_or_default()
  }

  pub(crate) fn overloads(&self, name: &Ident) -> Option<&[usize]> {
    self
      .by_name
      .get(self.scopes.ident(name)?)
      .map(Vec::as_slice)
  }

  pub(crate) fn unknown_item(&self, name: &Ident, role: &str) -> Diagnostic {
    let error = name.span.error(format!("unknown {role} `{}`", name.value));
    self.scopes.suggest_import(error, &name.value, |key| {
      matches!(
        (role, self.types.get(key)),
        ("struct", Some(Ty::Struct(..))) | ("enum", Some(Ty::Enum(..)))
      )
    })
  }

  pub(crate) fn unknown_member(&self, owner: &Ident, member: &Ident) -> Diagnostic {
    // The same spelling can represent a missing type (Pass::new)
    // or an unimported file member (shop::cards::rate).
    let has_member = |key: &str| {
      let Some(template) = self.types.get(key) else {
        return false;
      };
      let (Ty::Struct(ty, _) | Ty::Enum(ty, _)) = template else {
        return Self::builtin_on(template, member).is_some();
      };
      self
        .enums
        .get(ty.as_str())
        .is_some_and(|variants| variants.iter().any(|(v, _)| *v == member.value))
        || matches!(
          self.associated(ty.as_str(), member, MemberAccess::Qualified),
          Ok(Some(_))
        )
    };
    // A type can share its path with a nested file. Prefer a
    // matching type member, just as we do for an imported type.
    if let Some(error) = self
      .scopes
      .dependency_error(&owner.value, owner.span, &has_member)
    {
      return error;
    }
    if let Some(error) = self.scopes.dependency_member_error(owner, member, |key| {
      self.by_name.contains_key(key) || self.constants.contains_key(key)
    }) {
      return error;
    }
    let error = owner.span.error(format!("unknown type `{}`", owner.value));
    let error = self.scopes.suggest_import(error, &owner.value, has_member);
    self.suggest_module_function(error, owner, member)
  }

  pub(crate) fn unknown_function(&self, name: &Ident) -> Diagnostic {
    if let Some(error) = self.scopes.macro_as_value(name) {
      return error;
    }
    let error = name
      .span
      .error(format!("unknown function `{}`", name.value));
    self
      .scopes
      .suggest_import(error, &name.value, |key| self.by_name.contains_key(key))
  }

  pub(crate) fn suggest_module_function(
    &self,
    error: Diagnostic,
    owner: &Ident,
    member: &Ident,
  ) -> Diagnostic {
    let path = format!("package::{}::{}", owner.value, member.value);
    if self
      .scopes
      .key(&path, owner.span)
      .is_some_and(|key| self.by_name.contains_key(key))
    {
      return error.help(format!("Use `{path}` to select the module function."));
    }
    error
  }

  pub(crate) fn unknown_constant(
    &self,
    name: &Ident,
    defined: impl Fn(&str) -> bool,
  ) -> Diagnostic {
    self.scopes.suggest_import(
      name
        .span
        .error(format!("unknown constant `{}`", name.value)),
      &name.value,
      defined,
    )
  }

  pub(crate) fn constant(&self, name: &Ident) -> Option<&Constant> {
    self.constants.get(self.scopes.ident(name)?)
  }

  fn check_generics(&self, generics: &[Ident]) -> Result<()> {
    unique(generics, "type parameter")?;
    for g in generics {
      if self
        .scopes
        .ident(g)
        .is_some_and(|key| self.types.contains_key(key) || self.type_arity.contains_key(key))
      {
        return Err(g.span.error(format!(
          "type parameter `{}` shadows a package type",
          g.value
        )));
      }
    }
    Ok(())
  }

  pub fn ty(&self, ty: &Type, generics: &[Ident]) -> Result<Ty> {
    self.resolve_type(
      ty,
      |name| generics.iter().position(|p| p.value == name),
      false,
      generics,
    )
  }

  fn resolve_type(
    &self,
    ty: &Type,
    parameter: impl Fn(&str) -> Option<usize>,
    template: bool,
    names: &[Ident],
  ) -> Result<Ty> {
    let expanded = TypeResolver {
      env: self,
      parameter: &parameter,
      size: TypeSize::default(),
      template,
    }
    .part(ty)?;
    TypeSize::default().include(&expanded, ty.span)?;
    expanded.validate_named(template, ty.span, names)?;
    Ok(expanded)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{Package, Source, parse};

  #[test]
  fn collect_forward_references_in_either_order() {
    let mut pkg = Package::single(
      "
      use types::{Count, Link, b};
      const a: Count = b + 2;
      type X = Count | bool;
      struct Entry { link: Link, data: X }
      multi fn f(x: Count) -> Count { x }
      multi fn f(x: bool) -> bool { x }
      fn main() { f(a); }
    ",
    );
    pkg.sources.push(Source {
      path: "types.goo".into(),
      text: "
      type Count = i32;
      const b: i32 = 20 * 2;
      enum Link { End, Next(main::Entry) }
    "
      .into(),
    });
    for _ in 0..2 {
      let module = pkg.parse().unwrap();
      let env = resolve(&module).unwrap();
      assert_eq!(env.constants["a"], Constant::I32(42));
      assert_eq!(env.types["X"], Ty::Union(vec![Ty::Bool, Ty::I32]));
      assert_eq!(env.by_name["f"], [0, 1]);
      assert_eq!(env.functions[0].params, [Ty::Bool]);
      assert_eq!(env.entry, Some(2));
      pkg.sources.reverse();
    }
  }

  #[test]
  fn reject_ambiguous_names_and_cycles() {
    for (src, expected) in [
      ("type A = B; type B = A;", "alias cycle"),
      ("const x: i32 = y; const y: i32 = x;", "constant cycle"),
      ("const x: i32 = 1 / 0;", "division by zero"),
      ("fn x() {} fn x() {}", "duplicate package"),
      (
        "multi fn x(i: i32) {} multi fn x(j: i32) {}",
        "duplicate overload",
      ),
      ("struct X { n: i32, n: bool }", "duplicate field"),
      ("fn main(x: i32) {}", "no parameters"),
      ("enum E { X(Y) }", "unknown type"),
      ("fn f(x: Unknown) {}", "unknown type"),
    ] {
      let err = resolve(&parse(src).unwrap()).unwrap_err();
      assert!(err.message.contains(expected), "{src}: {err}");
    }
  }

  #[test]
  fn constants_follow_runtime_integer_rules() {
    let module = parse(
      "
      const min: i32 = 2147483647 + 1;
      const rem: i32 = -2147483648 % -1;
      const q: i32 = -7 / 3;
      const skipped: bool = false && 1 / 0 == 1;
    ",
    )
    .unwrap();
    let env = resolve(&module).unwrap();
    assert_eq!(env.constants["min"], Constant::I32(i32::MIN));
    assert_eq!(env.constants["rem"], Constant::I32(0));
    assert_eq!(env.constants["q"], Constant::I32(-2));
    assert_eq!(env.constants["skipped"], Constant::Bool(false));
  }
}
