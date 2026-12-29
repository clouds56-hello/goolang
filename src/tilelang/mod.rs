//! Check each explicitly scheduled tile program before linking and
//! replace its group by a single typed tensor call.
//! The embedded Goo adapter builds TileLang PrimFuncs on first use.

mod schedule;
mod target;

use crate::{Diagnostic, Source, Span, syntax::*};
use schedule::{Layout, Schedule};
use serde::Serialize;
use std::{collections::BTreeMap, sync::LazyLock};
pub use target::{Device, Framework, Options};

pub(crate) const CACHE: &str = "$tile_cache";
pub(crate) static RUNTIME: LazyLock<Source> = LazyLock::new(|| Source {
  path: "<tilelang>/runtime.goo".into(),
  text: include_str!("runtime.goo").into(),
});

type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Input {
  Tensor,
  Float,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Signature {
  parameters: Vec<(String, Input)>,
  result: Input,
}

#[derive(Clone, Debug, Serialize)]
pub struct Kernel {
  name: String,
  symbol: String,
  #[serde(flatten)]
  signature: Signature,
  layout: Layout,
  variants: BTreeMap<&'static str, Variant>,
}

#[derive(Clone, Debug, Serialize)]
struct Variant {
  #[serde(skip)]
  span: Span,
  #[serde(flatten)]
  schedule: Schedule,
}

impl Input {
  fn parse(ty: &Type) -> Result<Self> {
    if let TypeKind::Named(name, args) = &ty.value
      && args.is_empty()
    {
      match name.as_str() {
        "Tensor" => return Ok(Self::Tensor),
        "float" => return Ok(Self::Float),
        _ => (),
      }
    }
    Err(
      ty.span
        .error("expected `Tensor` or `float` in a tile kernel"),
    )
  }
}

fn signature(item: &Item) -> Result<Signature> {
  let ItemKind::Function {
    implementation: None,
    binding: None,
    python_defaults: false,
    python_method: false,
    test: false,
    multi: false,
    generics,
    requirements,
    params,
    defaults,
    result,
    ..
  } = &item.kind
  else {
    return Err(
      item
        .name
        .span
        .error("expected an ordinary package function for a tile kernel"),
    );
  };
  if !generics.is_empty() || !requirements.is_empty() || !defaults.is_empty() {
    return Err(
      item
        .name
        .span
        .error("tile kernels do not take generics, requirements or defaults"),
    );
  }
  let mut names = Vec::with_capacity(params.len());
  let mut parameters = Vec::with_capacity(params.len());
  for (pattern, ty) in params {
    let name = binding(pattern)?;
    names.push(name);
    parameters.push((name.value.clone(), Input::parse(ty)?));
  }
  crate::resolve::unique(names, "tile parameter")?;
  if !parameters.iter().any(|(_, ty)| *ty == Input::Tensor) {
    return Err(
      item
        .name
        .span
        .error("a tile kernel needs at least one `Tensor` input"),
    );
  }
  let output = Input::parse(result)?;
  if output != Input::Tensor {
    return Err(result.span.error("a tile kernel returns a `Tensor`"));
  }
  Ok(Signature {
    parameters,
    result: output,
  })
}

fn binding(pattern: &Pattern) -> Result<&Ident> {
  if let PatternKind::Bind(name, false) = &pattern.value
    && name.value != "_"
  {
    return Ok(name);
  }
  Err(
    pattern
      .span
      .error("a tile binding needs a single immutable name"),
  )
}

pub(crate) fn expand(module: &mut Module) -> Result<()> {
  let Some(runtime) = module.scopes.tile_runtime else {
    return Ok(());
  };
  let mut groups = BTreeMap::<String, Vec<Item>>::new();
  for item in module.items.extract_if(.., |item| item.tile().is_some()) {
    groups
      .entry(item.name.value.clone())
      .or_default()
      .push(item);
  }
  for (name, items) in groups {
    let Some(base) = items
      .iter()
      .position(|item| item.tile().unwrap().key() == "default")
    else {
      return Err(
        items[0]
          .name
          .span
          .error(format!("tile kernel `{name}` needs a fallback"))
          .help("Declare one implementation with `#[kernel(tile)]` in the same module."),
      );
    };
    let original = &items[base];
    let signature = signature(original)?;
    let mut layout = None;
    let mut variants = BTreeMap::<&str, Variant>::new();
    for item in &items {
      let options = item.tile().unwrap();
      let key = options.key();
      if let Some(first) = variants.get(key) {
        return Err(
          item
            .name
            .span
            .error(format!("duplicate `{key}` variant of tile kernel `{name}`"))
            .previous(first.span),
        );
      }
      if item.public != original.public || self::signature(item)? != signature {
        return Err(
          item
            .name
            .span
            .error(format!(
              "tile variant `{key}` must match the visibility, parameters and result of `{name}`"
            ))
            .previous(original.name.span),
        );
      }
      let ItemKind::Function { body, .. } = &item.kind else {
        unreachable!()
      };
      let (access, schedule) = Schedule::check(&signature, body, options)?;
      if layout.get_or_insert(access.clone()) != &access {
        return Err(
          item
            .name
            .span
            .error(format!(
              "all variants of `{name}` must agree on tensor input and output shapes"
            ))
            .previous(items[0].name.span),
        );
      }
      variants.insert(
        key,
        Variant {
          span: item.name.span,
          schedule,
        },
      );
    }
    let symbol = format!("goo_tile_{}", crate::native::symbol(&name));
    let kernel = Kernel {
      name: name.clone(),
      symbol,
      signature,
      layout: layout.unwrap(),
      variants,
    };
    let mut host = items.into_iter().nth(base).unwrap();
    host_function(&mut host, &kernel, runtime)?;
    module.items.push(host);
    module.tiles.insert(name, kernel);
  }
  Ok(())
}

// The generated call uses the private adapter's lexical scope for its
// imports. Only the original arguments are looked up in the user's file.
fn host_function(item: &mut Item, plan: &Kernel, runtime: Span) -> Result<()> {
  let ItemKind::Function {
    kernel,
    params,
    result,
    body,
    ..
  } = &mut item.kind
  else {
    unreachable!()
  };
  *kernel = None;
  let tensor = runtime.at(TypeKind::Named("Tensor".into(), vec![]));
  *result = tensor.clone();
  let mut inputs = Vec::new();
  let mut scalars = Vec::new();
  for ((pat, ty), (_, kind)) in params.iter_mut().zip(&plan.signature.parameters) {
    let read = pat.span.at(ExprKind::Var(binding(pat)?.clone()));
    if *kind == Input::Float {
      scalars.push(read);
    } else {
      *ty = tensor.clone();
      inputs.push(read);
    }
  }
  let span = body.span;
  // Qualify even inside the adapter's file. A parameter called
  // `tile_launch` must not capture the generated call.
  let entry = runtime.at(ExprKind::Selector(
    None,
    runtime.at("$tilelang::tile_launch".to_owned()),
  ));
  let spec = serde_json::to_string(plan).expect("checked tile plan");
  let call = ExprKind::Call(
    Box::new(entry),
    vec![
      runtime.at(ExprKind::Var(runtime.at(CACHE.to_owned()))),
      span.at(ExprKind::Str(spec)),
      span.at(ExprKind::List(inputs)),
      span.at(ExprKind::List(scalars)),
    ],
  );
  body.stmts.clear();
  body.tail = Some(Box::new(span.at(call)));
  Ok(())
}

pub fn check_target(program: &crate::ir::Program) -> std::result::Result<(), String> {
  if program.tiles.is_empty() {
    return Err("TileLang requires at least one `#[kernel(tile)]` function".into());
  }
  crate::python::check_target(program)
}

impl Kernel {
  /// A cross-target preview never changes the dispatch of the live module.
  pub fn select(
    &self,
    framework: Framework,
    device: Option<Device>,
  ) -> std::result::Result<serde_json::Value, String> {
    Options {
      framework: Some(framework),
      device,
    }
    .validate()?;
    let framework = framework.name();
    let selected = device
      .map(Device::name)
      .filter(|name| self.variants.contains_key(name))
      .or_else(|| self.variants.contains_key(framework).then_some(framework))
      .unwrap_or("default");
    Ok(serde_json::json!({
      "name": self.name, "symbol": self.symbol, "framework": framework,
      "device": device.map(Device::name), "arch": device.map(Device::arch),
      "selected": selected, "parameters": self.signature.parameters,
      "result": self.signature.result, "layout": self.layout,
      "implementation": self.variants[selected],
    }))
  }
}
