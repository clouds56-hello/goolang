//! Shape and flag bindings for inspecting the same plan without tensors.
use super::*;
use std::collections::BTreeSet;

impl Kernel {
  pub fn specialize_preview(
    &self,
    plan: &mut serde_json::Value,
    rows: Option<u32>,
    width: Option<u32>,
    dimensions: &[String],
    flags: &[String],
  ) -> std::result::Result<(), String> {
    let Layout::Blocks(layout) = &self.layout else {
      if !dimensions.is_empty() || !flags.is_empty() {
        return Err("use --rows and --width for a last-axis kernel".into());
      }
      let (rows, width) = (rows.unwrap_or(1), width.unwrap_or(1024));
      if u64::from(rows) * u64::from(width) > i32::MAX as u64 {
        return Err("tile input exceeds the 32-bit index range".into());
      }
      plan["rows"] = rows.into();
      plan["width"] = width.into();
      return Ok(());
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
    for tensor in layout.tensors.iter().chain(&layout.outputs) {
      let size = tensor
        .axes
        .iter()
        .try_fold(1u32, |n, d| n.checked_mul(dims[d.as_str()]));
      if size.is_none_or(|n| n > i32::MAX as u32) {
        return Err("tile shape exceeds the 32-bit index range".into());
      }
    }
    let names: Vec<_> = self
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
    Ok(())
  }
}
