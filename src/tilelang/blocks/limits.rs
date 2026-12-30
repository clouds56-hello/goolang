//! Check the launcher's existing indexing limits without building a PrimFunc.
//! Tensor sizes are logical. Scratch sizes include any CUDA padding.
use super::*;

#[derive(Default)]
pub(super) struct ScratchSize(u32);

impl ScratchSize {
  pub(super) fn add(
    &mut self,
    buffer: &Buffer,
    dimension: impl Fn(&str) -> u32,
  ) -> std::result::Result<(), String> {
    let count = buffer.shape.iter().try_fold(1u32, |n, extent| {
      n.checked_mul(match extent {
        Extent::Fixed(size) => *size,
        Extent::Dim(axis) => dimension(axis),
      })
    });
    self.0 = count
      .and_then(|n| self.0.checked_add(n))
      .filter(|&n| n <= i32::MAX as u32)
      .ok_or_else(|| {
        format!(
          "scratch size exceeds the 32-bit index range at `{}`",
          buffer.name
        )
      })?;
    Ok(())
  }
}

impl Schedule {
  pub(in crate::tilelang) fn check_limits(
    &self,
    framework: Framework,
    dims: &BTreeMap<&str, u32>,
  ) -> std::result::Result<(), String> {
    let cuda = framework == Framework::Cuda;
    if cuda {
      if let Some(issue) = &self.cuda_issue {
        return Err(issue.clone());
      }
      for axis in self.grid.iter().skip(1) {
        let axis = &axis.partition;
        let blocks = dims[axis.axis.as_str()].div_ceil(axis.step);
        if blocks > 65535 {
          return Err(format!(
            "CUDA grid y and z dimensions cannot exceed 65535 blocks, found {blocks} for `{}`",
            axis.axis
          ));
        }
      }
    }

    // Mirror block_extents in block_launch.goo. Each input axis has
    // already been checked to fit in a positive signed 32-bit integer.
    let dimension = |axis: &str| {
      let size = dims[axis];
      match self.alignment.get(axis) {
        Some(rule) if cuda && rule.power_of_two => size.max(rule.multiple).next_power_of_two(),
        Some(rule) if cuda => size.div_ceil(rule.multiple) * rule.multiple,
        _ => size,
      }
    };
    let mut total = ScratchSize::default();
    for buffer in &self.buffers {
      if matches!(buffer.space, Space::Shared | Space::Fragment) {
        total.add(buffer, dimension)?;
      }
    }
    Ok(())
  }
}
