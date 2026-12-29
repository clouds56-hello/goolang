//! Values with a checked, reversible Python representation.

use super::{Ty, TypeName};
use std::{collections::HashSet, mem::discriminant, sync::LazyLock};

static ITERATOR: LazyLock<TypeName> = LazyLock::new(|| "collections.abc.Iterator".into());
static ITERABLE: LazyLock<TypeName> = LazyLock::new(|| "collections.abc.Iterable".into());
static SEQUENCE: LazyLock<TypeName> = LazyLock::new(|| "collections.abc.Sequence".into());
static MAPPING: LazyLock<TypeName> = LazyLock::new(|| "collections.abc.Mapping".into());
static DICT: LazyLock<TypeName> = LazyLock::new(|| "builtins.dict".into());
static LIST: LazyLock<TypeName> = LazyLock::new(|| "builtins.list".into());
static SET: LazyLock<TypeName> = LazyLock::new(|| "builtins.set".into());

impl Ty {
  // Both hosts must be able to reconstruct the Goo value on each read.
  // A checked union gets its internal tag back at the read boundary.
  pub(crate) fn shared_dictionary(&self) -> bool {
    fn field(ty: &Ty) -> bool {
      match ty {
        Ty::Dict(..) => ty.shared_dictionary(),
        Ty::Tuple(fields) => fields.iter().all(field),
        Ty::List(item) => field(item),
        Ty::Union(_) => ty.checked_python_value() && ty.parts().all(field),
        Ty::Set(key, _) => key.scalar().is_some(),
        Ty::ByteArray | Ty::Range | Ty::MemoryView => true,
        _ => ty.python_reference() || ty.scalar().is_some(),
      }
    }
    matches!(self, Ty::Dict(k, v) if k.scalar().is_some() && field(v))
  }

  // An omitted annotation boxes a dictionary directly even when a
  // nullable type wraps it. Other aggregates retain snapshot semantics.
  pub(crate) fn boxes_shared_dictionary(&self) -> bool {
    self.shared_dictionary()
      || matches!(self.present_members(), Some([ty]) if ty.shared_dictionary())
  }

  pub(crate) fn python_mapping(key: Self, value: Self) -> Self {
    Self::PythonMapping(Box::new(key), Box::new(value))
  }

  pub(crate) fn python_dict(key: Self, value: Self) -> Self {
    Self::PythonDict(Box::new(key), Box::new(value))
  }

  pub(crate) fn is_python_dict_path(path: &str) -> bool {
    matches!(path, "dict" | "builtins.dict" | "typing.Dict")
  }

  pub(crate) fn is_python_mapping_path(path: &str) -> bool {
    matches!(path, "collections.abc.Mapping" | "typing.Mapping")
  }

  pub(crate) fn python_iteration_type(path: &str) -> Option<fn(Box<Ty>) -> Self> {
    match path {
      "collections.abc.Iterator" | "typing.Iterator" => Some(Self::PythonIterator),
      "collections.abc.Iterable" | "typing.Iterable" => Some(Self::PythonIterable),
      "list" | "builtins.list" | "typing.List" => Some(Self::PythonList),
      "set" | "builtins.set" | "typing.Set" => Some(Self::PythonSet),
      "collections.abc.Sequence" | "typing.Sequence" => Some(Self::PythonSequence),
      _ => None,
    }
  }

  pub(crate) fn python_item(&self) -> Option<&Self> {
    match self {
      Self::PythonIterator(item)
      | Self::PythonIterable(item)
      | Self::PythonMapping(item, _)
      | Self::PythonList(item)
      | Self::PythonSet(item)
      | Self::PythonDict(item, _)
      | Self::PythonSequence(item) => Some(item),
      _ => None,
    }
  }

  // Python can consume an iterable or mapping even when it is nested
  // in another argument, such as a list of batches.
  pub(crate) fn has_collection_input(&self) -> bool {
    match self {
      Self::PythonIterable(_)
      | Self::PythonMapping(..)
      | Self::PythonSequence(_)
      | Self::PythonList(_)
      | Self::PythonSet(_)
      | Self::PythonDict(..) => true,
      Self::List(_) | Self::Tuple(_) | Self::Dict(..) | Self::Union(_) => {
        self.parts().any(Self::has_collection_input)
      }
      _ => false,
    }
  }

  pub(crate) fn valid_python_item(&self) -> bool {
    self.live_python_read() && self.checked_python_value()
  }

  // Both integer widths cross into Python as int. A default that is
  // returned unchanged crosses the same boundary in the other direction.
  pub(crate) fn with_python_default(&self, default: Self) -> Self {
    let mut arms = match default {
      Self::Union(arms) => arms,
      value => vec![value],
    };
    for arm in &mut arms {
      if *arm == Self::I32 {
        *arm = Self::Int;
      }
    }
    arms.push(self.clone());
    Self::union(arms)
  }

  pub(crate) fn python_class(&self) -> Option<&TypeName> {
    match self {
      Self::PythonClass(class) | Self::PythonView { class, .. } => Some(class),
      Self::PythonSubclass { binding, .. } => Some(binding),
      Self::PythonIterator(_) => Some(&ITERATOR),
      Self::PythonIterable(_) => Some(&ITERABLE),
      Self::PythonSequence(_) => Some(&SEQUENCE),
      Self::PythonMapping(..) => Some(&MAPPING),
      Self::PythonList(_) => Some(&LIST),
      Self::PythonSet(_) => Some(&SET),
      Self::PythonTypedDict(_) | Self::PythonDict(..) => Some(&DICT),
      _ => None,
    }
  }

  pub(crate) fn python_declaration(&self) -> Option<&TypeName> {
    match self {
      Self::PythonView { name, .. } | Self::PythonSubclass { name, .. } => Some(name),
      _ => None,
    }
  }

  pub(crate) fn is_python(&self) -> bool {
    matches!(self, Self::PyObject) || self.python_class().is_some()
  }

  // An exception is a portable Goo type. When a Python host is present,
  // the boundary passes its original object in either direction.
  pub(crate) fn python_reference(&self) -> bool {
    matches!(self, Self::Exception(_)) || self.is_python()
  }

  pub(crate) fn is_python_dict(&self) -> bool {
    self.python_class() == Some(&*DICT)
  }

  /// The type seen after a direct call has supplied the argument.
  pub(crate) fn into_parameter_value(self) -> Self {
    match self {
      Self::PythonDynamic => Self::PyObject,
      ty => ty,
    }
  }

  /// Higher-order calls receive already-checked values. A written
  /// PyObject input needs no boxing when the callback omitted its type.
  pub(crate) fn callback_inputs(
    params: &[Self],
    inputs: &[impl std::borrow::Borrow<Self>],
  ) -> bool {
    params.len() == inputs.len()
      && params.iter().zip(inputs).all(|(param, input)| {
        let input = input.borrow();
        param == input || (*param == Self::PythonDynamic && *input == Self::PyObject)
      })
  }

  // Dropping a view preserves the Python reference. The reverse needs
  // a checked boundary, because more than one view can use the class.
  pub(crate) fn widens_python_to(&self, target: &Self) -> bool {
    match target {
      Self::PyObject => self.python_class().is_some(),
      Self::Function(inputs, result) => matches!(self, Self::Function(params, output)
        if output == result && Self::callback_inputs(params, inputs)),
      Self::PythonClass(base) => {
        self.python_class() == Some(base) && self != target
          || matches!(self, Self::PythonSubclass { base: parent, .. } if parent == base)
      }
      Self::PythonSequence(item) => matches!(self, Self::PythonList(t) if t == item),
      Self::PythonMapping(k, v) => matches!(self, Self::PythonDict(a, b) if k == a && v == b),
      Self::PythonIterable(item) => self != target && self.python_item() == Some(item),
      _ => false,
    }
  }

  // Python parameters accept declared subclasses. For TypedDict the
  // relationship is between declarations, never their runtime dicts.
  pub(crate) fn python_subclass_of(
    &self,
    target: &Self,
    accepts: impl Fn(&str, &str) -> bool,
  ) -> bool {
    match (self, target) {
      (Self::PythonTypedDict(a), Self::PythonTypedDict(b)) => a != b && accepts(a, b),
      (_, Self::PythonClass(b)) => self.python_class().is_some_and(|a| a != b && accepts(a, b)),
      _ => false,
    }
  }

  // A transparent enum may be nested in a nullable or another named
  // enum. Test each Python type once and reconstruct the path of tags
  // that leads to it. Ordinary source unions are already flat.
  pub(crate) fn python_choices(members: &[Ty]) -> Vec<(Vec<usize>, &Ty)> {
    fn collect<'a>(types: &'a [Ty], path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a Ty)>) {
      for (tag, member) in types.iter().enumerate() {
        path.push(tag);
        if let Ty::Union(inner) = member {
          collect(inner, path, out);
        } else {
          out.push((path.clone(), member));
        }
        path.pop();
      }
    }
    let mut choices = Vec::new();
    collect(members, &mut Vec::new(), &mut choices);
    choices
  }

  pub(crate) fn checked_python_value(&self) -> bool {
    match self {
      Self::List(_) | Self::Tuple(_) => self.parts().all(Self::checked_python_value),
      Self::Dict(key, value) => **key == Self::Str && value.checked_python_value(),
      Self::ByteArray => true,
      Self::PythonIterator(item)
      | Self::PythonIterable(item)
      | Self::PythonSequence(item)
      | Self::PythonList(item)
      | Self::PythonSet(item) => item.valid_python_item(),
      Self::PythonMapping(key, value) | Self::PythonDict(key, value) => {
        key.valid_python_item() && value.valid_python_item()
      }
      ty if ty.python_reference() => true,
      Self::Union(members) => {
        if members.iter().any(|ty| matches!(ty, Self::Union(_))) {
          // Keep duplicates for the ambiguity check below.
          let leaves = Self::python_choices(members)
            .into_iter()
            .map(|(_, t)| t.clone())
            .collect();
          return Self::Union(leaves).checked_python_value();
        }
        // A live dict reference and an ordinary dictionary snapshot can
        // both be the very same Python dict. Keys are never inspected.
        if members
          .iter()
          .any(|ty| ty.is_python_dict() || matches!(ty, Self::PythonMapping(..)))
          && members.iter().any(|ty| matches!(ty, Self::Dict(..)))
        {
          return false;
        }
        if members.iter().any(|ty| ty.python_class() == Some(&*LIST))
          && members.iter().any(|ty| matches!(ty, Self::List(_)))
        {
          return false;
        }
        // Do not select a whole-container conversion for a live
        // sequence. Exact scalar arms such as str and bytes still
        // take priority over the Python class check.
        if members
          .iter()
          .any(|ty| matches!(ty, Self::PythonSequence(_)))
          && members
            .iter()
            .any(|ty| matches!(ty, Self::List(_) | Self::Tuple(_) | Self::ByteArray))
        {
          return false;
        }
        // Two list types cannot be told apart on an empty list. Only
        // class arms have a separate discriminator for each path.
        let mut kinds = HashSet::new();
        let mut classes = HashSet::new();
        let mut exceptions = HashSet::new();
        members.iter().all(|ty| {
          if let Some(class) = ty.python_class() {
            return ty.checked_python_value() && classes.insert(class);
          }
          match ty {
            // An arbitrary object can overlap every other kind. The
            // singleton is the one arm we can remove by identity.
            Self::PyObject => self.present_members() == Some(&[Self::PyObject][..]),
            Self::Exception(kind) => exceptions.insert(kind),
            Self::I32 => kinds.insert(discriminant(&Self::Int)),
            _ => ty.checked_python_value() && kinds.insert(discriminant(ty)),
          }
        })
      }
      _ => self.scalar().is_some(),
    }
  }

  /// Values that can be returned to Python by both hosted backends.
  pub(crate) fn python_output(&self) -> bool {
    match self {
      Self::List(_) | Self::Tuple(_) | Self::Dict(..) | Self::Set(..) => {
        self.parts().all(Self::python_output)
      }
      Self::ByteArray | Self::Range | Self::MemoryView => true,
      Self::Union(_) => self.checked_python_value(),
      _ => self.python_reference() || self.scalar().is_some(),
    }
  }

  pub(crate) fn is_none_error(&self) -> bool {
    matches!(self, Self::Struct(name, _) if name.as_str() == "NoneError")
  }

  // Attribute and item reads keep mutable objects live. A converted
  // list, dictionary or byte array would silently lose later writes.
  pub(crate) fn live_python_read(&self) -> bool {
    match self {
      ty if ty.python_reference() => true,
      Self::Tuple(items) | Self::Union(items) => items.iter().all(Self::live_python_read),
      _ => self.scalar().is_some(),
    }
  }

  // Bytecode uses Python values internally for most argument types.
  // Only unions need a change of representation on the way out.
  pub(crate) fn has_python_union(&self) -> bool {
    match self {
      // Public bytecode functions may also expose ordinary Goo values
      // such as tuples containing closures. Their nullable form only
      // needs an identity check, even without a checked Python binding.
      Self::Union(_) => matches!(self.present_members(), Some([_])) || self.checked_python_value(),
      Self::List(_) | Self::Tuple(_) | Self::Dict(..) => self.parts().any(Self::has_python_union),
      _ => false,
    }
  }
}
