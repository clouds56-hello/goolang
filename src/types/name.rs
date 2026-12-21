//! A name used for lookup can acquire a file qualifier as a package
//! grows. Keep that spelling separate from a type's position in a union.

use serde::{Serialize, Serializer};
use std::{
  borrow::Cow,
  cmp::Ordering,
  fmt,
  hash::{Hash, Hasher},
  ops::Deref,
  sync::Arc,
};

/// A resolved struct, enum or interface. Use [`Self::as_str`] for its
/// lookup key. Cloning the name shares the declaration's identity.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeName(Arc<Declaration>);

struct Declaration {
  name: Box<str>,
  module: Box<str>,
  qualified: Option<Box<str>>,
}

// Compare the package-qualified declaration name first, then the file
// for namesakes. A lookup spelling can change without changing identity.
impl Declaration {
  fn identity(&self) -> (&str, &str) {
    (&self.name, &self.module)
  }
}

impl PartialEq for Declaration {
  fn eq(&self, other: &Self) -> bool {
    self.identity() == other.identity()
  }
}

impl Eq for Declaration {}

impl PartialOrd for Declaration {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for Declaration {
  fn cmp(&self, other: &Self) -> Ordering {
    self.identity().cmp(&other.identity())
  }
}

impl Hash for Declaration {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.identity().hash(state);
  }
}

impl TypeName {
  pub(crate) fn declared(key: &str, short: Option<&str>, module: &str) -> Self {
    Self(Arc::new(Declaration {
      name: short.unwrap_or(key).into(),
      module: module.into(),
      qualified: short.map(|_| key.into()),
    }))
  }

  /// The lookup key used by the resolver and serialized in the IR.
  pub fn as_str(&self) -> &str {
    self.0.qualified.as_deref().unwrap_or(&self.0.name)
  }

  // The bundled library uses a private prefix to avoid collisions with
  // local dependencies. In source diagnostics show its import path.
  pub(super) fn source_path(&self) -> Cow<'_, str> {
    match self.0.name.strip_prefix("@std::") {
      Some(name) => Cow::Owned(format!("std::{}::{name}", self.0.module)),
      None => Cow::Borrowed(self.as_str()),
    }
  }
}

impl From<&str> for TypeName {
  fn from(name: &str) -> Self {
    Self::declared(name, None, "")
  }
}

impl From<String> for TypeName {
  fn from(name: String) -> Self {
    Self(Arc::new(Declaration {
      name: name.into(),
      module: Box::default(),
      qualified: None,
    }))
  }
}

impl Deref for TypeName {
  type Target = str;

  fn deref(&self) -> &str {
    self.as_str()
  }
}

impl fmt::Display for TypeName {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.as_str())
  }
}

impl fmt::Debug for TypeName {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Debug::fmt(self.as_str(), f)
  }
}

impl Serialize for TypeName {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(self.as_str())
  }
}
