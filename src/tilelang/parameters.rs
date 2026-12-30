//! Each schedule is checked with concrete sizes. The original syntax stays
//! in the compiler for explicit specializations and never enters the JSON.
use super::*;
use crate::Spanned;
use std::{collections::BTreeSet, sync::Arc};

pub(super) type Constants = BTreeMap<String, u32>;
// Absence uses the declaration. A present None is an explicit `_`.
pub(super) type Overrides = BTreeMap<String, Option<u32>>;
const MAX_SCHEDULES: usize = 32;

#[derive(Clone, Debug, Default)]
pub struct Declaration {
  pub(crate) options: Options,
  pub(crate) parameters: Vec<(Ident, Option<u32>)>,
  pub(crate) candidates: Vec<Spanned<Vec<u32>>>,
}

impl Declaration {
  // A complete default tuple comes first. Otherwise every choice must
  // be listed, including the one used on backends without profiling.
  fn validate_choices(&self) -> Result<Option<Vec<u32>>> {
    if self.candidates.is_empty()
      && let Some((missing, _)) = self.parameters.iter().find(|(_, size)| size.is_none())
    {
      return Err(
        missing
          .span
          .error(format!(
            "tile constant `{}` needs a default or a `tune` list",
            missing.value
          ))
          .help(
            "Give the size a default or list complete schedules in `#[kernel(tile, tune: [...])]`.",
          ),
      );
    }
    let default: Option<Vec<_>> = self.parameters.iter().map(|(_, size)| *size).collect();
    let mut seen = BTreeSet::new();
    if let Some(values) = default.as_deref() {
      seen.insert(values);
    }
    for args in &self.candidates {
      if self.parameters.is_empty() {
        return Err(args.span.error("`tune` requires tile constant parameters"));
      }
      if args.value.len() != self.parameters.len() {
        return Err(args.span.error(format!(
          "expected {} tile sizes in declaration order, found {}",
          self.parameters.len(),
          args.value.len()
        )));
      }
      if !seen.insert(args.value.as_slice()) {
        let error = args.span.error("duplicate tuning schedule");
        return Err(if default.as_ref() == Some(&args.value) {
          error.help("The default schedule is already included.")
        } else {
          error
        });
      }
      if seen.len() > MAX_SCHEDULES {
        return Err(args.span.error(format!(
          "tuning allows at most {MAX_SCHEDULES} schedules including any default"
        )));
      }
    }
    Ok(default)
  }

  fn bindings(&self, overrides: &Overrides) -> Constants {
    self
      .parameters
      .iter()
      .filter_map(|(name, default)| {
        let size = overrides.get(&name.value).unwrap_or(default);
        size.map(|n| (name.value.clone(), n))
      })
      .collect()
  }
}

// Keep the expanded source for HIR and the choices for callers that reopen
// defaults with `_`. Neither the AST nor unused choices enter the payload.
#[derive(Debug)]
struct Template {
  item: Item,
  facts: Facts,
  choices: Vec<Configuration>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Variant {
  #[serde(skip)]
  pub span: Span,
  #[serde(skip)]
  template: Arc<Template>,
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
  ) -> Result<(Layout, Self, Facts)> {
    let ItemKind::Function { body, .. } = &item.kind else {
      unreachable!()
    };
    let options = item.tile().unwrap().options;
    let launch = Launch::parse(body, options, &constants)?;
    let (layout, schedule, facts) = if launch.tiled() {
      let cuda = options.device.is_some() || options.framework.or(target) == Some(Framework::Cuda);
      let (layout, program, facts) = blocks::Schedule::check(signature, &launch, cuda)?;
      (Layout::Blocks(layout), Schedule::Blocks(program), facts)
    } else {
      if signature.result == Output::Pair {
        return Err(body.span.error("a pair of outputs requires a tiled grid"));
      }
      let (layout, program, facts) = schedule::Schedule::check(signature, &launch)?;
      (Layout::Rows(layout), Schedule::Rows(program), facts)
    };
    Ok((
      layout,
      Self {
        constants,
        schedule,
      },
      facts,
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
    let (access, config, _) = Self::check(item, signature, constants, target).map_err(|err| {
      let mut diagnostic = span
        .error(format!(
          "invalid schedule for `{}`: {}",
          item.name.value, err.message
        ))
        .previous(err.span);
      diagnostic.help = err.help;
      diagnostic
    })?;
    if &access != layout {
      return Err(span.error("a tile specialization must preserve tensor input and output shapes"));
    }
    Ok(config)
  }
}

impl Variant {
  pub(super) fn schedules(&self) -> impl Iterator<Item = (&Constants, &Schedule)> {
    std::iter::once(&self.base)
      .chain(&self.candidates)
      .map(|config| (&config.constants, &config.schedule))
  }

  pub fn check(item: Item, signature: &Signature) -> Result<(Layout, Self)> {
    let declaration = item.tile().unwrap();
    let names = &signature.const_parameters;
    let default = declaration.validate_choices()?;
    let mut tuples = declaration.candidates.iter();
    let first = default
      .as_deref()
      .unwrap_or_else(|| &tuples.next().expect("validated tuning choices").value);
    // Check all choices, including those reached only through an explicit `_`.
    let target = (!declaration.candidates.is_empty()).then_some(Framework::Cuda);
    let bind = |values: &[u32]| names.iter().cloned().zip(values.iter().copied()).collect();
    let (layout, base, facts) = Configuration::check(&item, signature, bind(first), target)?;
    let span = item.name.span;
    if names.is_empty() {
      return Ok((
        layout,
        Self {
          span,
          template: Arc::new(Template {
            item,
            facts,
            choices: vec![],
          }),
          base,
          candidates: vec![],
        },
      ));
    }
    let mut choices = vec![base];
    for args in tuples {
      choices.push(Configuration::alternative(
        &item,
        signature,
        &layout,
        bind(&args.value),
        args.span,
        target,
      )?);
    }
    let defaults = declaration.bindings(&Overrides::new());
    let template = Arc::new(Template {
      item,
      facts,
      choices,
    });
    Ok((layout, Self::matching(&template, &defaults, span)?))
  }

  fn matching(template: &Arc<Template>, bindings: &Constants, span: Span) -> Result<Self> {
    let mut matches = template.choices.iter().filter(|config| {
      bindings
        .iter()
        .all(|(name, n)| config.constants[name] == *n)
    });
    let Some(base) = matches.next() else {
      let name = &template.item.name.value;
      let pinned = bindings
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
      return Err(
        span
          .error(format!("no tuning schedule for `{name}` matches {pinned}"))
          .help("Provide a matching tuple or specify all remaining tile sizes."),
      );
    };
    Ok(Self {
      span: template.item.name.span,
      template: Arc::clone(template),
      base: base.clone(),
      candidates: matches.cloned().collect(),
    })
  }

  pub(super) fn defaults(&self) -> BTreeMap<&str, Option<u32>> {
    self
      .declaration()
      .parameters
      .iter()
      .map(|(name, default)| (name.value.as_str(), *default))
      .collect()
  }

  fn declaration(&self) -> &Declaration {
    self.template.item.tile().unwrap()
  }

  pub(super) fn specialize(
    &self,
    signature: &Signature,
    layout: &Layout,
    values: &Overrides,
    span: Span,
    target: Option<Framework>,
  ) -> Result<Self> {
    let template = &self.template;
    let constants = self.declaration().bindings(values);
    if constants.len() < signature.const_parameters.len() {
      return Self::matching(template, &constants, span);
    }
    let base = match template
      .choices
      .iter()
      .find(|config| target.is_none() && config.constants == constants)
    {
      Some(config) => config.clone(),
      None => {
        Configuration::alternative(&template.item, signature, layout, constants, span, target)?
      }
    };
    Ok(Self {
      span: self.span,
      template: Arc::clone(template),
      base,
      candidates: vec![],
    })
  }
}

impl Kernel {
  pub(crate) fn sources(&self) -> impl Iterator<Item = (&'static str, &Item, &Facts)> {
    self
      .variants
      .iter()
      .map(|(&target, v)| (target, &v.template.item, &v.template.facts))
  }

  fn with_arguments(&self, values: &Overrides, span: Span) -> Result<Self> {
    let mut variants = BTreeMap::new();
    for (key, variant) in &self.variants {
      variants.insert(
        *key,
        variant.specialize(&self.signature, &self.layout, values, span, None)?,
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

  pub(crate) fn arguments(&self, args: &[Type]) -> Result<Box<[Option<u32>]>> {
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
      sizes.push(match &arg.value {
        TypeKind::Const(size) => Some(*size),
        TypeKind::Named(name, args) if name == "_" && args.is_empty() => None,
        _ => {
          return Err(arg.span.error(format!(
            "expected a positive `i32` tile size literal or `_` for `{name}`"
          )));
        }
      });
    }
    // A size equal to the declared default (or `_` with no default)
    // binds exactly as omission does, provided every target agrees.
    while let Some(&size) = sizes.last() {
      let last = sizes.len() - 1;
      if self
        .variants
        .values()
        .any(|v| v.declaration().parameters[last].1 != size)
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
    values: &[Option<u32>],
    span: Span,
  ) -> Result<(String, Self, Block)> {
    let constants = self
      .signature
      .const_parameters
      .iter()
      .cloned()
      .zip(values.iter().copied())
      .collect();
    let plan = self.with_arguments(&constants, span)?;
    let ItemKind::Function { params, body, .. } = &source.kind else {
      unreachable!()
    };
    let args = values
      .iter()
      .map(|v| v.map_or_else(|| "_".to_owned(), |n| n.to_string()))
      .collect::<Vec<_>>()
      .join(", ");
    let key = format!("{}::<{args}>", self.name);
    let host = host_body(params, &plan, &key, runtime, body.span)?;
    Ok((key, plan, host))
  }

  /// A preview can pin any named subset, even when earlier parameters
  /// have different defaults on two devices.
  pub fn select_with_constants(
    &self,
    framework: Framework,
    device: Option<Device>,
    constants: &[String],
  ) -> std::result::Result<Selection<'_>, String> {
    if constants.is_empty() {
      return self.select(framework, device);
    }
    let mut values = Overrides::new();
    for arg in constants {
      let (name, size) = arg.split_once('=').ok_or("expected --const NAME=SIZE")?;
      if !self.signature.const_parameters.iter().any(|n| n == name) {
        return Err(format!("unknown tile constant `{name}`"));
      }
      let n = if size == "_" {
        None
      } else {
        Some(
          size
            .parse::<i32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("expected a positive `i32` size for `{name}` or `_`"))?
            as u32,
        )
      };
      if values.insert(name.to_owned(), n).is_some() {
        return Err(format!("duplicate tile constant `{name}`"));
      }
    }
    self.preview(framework, device, &values)
  }
}
