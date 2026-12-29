//! Each schedule is checked with concrete sizes. The original syntax stays
//! in the compiler for explicit specializations and never enters the JSON.
use super::*;
use crate::Spanned;
use std::{collections::BTreeSet, sync::Arc};

pub(super) type Constants = BTreeMap<String, u32>;
const MAX_SCHEDULES: usize = 32;

#[derive(Clone, Debug, Default)]
pub struct Declaration {
  pub(crate) options: Options,
  pub(crate) parameters: Vec<(Ident, u32)>,
  pub(crate) candidates: Vec<Spanned<Vec<u32>>>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Variant {
  #[serde(skip)]
  pub span: Span,
  #[serde(skip)]
  template: Option<Arc<Item>>,
  #[serde(flatten)]
  base: Configuration,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  candidates: Vec<Configuration>,
}

#[derive(Clone, Debug, Serialize)]
struct Configuration {
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  constants: Constants,
  #[serde(flatten)]
  schedule: Schedule,
}

impl Configuration {
  fn check(
    item: &Item,
    signature: &Signature,
    constants: Constants,
    target: Option<Framework>,
  ) -> Result<(Layout, Self)> {
    let ItemKind::Function { body, .. } = &item.kind else {
      unreachable!()
    };
    let options = item.tile().unwrap().options;
    let launch = Launch::parse(body, options, &constants)?;
    let (layout, schedule) = if launch.tiled() {
      let cuda = options.device.is_some() || options.framework.or(target) == Some(Framework::Cuda);
      let (layout, program) = blocks::Schedule::check(signature, &launch, cuda)?;
      (Layout::Blocks(layout), Schedule::Blocks(program))
    } else {
      if signature.result == Output::Pair {
        return Err(body.span.error("a pair of outputs requires a tiled grid"));
      }
      let (layout, program) = schedule::Schedule::check(signature, &launch)?;
      (Layout::Rows(layout), Schedule::Rows(program))
    };
    Ok((
      layout,
      Self {
        constants,
        schedule,
      },
    ))
  }

  fn alternative(
    item: &Item,
    signature: &Signature,
    layout: &Layout,
    constants: Constants,
    span: Span,
    target: Option<Framework>,
  ) -> Result<Self> {
    let (access, config) = Self::check(item, signature, constants, target).map_err(|err| {
      span
        .error(format!(
          "invalid schedule for `{}`: {}",
          item.name.value, err.message
        ))
        .previous(err.span)
    })?;
    if &access != layout {
      return Err(span.error("a tile specialization must preserve tensor input and output shapes"));
    }
    Ok(config)
  }
}

impl Variant {
  pub fn check(item: &Item, signature: &Signature) -> Result<(Layout, Self)> {
    let declaration = item.tile().unwrap();
    let names = &signature.const_parameters;
    let defaults: Vec<_> = declaration.parameters.iter().map(|(_, n)| *n).collect();
    let bind = |values: &[u32]| names.iter().cloned().zip(values.iter().copied()).collect();
    // The CUDA comparison includes the base schedule. A fixed generic
    // fallback can still be used exclusively on a CPU or NPU.
    let target = (!declaration.candidates.is_empty()).then_some(Framework::Cuda);
    let (layout, base) = Configuration::check(item, signature, bind(&defaults), target)?;
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::from([defaults.as_slice()]);
    for args in &declaration.candidates {
      if names.is_empty() {
        return Err(args.span.error("`tune` requires tile constant parameters"));
      }
      if args.value.len() != names.len() {
        return Err(args.span.error(format!(
          "expected {} tile sizes in declaration order, found {}",
          names.len(),
          args.value.len()
        )));
      }
      if !seen.insert(&args.value) {
        return Err(
          args
            .span
            .error("duplicate tuning schedule")
            .help("The default schedule is already included."),
        );
      }
      if seen.len() > MAX_SCHEDULES {
        return Err(args.span.error(format!(
          "tuning allows at most {MAX_SCHEDULES} schedules including the default"
        )));
      }
      candidates.push(Configuration::alternative(
        item,
        signature,
        &layout,
        bind(&args.value),
        args.span,
        target,
      )?);
    }
    Ok((
      layout,
      Self {
        span: item.name.span,
        template: (!names.is_empty()).then(|| Arc::new(item.clone())),
        base,
        candidates,
      },
    ))
  }

  pub(super) fn fixed(
    &self,
    signature: &Signature,
    layout: &Layout,
    values: &Constants,
    span: Span,
    target: Option<Framework>,
  ) -> Result<Self> {
    let mut constants = self.base.constants.clone();
    constants.extend(values.clone());
    let base = match std::iter::once(&self.base)
      .chain(&self.candidates)
      .find(|config| target.is_none() && config.constants == constants)
    {
      Some(config) => config.clone(),
      None => Configuration::alternative(
        self.template.as_ref().expect("parameterized kernel"),
        signature,
        layout,
        constants,
        span,
        target,
      )?,
    };
    Ok(Self {
      span: self.span,
      template: None,
      base,
      candidates: vec![],
    })
  }
}

impl Kernel {
  fn fixed(&self, values: &Constants, span: Span) -> Result<Self> {
    let mut variants = BTreeMap::new();
    for (key, variant) in &self.variants {
      variants.insert(
        *key,
        variant.fixed(&self.signature, &self.layout, values, span, None)?,
      );
    }
    Ok(Self {
      name: self.name.clone(),
      symbol: self.symbol.clone(),
      signature: self.signature.clone(),
      layout: self.layout.clone(),
      variants,
    })
  }

  pub(crate) fn arguments(&self, args: &[Type]) -> Result<Box<[u32]>> {
    let names = &self.signature.const_parameters;
    if names.is_empty() {
      return Err(args[0].span.error(format!(
        "tile kernel `{}` has no constant parameters",
        self.name
      )));
    }
    if args.len() > names.len() {
      return Err(args[names.len()].span.error(format!(
        "`{}` takes at most {} tile sizes, found {}",
        self.name,
        names.len(),
        args.len()
      )));
    }
    let mut sizes = Vec::with_capacity(args.len());
    for (arg, name) in args.iter().zip(names) {
      let TypeKind::Const(size) = arg.value else {
        return Err(arg.span.error(format!(
          "expected a positive `i32` tile size literal for `{name}`"
        )));
      };
      sizes.push(size);
    }
    // Share the adapter for equivalent prefixes. Keep one argument even
    // when all sizes are defaults, since an explicit call disables tuning.
    while sizes.len() > 1 {
      let last = sizes.len() - 1;
      if self
        .variants
        .values()
        .any(|v| v.base.constants[&names[last]] != sizes[last])
      {
        break;
      }
      sizes.pop();
    }
    Ok(sizes.into_boxed_slice())
  }

  pub(crate) fn specialize(
    &self,
    source: &Item,
    runtime: Span,
    values: &[u32],
    span: Span,
  ) -> Result<Block> {
    let constants = self
      .signature
      .const_parameters
      .iter()
      .cloned()
      .zip(values.iter().copied())
      .collect();
    let plan = self.fixed(&constants, span)?;
    let ItemKind::Function { params, body, .. } = &source.kind else {
      unreachable!()
    };
    host_body(params, &plan, runtime, body.span)
  }

  /// A preview can pin any named subset, even when earlier parameters
  /// have different defaults on two devices.
  pub fn select_with_constants(
    &self,
    framework: Framework,
    device: Option<Device>,
    constants: &[String],
  ) -> std::result::Result<serde_json::Value, String> {
    if constants.is_empty() {
      return self.select(framework, device);
    }
    let mut values = Constants::new();
    for arg in constants {
      let (name, size) = arg.split_once('=').ok_or("expected --const NAME=SIZE")?;
      if !self.signature.const_parameters.iter().any(|n| n == name) {
        return Err(format!("unknown tile constant `{name}`"));
      }
      let n = size
        .parse::<i32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("expected a positive `i32` size for `{name}`"))?;
      if values.insert(name.to_owned(), n as u32).is_some() {
        return Err(format!("duplicate tile constant `{name}`"));
      }
    }
    self.preview(framework, device, &values)
  }
}
