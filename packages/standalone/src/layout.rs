//! Layout operations use element strides. The only views are produced by
//! indexing, slicing, permutation and splitting or merging adjacent axes.
use crate::{
  Array, DType, Error, Result,
  array::{offset, strides},
};
use std::cmp::Reverse;

impl Array {
  pub fn new_axis(&self, axis: usize) -> Result<Self> {
    if axis > self.ndim() {
      return Err(Error::Index);
    }
    let mut view = self.clone();
    view.shape.insert(axis, 1);
    crate::array::size(&view.shape)?;
    view.strides.insert(axis, 0);
    Ok(view)
  }

  pub fn byte_strides(&self) -> Result<Vec<isize>> {
    self
      .strides
      .iter()
      .map(|s| {
        s.checked_mul(self.dtype.itemsize() as isize)
          .ok_or(Error::Overflow)
      })
      .collect()
  }

  pub fn permute(&self, order: &[i32]) -> Result<Self> {
    if order.len() != self.ndim() {
      return Err(Error::Value("axes must be a permutation of the dimensions"));
    }
    let mut seen = vec![false; order.len()];
    let mut view = self.clone();
    for (i, &axis) in order.iter().enumerate() {
      let j = crate::array::index(self.ndim(), axis)?;
      if std::mem::replace(&mut seen[j], true) {
        return Err(Error::Value("repeated axis"));
      }
      view.shape[i] = self.shape[j];
      view.strides[i] = self.strides[j];
    }
    Ok(view)
  }

  fn memory_axes(&self) -> Vec<i32> {
    let mut axes: Vec<_> = (0..self.ndim() as i32).collect();
    axes.sort_by_key(|&i| Reverse(self.strides[i as usize].unsigned_abs()));
    axes
  }

  pub(crate) fn memory_order(&self) -> Self {
    self.permute(&self.memory_axes()).unwrap()
  }

  // Preserve the relative order of axes, even for a non-contiguous
  // transpose. A negative stride preserves the logical order of values.
  pub(crate) fn copy_layout(&self, dtype: DType) -> Result<Self> {
    let axes = self.memory_axes();
    let view = self.permute(&axes)?;
    let mut out = view.materialize(view.shape.clone(), false, dtype)?;
    let layout = out.strides.clone();
    for (i, &axis) in axes.iter().enumerate() {
      let j = axis as usize;
      out.shape[j] = self.shape[j];
      out.strides[j] = layout[i];
    }
    Ok(out)
  }

  // Consume old axes from the fastest-varying end. A new dimension may
  // span an old boundary only when both sides have the same linear step.
  pub(crate) fn reshape_strides(&self, shape: &[usize], fortran: bool) -> Option<Vec<isize>> {
    if self.contiguous(fortran) {
      return Some(strides(shape, fortran));
    }
    let at = |i: usize, rank: usize| if fortran { i } else { rank - 1 - i };
    let mut axes = (0..self.ndim())
      .map(|i| at(i, self.ndim()))
      .filter(|&i| self.shape[i] > 1)
      .map(|i| (self.shape[i], self.strides[i]));
    let (mut left, mut step) = axes.next()?;
    let mut result = vec![0; shape.len()];
    for k in 0..shape.len() {
      let i = at(k, shape.len());
      let n = shape[i];
      if n > 1 && left == 1 {
        (left, step) = axes.next()?;
      }
      while !left.is_multiple_of(n) {
        let (width, stride) = axes.next()?;
        if stride != step.checked_mul(left as isize)? {
          return None;
        }
        left *= width;
      }
      result[i] = step;
      left /= n;
      step = step.checked_mul(n as isize)?;
    }
    Some(result)
  }

  // Each slower axis spans whole faster axes without overlap. In
  // memory order, flipping negative strides gives sorted locations
  // even for two differently strided, interleaved views.
  fn locations(&self) -> Locations {
    let mut view = self.memory_order();
    for (&n, s) in view.shape.iter().zip(&mut view.strides) {
      if *s < 0 && n > 1 {
        view.offset += (n as isize - 1) * *s;
        *s = -*s;
      }
    }
    let bytes = self.dtype.itemsize();
    let base = self.data.read().unwrap().dense().address();
    let at = |i| base + bytes * offset(i, &view.shape, &view.strides, view.offset);
    Locations {
      first: at(0),
      last: at(self.size() - 1),
      base,
      bytes,
      view,
    }
  }

  pub fn shares_memory(&self, other: &Self) -> bool {
    if self.size() == 0 || other.size() == 0 || self.dtype != other.dtype {
      return false;
    }
    if !self.shares_storage(other) && (self.writable() || other.writable()) {
      return false;
    }
    let a = self.locations();
    let b = other.locations();
    if a.first > b.last || b.first > a.last {
      return false;
    }
    if a.first == b.first
      || a.last == b.last
      || (a.view.contiguous(false) && b.view.contiguous(false))
    {
      return true;
    }
    let mut left = a.addresses().peekable();
    let mut right = b.addresses().peekable();
    while let (Some(x), Some(y)) = (left.peek(), right.peek()) {
      match x.cmp(y) {
        std::cmp::Ordering::Less => {
          left.next();
        }
        std::cmp::Ordering::Greater => {
          right.next();
        }
        std::cmp::Ordering::Equal => return true,
      }
    }
    false
  }
}

struct Locations {
  first: usize,
  last: usize,
  base: usize,
  bytes: usize,
  view: Array,
}

impl Locations {
  fn addresses(&self) -> impl Iterator<Item = usize> + '_ {
    let a = &self.view;
    (0..a.size()).map(|i| self.base + self.bytes * offset(i, &a.shape, &a.strides, a.offset))
  }
}
