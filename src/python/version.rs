//! Supported binary ABIs. Selection is explicit so cross-compilation never
//! depends on finding or executing a Python installation on the build host.

use std::{ffi::OsString, str::FromStr};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Version {
  Py312,
  Py313,
  #[default]
  Py314,
}

impl Version {
  /// CPython minor version for binary tags and header checks.
  pub fn minor(self) -> u8 {
    match self {
      Self::Py312 => 12,
      Self::Py313 => 13,
      Self::Py314 => 14,
    }
  }

  pub fn interpreter(self) -> OsString {
    std::env::var_os("GOO_PYTHON").unwrap_or_else(|| match self {
      Self::Py312 => "python3.12".into(),
      Self::Py313 => "python3.13".into(),
      Self::Py314 => "python3".into(),
    })
  }

  pub(super) fn magic(self) -> u32 {
    match self {
      Self::Py312 => 3531,
      Self::Py313 => 3571,
      Self::Py314 => 3627,
    }
  }
}

impl FromStr for Version {
  type Err = String;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      "3.12" => Ok(Self::Py312),
      "3.13" => Ok(Self::Py313),
      "3.14" => Ok(Self::Py314),
      _ => Err("supported CPython versions are 3.12, 3.13, and 3.14".into()),
    }
  }
}
