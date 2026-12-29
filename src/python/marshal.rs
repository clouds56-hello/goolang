//! The subset of CPython's marshal format needed for a .pyc.
//! The object graph is acyclic, so no reference table is necessary.

use super::{Result, Version};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Literal {
  None,
  Ellipsis,
  Bool(bool),
  Int(i64),
  Long(bool, Vec<u16>),
  Float(u64),
  Complex(u64, u64),
  Bytes(Vec<u8>),
  Text(String),
  StringTuple(Vec<String>),
}

pub(super) enum Constant {
  Data(Literal),
  Function(Box<Code>),
}

pub(super) struct Code {
  pub name: String,
  pub qualified_name: Option<String>,
  pub filename: String,
  pub line: u32,
  pub module: bool,
  pub arguments: u32,
  pub positional_only: u32,
  pub parameter_names: Vec<String>,
  pub locals: u32,
  pub stack: u32,
  pub bytecode: Vec<u8>,
  pub exceptions: Vec<u8>,
  pub constants: Vec<Constant>,
  pub names: Vec<String>,
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
  fn number(&mut self, n: u32) {
    self.0.extend(n.to_le_bytes());
  }

  fn header(&mut self, kind: u8, length: usize) -> Result<()> {
    let length = i32::try_from(length).map_err(|_| "object too large for CPython marshal")?;
    self.0.push(kind);
    self.number(length as u32);
    Ok(())
  }

  fn text(&mut self, text: &str) -> Result<()> {
    self.header(b'u', text.len())?;
    self.0.extend(text.as_bytes());
    Ok(())
  }

  fn bytes(&mut self, bytes: &[u8]) -> Result<()> {
    self.header(b's', bytes.len())?;
    self.0.extend(bytes);
    Ok(())
  }

  fn integer(&mut self, value: i64) {
    if let Ok(small) = i32::try_from(value) {
      self.0.push(b'i');
      self.number(small as u32);
    } else {
      self.0.push(b'l');
      let mut magnitude = value.unsigned_abs();
      let count = (64 - magnitude.leading_zeros()).div_ceil(15) as i32;
      self.number(if value < 0 { -count } else { count } as u32);
      while magnitude > 0 {
        self.0.extend(((magnitude & 0x7fff) as u16).to_le_bytes());
        magnitude >>= 15;
      }
    }
  }

  fn code(&mut self, code: &Code) -> Result<()> {
    self.0.push(b'c');
    self.number(code.arguments);
    self.number(code.positional_only);
    self.number(0); // Keyword-only arguments.
    self.number(code.stack);
    self.number(if code.module { 0 } else { 3 }); // CO_OPTIMIZED | CO_NEWLOCALS
    self.bytes(&code.bytecode)?;
    self.header(b'(', code.constants.len())?;
    for item in &code.constants {
      match item {
        Constant::Data(Literal::None) => self.0.push(b'N'),
        Constant::Data(Literal::Ellipsis) => self.0.push(b'.'),
        Constant::Data(Literal::Bool(b)) => self.0.push(if *b { b'T' } else { b'F' }),
        Constant::Data(Literal::Int(n)) => self.integer(*n),
        Constant::Data(Literal::Long(negative, digits)) => {
          self.0.push(b'l');
          let count = i32::try_from(digits.len()).map_err(|_| "too many integer digits")?;
          self.number(if *negative { -count } else { count } as u32);
          for digit in digits {
            self.0.extend(digit.to_le_bytes());
          }
        }
        Constant::Data(Literal::Float(bits)) => {
          self.0.push(b'g');
          self.0.extend(bits.to_le_bytes());
        }
        Constant::Data(Literal::Complex(re, im)) => {
          self.0.push(b'y');
          self.0.extend(re.to_le_bytes());
          self.0.extend(im.to_le_bytes());
        }
        Constant::Data(Literal::Bytes(bytes)) => self.bytes(bytes)?,
        Constant::Data(Literal::Text(s)) => self.text(s)?,
        Constant::Data(Literal::StringTuple(names)) => {
          self.header(b'(', names.len())?;
          for name in names {
            self.text(name)?;
          }
        }
        Constant::Function(func) => self.code(func)?,
      }
    }
    self.header(b'(', code.names.len())?;
    for name in &code.names {
      self.text(name)?;
    }
    self.header(b'(', code.locals as usize)?;
    for i in 0..code.locals {
      if let Some(name) = code.parameter_names.get(i as usize) {
        self.text(name)?;
      } else {
        // A wrapper may already have a user parameter named v1, v2, etc.
        let prefix = if code.parameter_names.is_empty() {
          "v"
        } else {
          "$v"
        };
        self.text(&format!("{prefix}{i}"))?;
      }
    }
    self.header(b's', code.locals as usize)?;
    self.0.resize(self.0.len() + code.locals as usize, 0x20); // CO_FAST_LOCAL
    self.text(&code.filename)?;
    self.text(&code.name)?;
    self.text(code.qualified_name.as_deref().unwrap_or(&code.name))?;
    self.number(code.line);
    // Each location entry covers up to eight code units. Format 13
    // records a line delta without claiming column information.
    let mut locations = vec![];
    for group in code.bytecode.chunks(16) {
      locations.extend([0x80 | (13 << 3) | (group.len() as u8 / 2 - 1), 0]);
    }
    self.bytes(&locations)?;
    self.bytes(&code.exceptions)?;
    Ok(())
  }
}

/// PEP 552 unchecked hash header. A stable content identifier keeps builds
/// reproducible. There is no companion Python source to check at import.
pub(super) fn pyc(module: &Code, version: Version) -> Result<Vec<u8>> {
  let mut out = Writer::default();
  out.number(version.magic() | (13 << 16) | (10 << 24));
  out.number(1);
  out.0.resize(16, 0);
  out.code(module)?;
  let digest = out.0[16..].iter().fold(0xcbf29ce484222325_u64, |h, b| {
    (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
  });
  out.0[8..16].copy_from_slice(&digest.to_le_bytes());
  Ok(out.0)
}

pub(super) fn code_object(module: &Code) -> Result<Vec<u8>> {
  let mut out = Writer::default();
  out.code(module)?;
  Ok(out.0)
}
