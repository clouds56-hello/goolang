//! Values with a checked, reversible Python representation.

use super::{Ty, TypeName};
use std::{collections::HashSet, mem::discriminant};

impl Ty {
  pub(crate) fn python_class(&self) -> Option<&TypeName> {
    match self {
      Self::PythonClass(class) | Self::PythonView { class, .. } => Some(class),
      _ => None,
    }
  }

  pub(crate) fn python_view(&self) -> Option<&TypeName> {
    match self {
      Self::PythonView { name, .. } => Some(name),
      _ => None,
    }
  }

  pub(crate) fn is_python(&self) -> bool {
    matches!(self, Self::PyObject) || self.python_class().is_some()
  }

  // Dropping a view preserves the Python reference. The reverse needs
  // a checked boundary, because more than one view can use the class.
  pub(crate) fn widens_python_to(&self, target: &Self) -> bool {
    match target {
      Self::PyObject => self.python_class().is_some(),
      Self::PythonClass(base) => matches!(self, Self::PythonView { class, .. } if class == base),
      _ => false,
    }
  }

  pub(crate) fn checked_python_value(&self) -> bool {
    match self {
      Self::List(_) | Self::Tuple(_) => self.parts().all(Self::checked_python_value),
      Self::Dict(key, value) => **key == Self::Str && value.checked_python_value(),
      Self::ByteArray => true,
      ty if ty.is_python() => true,
      Self::Union(members) => {
        // Two list types cannot be told apart on an empty list. Only
        // class arms have a separate discriminator for each path.
        let mut kinds = HashSet::new();
        let mut classes = HashSet::new();
        members.iter().all(|ty| match ty {
          Self::PythonClass(class) | Self::PythonView { class, .. } => classes.insert(class),
          Self::PyObject => false,
          Self::I32 => kinds.insert(discriminant(&Self::Int)),
          _ => ty.checked_python_value() && kinds.insert(discriminant(ty)),
        })
      }
      _ => self.scalar().is_some(),
    }
  }

  // An attribute read must keep mutable objects live. A converted
  // list, dictionary or byte array would silently lose later writes.
  pub(crate) fn live_python_attribute(&self) -> bool {
    match self {
      ty if ty.is_python() => true,
      Self::Tuple(items) | Self::Union(items) => items.iter().all(Self::live_python_attribute),
      _ => self.scalar().is_some(),
    }
  }

  // Bytecode uses Python values internally for most argument types.
  // Only unions need a change of representation on the way out.
  pub(crate) fn has_python_union(&self) -> bool {
    match self {
      Self::Union(_) => self.checked_python_value(),
      Self::List(_) | Self::Tuple(_) | Self::Dict(..) => self.parts().any(Self::has_python_union),
      _ => false,
    }
  }
}
