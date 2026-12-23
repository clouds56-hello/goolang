//! Recoverable exceptions shared by Goo's targets. Only the kind crosses
//! the scalar evaluator ABI. Python hosts keep the actual exception object.

macro_rules! exceptions {
  ($($kind:ident => $parent:ident),+ $(,)?) => {
    #[repr(u8)]
    #[cfg_attr(compiler_host, derive(serde::Serialize))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum ExceptionKind {
      Exception = 1,
      $($kind),+
    }

    impl ExceptionKind {
      pub const ALL: &'static [Self] = &[Self::Exception, $(Self::$kind),+];

      pub fn name(self) -> &'static str {
        match self {
          Self::Exception => "Exception",
          $(Self::$kind => stringify!($kind)),+
        }
      }

      pub fn named(name: &str) -> Option<Self> {
        match name {
          "Exception" => Some(Self::Exception),
          $(stringify!($kind) => Some(Self::$kind),)+
          _ => None,
        }
      }

      fn parent(self) -> Option<Self> {
        match self {
          Self::Exception => None,
          $(Self::$kind => Some(Self::$parent)),+
        }
      }
    }
  };
}

exceptions! {
  ArithmeticError => Exception,
  OverflowError => ArithmeticError,
  ZeroDivisionError => ArithmeticError,
  FloatingPointError => ArithmeticError,
  LookupError => Exception,
  KeyError => LookupError,
  IndexError => LookupError,
  ValueError => Exception,
  UnicodeError => ValueError,
  UnicodeDecodeError => UnicodeError,
  UnicodeEncodeError => UnicodeError,
  TypeError => Exception,
  AssertionError => Exception,
  AttributeError => Exception,
  NameError => Exception,
  RuntimeError => Exception,
  NotImplementedError => RuntimeError,
  OSError => Exception,
  FileNotFoundError => OSError,
  PermissionError => OSError,
  ImportError => Exception,
  ModuleNotFoundError => ImportError,
  EOFError => Exception,
  StopIteration => Exception,
}

impl ExceptionKind {
  /// Portable targets retain a compact kind code. A Python exception
  /// carries its own instance-specific message and traceback.
  pub fn message(self) -> &'static str {
    match self {
      Self::ZeroDivisionError => "division by zero",
      Self::OverflowError => "numeric value out of range",
      Self::ValueError => "invalid value",
      Self::IndexError => "index out of bounds",
      Self::KeyError => "key not found",
      Self::TypeError => "invalid operand type",
      Self::UnicodeDecodeError => "invalid UTF-8",
      Self::AssertionError => "assertion failed",
      _ => self.name(),
    }
  }

  pub fn accepts(self, mut actual: Self) -> bool {
    while self != actual {
      let Some(base) = actual.parent() else {
        return false;
      };
      actual = base;
    }
    true
  }
}
