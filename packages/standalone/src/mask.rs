//! Boolean operations and indexing share the same strided storage as numbers.
//! The mask addresses leading dimensions. Each true bit selects a trailing block.
use crate::{
  Array, DType, Error, Number, Result,
  array::{offset, size},
};
use std::cmp::Ordering::{Equal, Greater, Less};

#[derive(Clone, Copy, Debug)]
pub enum Compare {
  Eq,
  Ne,
  Gt,
  Ge,
  Lt,
  Le,
  And,
  Or,
  Xor,
}

impl Compare {
  pub(crate) fn test(self, a: Number, b: Number) -> bool {
    let order = match (a, b) {
      (Number::Float(_), _) | (_, Number::Float(_)) => a.float().partial_cmp(&b.float()),
      _ => Some(a.int().cmp(&b.int())),
    };
    match self {
      Self::Eq => order == Some(Equal),
      Self::Ne => order != Some(Equal),
      Self::Gt => order == Some(Greater),
      Self::Ge => matches!(order, Some(Greater | Equal)),
      Self::Lt => order == Some(Less),
      Self::Le => matches!(order, Some(Less | Equal)),
      Self::And => a.truth() && b.truth(),
      Self::Or => a.truth() || b.truth(),
      Self::Xor => a.truth() != b.truth(),
    }
  }
}

struct Selection {
  shape: Vec<usize>,
  active: Vec<bool>,
  width: usize,
}

impl Selection {
  fn indices(&self) -> impl Iterator<Item = usize> + '_ {
    self
      .active
      .iter()
      .enumerate()
      .filter(|&(_, &keep)| keep)
      .flat_map(|(i, _)| i * self.width..(i + 1) * self.width)
  }
}

impl Array {
  fn selection(&self, mask: &Self) -> Result<Selection> {
    if mask.dtype != DType::Bool {
      return Err(Error::Type("expected a boolean mask"));
    }
    if mask.ndim() > self.ndim()
      || mask
        .shape
        .iter()
        .zip(&self.shape)
        .any(|(&m, &n)| m != n && m != 0)
    {
      return Err(Error::Index);
    }
    let buf = mask.data.read().map_err(|_| Error::Internal)?;
    // A mask can itself be the assignment destination. Freeze one byte
    // per flag before the write, independent of the number of matches.
    let active: Vec<_> = mask.values(buf.dense()).map(Number::truth).collect();
    let mut shape = vec![active.iter().filter(|&&keep| keep).count()];
    shape.extend_from_slice(&self.shape[mask.ndim()..]);
    size(&shape)?;
    let width = size(&shape[1..])?;
    Ok(Selection {
      shape,
      active,
      width,
    })
  }

  pub fn masked(&self, mask: &Self) -> Result<Self> {
    let selected = self.selection(mask)?;
    let buf = self.data.read().map_err(|_| Error::Internal)?;
    let data = buf.dense();
    let values = selected
      .indices()
      .map(|i| data.get(offset(i, &self.shape, &self.strides, self.offset)));
    Self::from_numbers(selected.shape.clone(), self.dtype, values)
  }

  pub fn assign_masked(&self, mask: &Self, values: &Self) -> Result<()> {
    let selected = self.selection(mask)?;
    self.assign_at(&selected.shape, selected.indices(), values)
  }

  pub fn fill_masked(&self, mask: &Self, value: Number) -> Result<()> {
    self.dtype.validate(value)?;
    let selected = self.selection(mask)?;
    let mut data = self.data.write().map_err(|_| Error::Internal)?;
    for i in selected.indices() {
      data.set(offset(i, &self.shape, &self.strides, self.offset), value)?;
    }
    Ok(())
  }
}
