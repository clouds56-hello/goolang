//! Device-side types and intrinsic calls held by an IR program's tile plans.
//! Extents describe logical data before any backend padding or layout choice.
use serde::Serialize;
use std::fmt::{self, Display};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum Extent {
  Fixed(u32),
  Dim(String),
}

impl Display for Extent {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Fixed(n) => n.fmt(f),
      Self::Dim(name) => f.write_str(name),
    }
  }
}

pub(crate) fn extents(shape: &[Extent]) -> String {
  shape
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>()
    .join(", ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Space {
  Input,
  Output,
  Shared,
  Fragment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Element {
  /// Storage type supplied by the tensor arguments at specialization.
  Dtype,
  F32,
}

impl Display for Element {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(match self {
      Self::Dtype => "dtype",
      Self::F32 => "f32",
    })
  }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Buffer {
  pub name: String,
  pub element: Element,
  pub shape: Vec<Extent>,
  pub space: Space,
}

impl Buffer {
  pub fn ty(&self) -> String {
    format!(
      "Buffer<{}, [{}], {:?}>",
      self.element,
      extents(&self.shape),
      self.space
    )
  }
}

/// Operands use stable names in the launch's buffer table. Global copies
/// retain their origins. A missing index denotes an entire physical axis.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct AxisCount {
  pub index: String,
  pub axis: String,
  pub step: u32,
}

/// A grouped read partitions one grid dimension into equal sets. It
/// cannot appear on a destination, where every writer must be unique.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Origin {
  Block(AxisCount),
  Group {
    index: String,
    axis: String,
    groups: String,
  },
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Region {
  pub name: String,
  pub offsets: Vec<Option<Origin>>,
}

impl Region {
  pub fn whole(name: &str) -> Self {
    Self {
      name: name.into(),
      offsets: Vec::new(),
    }
  }
}

impl Display for Region {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.name)?;
    if !self.offsets.is_empty() {
      let offsets = self
        .offsets
        .iter()
        .map(|offset| match offset {
          None => "..".to_owned(),
          Some(Origin::Block(axis)) if axis.step == 1 => axis.index.clone(),
          Some(Origin::Block(axis)) => format!("{} * {}", axis.index, axis.step),
          Some(Origin::Group { index, groups, .. }) => format!("tile::group({index}, {groups})"),
        })
        .collect::<Vec<_>>();
      write!(f, "[{}]", offsets.join(", "))?;
    }
    Ok(())
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
  Read,
  Write,
  ReadWrite,
}

impl Display for Access {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(match self {
      Self::Read => "read",
      Self::Write => "write",
      Self::ReadWrite => "read/write",
    })
  }
}

/// Effects on an authored expression, in operand order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Effect {
  pub buffer: String,
  pub access: Access,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Operand {
  #[serde(flatten)]
  pub region: Region,
  pub access: Access,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Call {
  pub intrinsic: &'static str,
  pub args: Vec<Operand>,
}

impl Call {
  pub fn effects(&self) -> impl Iterator<Item = Effect> + '_ {
    self.args.iter().map(|a| Effect {
      buffer: a.region.name.clone(),
      access: a.access,
    })
  }
}
