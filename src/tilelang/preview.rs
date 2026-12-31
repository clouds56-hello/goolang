//! Shape and flag bindings for inspecting the same plan without tensors.
use super::*;
use std::{borrow::Cow, collections::BTreeSet, fmt::Write};

pub(super) fn threads(framework: Framework, count: u16) -> String {
  match framework {
    Framework::Cuda => format!("  threads {count}"),
    Framework::Cpu | Framework::Cann => String::new(),
  }
}

impl Call {
  pub(super) fn listing(&self, options: &str) -> String {
    let operands = self
      .args
      .iter()
      .map(|a| format!("{} {}", a.access, a.region))
      .collect::<Vec<_>>()
      .join(", ");
    format!("call {}({operands}{options})", self.intrinsic)
  }
}

pub struct Selection<'a> {
  kernel: &'a Kernel,
  framework: Framework,
  device: Option<Device>,
  selected: &'static str,
  implementation: Cow<'a, Variant>,
}

impl Selection<'_> {
  pub fn source(&self) -> Span {
    self.implementation.span
  }

  fn base_plan(&self) -> serde_json::Value {
    let kernel = self.kernel;
    serde_json::json!({
      "name": kernel.name, "symbol": kernel.symbol, "framework": self.framework.name(),
      "device": self.device.map(Device::name), "arch": self.device.map(Device::arch),
      "selected": self.selected, "parameters": kernel.signature.parameters,
      "const_parameters": kernel.signature.const_parameters,
      "const_defaults": kernel.variants[self.selected].defaults(),
      "result": kernel.signature.result, "layout": kernel.layout,
      "implementation": self.implementation,
    })
  }

  /// Symbolic Goo device instructions in execution order. Keep every
  /// candidate visible. Only a live launch can choose a timing winner.
  pub fn listing(&self) -> String {
    let kernel = self.kernel;
    let params = kernel
      .signature
      .parameters
      .iter()
      .map(|(name, ty)| {
        let ty = match ty {
          Input::Tensor => "Tensor",
          Input::Float => "float",
          Input::Bool => "bool",
        };
        format!("{name}: {ty}")
      })
      .collect::<Vec<_>>()
      .join(", ");
    let result = match kernel.signature.result {
      Output::Tensor => "Tensor",
      Output::Pair => "(Tensor, Tensor)",
    };
    let target = self.device.map_or(self.framework.name(), Device::name);
    let mut out = format!(
      "kernel @{}({params}) -> {result}\n  target {target}  variant {}\n",
      kernel.name, self.selected
    );
    let choices = self.implementation.schedules().count();
    for (i, (constants, schedule)) in self.implementation.schedules().enumerate() {
      if choices > 1 {
        writeln!(out, "\n  candidate {} of {choices}", i + 1).unwrap();
      }
      if !constants.is_empty() {
        let sizes = kernel
          .signature
          .const_parameters
          .iter()
          .map(|name| format!("{name} = {}", constants[name]))
          .collect::<Vec<_>>()
          .join(", ");
        writeln!(out, "  const {sizes}").unwrap();
      }
      match (&kernel.layout, schedule) {
        (Layout::Rows(_), Schedule::Rows(rows)) => {
          rows.listing(&mut out, &kernel.signature, self.framework)
        }
        (Layout::Blocks(layout), Schedule::Blocks(blocks)) => {
          blocks.listing(&mut out, self.framework, layout)
        }
        _ => unreachable!("schedule matches its checked layout"),
      }
    }
    out.pop();
    out
  }
}

impl Kernel {
  pub(super) fn preview(
    &self,
    target: Framework,
    device: Option<Device>,
    constants: &Overrides,
  ) -> std::result::Result<Selection<'_>, String> {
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
    let variant = &self.variants[selected];
    let implementation = if constants.is_empty() {
      Cow::Borrowed(variant)
    } else {
      Cow::Owned(
        variant
          .specialize(
            &self.signature,
            &self.layout,
            constants,
            Span::default(),
            Some(target),
          )
          .map_err(|e| e.message)?,
      )
    };
    Ok(Selection {
      kernel: self,
      framework: target,
      device,
      selected,
      implementation,
    })
  }
}

impl Selection<'_> {
  /// Validate the selected candidates against concrete preview sizes.
  /// Both inspector front ends use this path before displaying a launch.
  pub fn plan(
    &self,
    rows: Option<u32>,
    width: Option<u32>,
    dimensions: &[String],
    flags: &[String],
  ) -> std::result::Result<serde_json::Value, String> {
    let mut plan = self.base_plan();
    let Layout::Blocks(layout) = &self.kernel.layout else {
      if !dimensions.is_empty() || !flags.is_empty() {
        return Err("use --rows and --width for a last-axis kernel".into());
      }
      let (rows, width) = (rows.unwrap_or(1), width.unwrap_or(1024));
      if u64::from(rows) * u64::from(width) > i32::MAX as u64 {
        return Err("tile input exceeds the 32-bit index range".into());
      }
      plan["rows"] = rows.into();
      plan["width"] = width.into();
      return Ok(plan);
    };
    if rows.is_some() || width.is_some() {
      return Err("use --dim NAME=SIZE to set a block kernel's physical dimensions".into());
    }
    let mut dims = BTreeMap::new();
    for tensor in &layout.tensors {
      for (index, name) in tensor.axes.iter().enumerate() {
        dims
          .entry(name.as_str())
          .or_insert(if index + 2 < tensor.axes.len() { 1 } else { 64 });
      }
    }
    let mut seen = BTreeSet::new();
    for value in dimensions {
      let (name, size) = value.split_once('=').ok_or("expected --dim NAME=SIZE")?;
      let slot = dims
        .get_mut(name)
        .ok_or_else(|| format!("unknown tile dimension `{name}`"))?;
      if !seen.insert(name) {
        return Err(format!("duplicate tile dimension `{name}`"));
      }
      *slot = size
        .parse::<u32>()
        .ok()
        .filter(|v| *v != 0)
        .ok_or_else(|| format!("expected a positive size for `{name}`"))?;
    }
    for (axis, groups) in &layout.groups {
      let size = dims[axis.as_str()];
      let count = dims[groups.as_str()];
      if !size.is_multiple_of(count) {
        return Err(format!(
          "tile dimension {axis} ({size}) must be divisible by {groups} ({count})"
        ));
      }
    }
    for tensor in layout.tensors.iter().chain(&layout.outputs) {
      let size = tensor
        .axes
        .iter()
        .try_fold(1u32, |n, d| n.checked_mul(dims[d.as_str()]));
      if size.is_none_or(|n| n > i32::MAX as u32) {
        return Err("tile shape exceeds the 32-bit index range".into());
      }
    }
    for (index, (_, schedule)) in self.implementation.schedules().enumerate() {
      let Schedule::Blocks(block) = schedule else {
        unreachable!("schedule matches its checked layout")
      };
      block.check_limits(self.framework, &dims).map_err(|error| {
        if self.implementation.schedules().count() > 1 {
          format!("candidate {}: {error}", index + 1)
        } else {
          error
        }
      })?;
    }
    let names: Vec<_> = self
      .kernel
      .signature
      .parameters
      .iter()
      .filter_map(|(name, ty)| (*ty == Input::Bool).then_some(name))
      .collect();
    let mut values = vec![false; names.len()];
    for flag in flags {
      let i = names
        .iter()
        .position(|name| *name == flag)
        .ok_or_else(|| format!("unknown boolean tile parameter `{flag}`"))?;
      if values[i] {
        return Err(format!("duplicate tile flag `{flag}`"));
      }
      values[i] = true;
    }
    plan["dimensions"] = serde_json::json!(dims);
    plan["flags"] = serde_json::json!(values);
    Ok(plan)
  }
}
