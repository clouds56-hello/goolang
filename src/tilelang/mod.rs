//! Check each explicitly scheduled tile program before linking and
//! replace its group by a single typed tensor call.
//! The embedded Goo adapter builds TileLang PrimFuncs on first use.

mod blocks;
mod launch;
mod parameters;
mod preview;
mod schedule;
mod target;

use crate::{Diagnostic, Source, Span, syntax::*};
use launch::{Launch, intrinsic, plain};
pub use parameters::Declaration;
use parameters::{Constants, Overrides, Variant};
use serde::Serialize;
use std::{collections::BTreeMap, sync::LazyLock};
pub use target::{Device, Framework, Options};

pub const RUNTIME_SOURCE: &str = concat!(
  include_str!("runtime.goo"),
  "\n",
  include_str!("blocks.goo"),
  "\n",
  include_str!("block_launch.goo")
);
pub(crate) const CACHE: &str = "$tile_cache";
pub(crate) static RUNTIME: LazyLock<Source> = LazyLock::new(|| Source {
  path: "<tilelang>/runtime.goo".into(),
  text: RUNTIME_SOURCE.into(),
});

type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Input {
  Tensor,
  Float,
  Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Output {
  Tensor,
  Pair,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Layout {
  Rows(schedule::Layout),
  Blocks(blocks::Layout),
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
enum Schedule {
  Rows(schedule::Schedule),
  Blocks(blocks::Schedule),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Signature {
  #[serde(skip_serializing_if = "Vec::is_empty")]
  const_parameters: Vec<String>,
  parameters: Vec<(String, Input)>,
  result: Output,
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

impl Input {
  fn parse(ty: &Type) -> Result<Self> {
    if let TypeKind::Named(name, args) = &ty.value
      && args.is_empty()
    {
      match name.as_str() {
        "Tensor" => return Ok(Self::Tensor),
        "float" => return Ok(Self::Float),
        "bool" => return Ok(Self::Bool),
        _ => (),
      }
    }
    Err(
      ty.span
        .error("expected `Tensor`, `float` or `bool` in a tile kernel"),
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
        .error("tile kernels do not take generics, requirements or value defaults")
        .help("Declare tile sizes with `const SIZE: i32 = 32`."),
    );
  }
  let mut names = Vec::with_capacity(params.len());
  let mut const_parameters = Vec::new();
  for (name, _) in &item.tile().unwrap().parameters {
    if name.value == "_" {
      return Err(name.span.error("a tile constant needs a name"));
    }
    names.push(name);
    const_parameters.push(name.value.clone());
  }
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
  let is_tensor = |ty| Input::parse(ty).ok() == Some(Input::Tensor);
  let output = match &result.value {
    TypeKind::Tuple(parts) if parts.len() == 2 && parts.iter().all(is_tensor) => Output::Pair,
    _ if is_tensor(result) => Output::Tensor,
    _ => {
      return Err(
        result
          .span
          .error("a tile kernel returns a `Tensor` or a pair of tensors"),
      );
    }
  };
  Ok(Signature {
    const_parameters,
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
      .position(|item| item.tile().unwrap().options.key() == "default")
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
      let key = item.tile().unwrap().options.key();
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
      let (access, variant) = Variant::check(item, &signature)?;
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
      variants.insert(key, variant);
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
    tile,
    params,
    result,
    body,
    ..
  } = &mut item.kind
  else {
    unreachable!()
  };
  *kernel = None;
  *tile = None;
  let tensor = runtime.at(TypeKind::Named("Tensor".into(), vec![]));
  *result = match plan.signature.result {
    Output::Tensor => tensor.clone(),
    Output::Pair => runtime.at(TypeKind::Tuple(vec![tensor.clone(), tensor.clone()])),
  };
  for ((_, ty), (_, kind)) in params.iter_mut().zip(&plan.signature.parameters) {
    if *kind == Input::Tensor {
      *ty = tensor.clone();
    }
  }
  *body = host_body(params, plan, runtime, body.span)?;
  Ok(())
}

fn host_body(
  params: &[(Pattern, Type)],
  plan: &Kernel,
  runtime: Span,
  span: Span,
) -> Result<Block> {
  let mut flags = Vec::new();
  let mut inputs = Vec::new();
  let mut scalars = Vec::new();
  for ((pat, _), (_, kind)) in params.iter().zip(&plan.signature.parameters) {
    let read = pat.span.at(ExprKind::Var(binding(pat)?.clone()));
    if *kind == Input::Bool {
      flags.push(read);
    } else if *kind == Input::Float {
      scalars.push(read);
    } else {
      inputs.push(read);
    }
  }
  // Qualify even inside the adapter's file. A parameter called
  // `tile_launch` must not capture the generated call.
  let adapter = match (&plan.layout, plan.signature.result) {
    (Layout::Rows(_), _) => "tile_launch",
    (_, Output::Tensor) => "block_launch",
    (_, Output::Pair) => "block_pair",
  };
  let entry = runtime.at(ExprKind::Selector(
    None,
    runtime.at(format!("$tilelang::{adapter}")),
  ));
  let spec = serde_json::to_string(plan).expect("checked tile plan");
  let mut args = vec![
    runtime.at(ExprKind::Var(runtime.at(CACHE.to_owned()))),
    span.at(ExprKind::Str(spec)),
    span.at(ExprKind::List(inputs)),
    span.at(ExprKind::List(scalars)),
  ];
  if matches!(plan.layout, Layout::Blocks(_)) {
    args.push(span.at(ExprKind::List(flags)));
  }
  let call = ExprKind::Call(Box::new(entry), args);
  Ok(Block {
    span,
    stmts: Vec::new(),
    tail: Some(Box::new(span.at(call))),
  })
}

impl Kernel {
  /// Location of a kernel implementation, keyed by the preview's `selected` field.
  pub fn variant_span(&self, selected: &str) -> Option<Span> {
    self.variants.get(selected).map(|variant| variant.span)
  }

  /// A cross-target preview never changes the dispatch of the live module.
  pub fn select(
    &self,
    framework: Framework,
    device: Option<Device>,
  ) -> std::result::Result<serde_json::Value, String> {
    self.preview(framework, device, &Overrides::new())
  }

  fn preview(
    &self,
    target: Framework,
    device: Option<Device>,
    constants: &Overrides,
  ) -> std::result::Result<serde_json::Value, String> {
    Options {
      framework: Some(target),
      device,
    }
    .validate()?;
    let framework = target.name();
    let selected = device
      .map(Device::name)
      .filter(|name| self.variants.contains_key(name))
      .or_else(|| self.variants.contains_key(framework).then_some(framework))
      .unwrap_or("default");
    let specialized;
    let mut implementation = &self.variants[selected];
    if !constants.is_empty() {
      specialized = implementation
        .specialize(
          &self.signature,
          &self.layout,
          constants,
          Span::default(),
          Some(target),
        )
        .map_err(|e| e.message)?;
      implementation = &specialized;
    }
    Ok(serde_json::json!({
      "name": self.name, "symbol": self.symbol, "framework": framework,
      "device": device.map(Device::name), "arch": device.map(Device::arch),
      "selected": selected, "parameters": self.signature.parameters,
      "const_parameters": self.signature.const_parameters,
      "const_defaults": self.variants[selected].defaults(),
      "result": self.signature.result, "layout": self.layout,
      "implementation": implementation,
    }))
  }
}
