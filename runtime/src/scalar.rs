//! Static operation signatures and pure scalar evaluation. The compiler
//! uses these rules for constant folding. Wasm uses them for live values.

mod convert;
pub use convert::text_escapes;
pub(crate) mod errors;
pub(crate) use errors::{TOO_LARGE, ZERO};
mod format;
pub use format::FieldFormat;
#[cfg(compiler_host)]
pub use format::FormatSpec;
mod integer_bytes;
pub use integer_bytes::IntegerFormat;
mod numbers;
mod padding;
pub(crate) mod radix;
mod rounding;
mod tabs;

use Operation as Op;
use Scalar as S;
use num_bigint::BigInt;
use std::cmp::Ordering;

type Result<T> = std::result::Result<T, &'static str>;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

macro_rules! opcodes {
  ($name:ident { $($field:ident),+ $(,)? }) => {
    #[repr(u8)]
    #[cfg_attr(compiler_host, derive(serde::Serialize))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum $name { $($field),+ }

    impl $name {
      fn decode(byte: u8) -> Option<Self> {
        [$(Self::$field),+].get(usize::from(byte)).copied()
      }
    }
  };
}

opcodes!(Kind {
  I32,
  Int,
  Float,
  Complex,
  Bool,
  Str,
  Bytes,
  NoneType,
});

opcodes!(Operation {
  Add,
  Sub,
  Mul,
  Div,
  FloorDiv,
  Rem,
  Pow,
  Shl,
  Shr,
  BitAnd,
  BitOr,
  BitXor,
  Eq,
  Ne,
  Lt,
  Le,
  Gt,
  Ge,
  Neg,
  Invert,
  Abs,
  ToI32,
  ToInt,
  ToFloat,
  ToComplex,
  ToBool,
  ToStr,
  ToBytes,
  Real,
  Imag,
  Conjugate,
  Encode,
  Decode,
  Hex,
  Contains,
  Repr,
  Ord,
  Chr,
  Upper,
  Lower,
  IsAscii,
  IsSpace,
  IsAlpha,
  IsAlnum,
  IsDecimal,
  IsDigit,
  IsNumeric,
  IsPrintable,
  IsLower,
  IsUpper,
  IsTitle,
  Capitalize,
  Title,
  SwapCase,
  CaseFold,
  BitLength,
  BitCount,
  IsInteger,
  Numerator,
  Denominator,
  FloatFromHex,
  Bin,
  Oct,
  Round,
  IsIdentifier,
  EscapeAscii,
  IsUtf8,
});

impl Operation {
  pub fn case_name(self) -> Option<&'static str> {
    use Operation::*;
    Some(match self {
      Upper => "upper",
      Lower => "lower",
      Capitalize => "capitalize",
      Title => "title",
      SwapCase => "swapcase",
      CaseFold => "casefold",
      _ => return None,
    })
  }
}

impl Kind {
  /// Stable sort consumes a list, its key list and a direction flag.
  pub fn sort_code(self) -> u32 {
    u32::from_le_bytes([self as u8, 0, 0, 4])
  }

  pub fn sort_key(word: u32) -> Option<Self> {
    let [key, 0, 0, 4] = word.to_le_bytes() else {
      return None;
    };
    Self::decode(key)
  }

  pub fn integer(self) -> bool {
    matches!(self, Self::I32 | Self::Int)
  }

  pub fn real(self) -> bool {
    self.integer() || self == Self::Float
  }

  pub fn numeric(self) -> bool {
    self.real() || self == Self::Complex
  }

  pub fn default_value(self) -> Scalar {
    match self {
      Self::I32 => S::I32(0),
      Self::Bool => S::Bool(false),
      Self::Int => S::Int(0.into()),
      Self::Float => S::float(0.0),
      Self::Complex => S::complex(0.0, 0.0),
      Self::Bytes => S::Bytes(Vec::new()),
      Self::Str => S::Str(String::new()),
      Self::NoneType => S::None,
    }
  }
}

/// Operand representations for the three-argument form of pow.
#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModularPower {
  pub base: Kind,
  pub exponent: Kind,
  pub modulus: Kind,
}

impl ModularPower {
  pub fn new(base: Kind, exponent: Kind, modulus: Kind) -> Option<Self> {
    (base.integer() && exponent.integer() && modulus.integer()).then_some(Self {
      base,
      exponent,
      modulus,
    })
  }

  pub fn encode(self) -> u32 {
    u32::from_le_bytes([self.base as u8, self.exponent as u8, self.modulus as u8, 9])
  }

  pub fn from_code(word: u32) -> Option<Self> {
    let [base, exponent, modulus, 9] = word.to_le_bytes() else {
      return None;
    };
    Self::new(
      Kind::decode(base)?,
      Kind::decode(exponent)?,
      Kind::decode(modulus)?,
    )
  }
}

/// The two components have the same type. Preserve both input kinds
/// so Wasm can use i32 operands directly without allocating boxes.
#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divmod {
  pub lhs: Kind,
  pub rhs: Kind,
}

impl Divmod {
  pub fn new(lhs: Kind, rhs: Kind) -> Option<Self> {
    (lhs.real() && rhs.real()).then_some(Self { lhs, rhs })
  }

  pub fn component(self) -> Kind {
    if self.lhs == Kind::Float || self.rhs == Kind::Float {
      Kind::Float
    } else {
      Kind::Int
    }
  }

  pub fn encode(self) -> u32 {
    u32::from_le_bytes([self.lhs as u8, self.rhs as u8, 0, 8])
  }

  pub fn from_code(word: u32) -> Option<Self> {
    let [lhs, rhs, 0, 8] = word.to_le_bytes() else {
      return None;
    };
    Self::new(Kind::decode(lhs)?, Kind::decode(rhs)?)
  }
}

#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Primitive {
  pub op: Operation,
  pub lhs: Kind,
  pub rhs: Option<Kind>,
}

impl Primitive {
  pub fn new(op: Operation, lhs: Kind, rhs: Option<Kind>) -> Self {
    Self { op, lhs, rhs }
  }

  pub(crate) fn parses_integer(self) -> bool {
    matches!(self.op, Operation::ToI32 | Operation::ToInt)
      && matches!(self.lhs, Kind::Str | Kind::Bytes)
  }

  pub fn result(self) -> Option<Kind> {
    use Kind::*;
    use Operation::*;
    let x = self.lhs;
    let Some(y) = self.rhs else {
      return Some(match self.op {
        Neg if x.numeric() => x,
        Invert if x.integer() => x,
        Abs if x.integer() => Int,
        Round if x.real() => Int,
        BitLength | BitCount if x.integer() => I32,
        Abs if x.numeric() => Float,
        ToI32 if x.real() || matches!(x, Bool | Str | Bytes) => I32,
        ToInt if x.real() || matches!(x, Bool | Str | Bytes) => Int,
        ToFloat if x.real() || matches!(x, Bool | Str | Bytes) => Float,
        ToComplex if x.numeric() || matches!(x, Bool | Str) => Complex,
        ToBool => Bool,
        ToStr | Repr => Str,
        EscapeAscii if x == Str => Str,
        ToBytes if x.integer() || x == Bytes => Bytes,
        Encode if x == Str => Bytes,
        Decode if x == Bytes => Str,
        IsUtf8 if x == Bytes => Bool,
        Bin | Oct | Hex if x.integer() => Str,
        Hex if matches!(x, Bytes | Float) => Str,
        FloatFromHex if x == Str => Float,
        Ord if matches!(x, Str | Bytes) => I32,
        Chr if x.integer() => Str,
        op if op.case_name().is_some() && (x == Str || (op != CaseFold && x == Bytes)) => x,
        Real | Imag if x == Complex => Float,
        Real | Imag if x.real() => x,
        Conjugate if x.numeric() => x,
        IsInteger if x.real() => Bool,
        Numerator | Denominator if x.integer() => Int,
        op if op.character_test().is_some_and(|test| test.accepts(x)) => Bool,
        _ => return None,
      });
    };
    let real = x.real() && y.real();
    let numbers = x.numeric() && y.numeric();
    let integers = x.integer() && y.integer();
    let promoted = match (x, y) {
      (Complex, _) | (_, Complex) => Complex,
      (Float, _) | (_, Float) => Float,
      (I32, I32) => I32,
      _ => Int,
    };
    Some(match self.op {
      Contains if x == y && matches!(x, Str | Bytes) => Bool,
      Contains if x == Bytes && y.integer() => Bool,
      Eq | Ne if x == y || numbers => Bool,
      Lt | Le | Gt | Ge if real || (x == y && matches!(x, Str | Bytes)) => Bool,
      Add if x == y && matches!(x, Str | Bytes) => x,
      Mul if matches!(x, Str | Bytes) && y.integer() => x,
      Mul if matches!(y, Str | Bytes) && x.integer() => y,
      Add | Sub | Mul if numbers => promoted,
      Div if numbers => {
        if promoted == Int {
          Float
        } else {
          promoted
        }
      }
      Rem if real => promoted,
      FloorDiv if real => {
        if integers {
          Int
        } else {
          Float
        }
      }
      Pow if integers => Int,
      Round if integers || (x.real() && y == NoneType) => Int,
      Round if x == Float && y.integer() => Float,
      Shl | Shr | BitAnd | BitOr | BitXor if integers => promoted,
      ToInt if self.parses_integer() && y.integer() => Int,
      ToI32 if self.parses_integer() && y.integer() => I32,
      ToComplex if real => Complex,
      _ => return None,
    })
  }

  // One immediate operand keeps the runtime interface independent of
  // the number of operations. The absent right operand is encoded as 255.
  pub fn encode(self) -> u32 {
    u32::from_le_bytes([
      self.op as u8,
      self.lhs as u8,
      self.rhs.map_or(255, |k| k as u8),
      0,
    ])
  }

  pub fn decode(word: u32) -> Option<Self> {
    let [op, a, b, 0] = word.to_le_bytes() else {
      return None;
    };
    Some(Self::new(
      Operation::decode(op)?,
      Kind::decode(a)?,
      if b == 255 {
        None
      } else {
        Some(Kind::decode(b)?)
      },
    ))
  }
}

// Float bits distinguish the signs of zero and allow deterministic constant
// interning. Language equality is implemented by compare, separately.
#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scalar {
  I32(i32),
  Int(#[cfg_attr(compiler_host, serde(serialize_with = "decimal"))] BigInt),
  Float(u64),
  Complex(u64, u64),
  Bool(bool),
  Str(String),
  Bytes(Vec<u8>),
  None,
}

#[cfg(compiler_host)]
fn decimal<S: serde::Serializer>(
  n: &BigInt,
  serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
  serializer.collect_str(n)
}

impl Scalar {
  pub fn float(f: f64) -> Self {
    Self::Float(f.to_bits())
  }

  pub fn complex(re: f64, im: f64) -> Self {
    Self::Complex(re.to_bits(), im.to_bits())
  }

  pub fn kind(&self) -> Kind {
    match self {
      Self::I32(_) => Kind::I32,
      Self::Int(_) => Kind::Int,
      Self::Float(_) => Kind::Float,
      Self::Complex(..) => Kind::Complex,
      Self::Bool(_) => Kind::Bool,
      Self::Str(_) => Kind::Str,
      Self::Bytes(_) => Kind::Bytes,
      Self::None => Kind::NoneType,
    }
  }

  pub fn parse_int(digits: &str, radix: u32) -> Option<Self> {
    BigInt::parse_bytes(digits.as_bytes(), radix).map(Self::Int)
  }

  /// Static data must match Wasm linear memory on every compiler host.
  pub fn wasm_storage(&self) -> Option<Vec<u8>> {
    self.storage(u32::to_le_bytes, u64::to_le_bytes)
  }

  /// Match the executing runtime's word and binary64 loads. On wasm32
  /// these are little-endian. Native code uses the host's memory layout.
  pub fn native_storage(&self) -> Option<Vec<u8>> {
    self.storage(u32::to_ne_bytes, u64::to_ne_bytes)
  }

  fn storage(
    &self,
    word: impl Fn(u32) -> [u8; 4],
    wide: impl Fn(u64) -> [u8; 8],
  ) -> Option<Vec<u8>> {
    let prefixed = |bytes: &[u8]| {
      let mut data = Vec::with_capacity(4 + bytes.len());
      data.extend(word(bytes.len() as u32));
      data.extend(bytes);
      data
    };
    Some(match self {
      // The arbitrary-precision payload has its own signed byte encoding.
      S::Int(n) => prefixed(&n.to_signed_bytes_le()),
      S::Float(bits) => wide(*bits).to_vec(),
      S::Complex(a, b) => [wide(*a), wide(*b)].concat(),
      S::Str(text) => prefixed(text.as_bytes()),
      S::Bytes(bytes) => prefixed(bytes),
      _ => return None,
    })
  }

  pub fn size(&self) -> usize {
    match self {
      S::Int(n) => n.bits().div_ceil(8) as usize,
      S::Bytes(b) => b.len(),
      S::Str(s) => s.len(),
      _ => 0,
    }
  }

  /// Compare two keys of the same type without losing float zero signs.
  pub fn key_order(&self, other: &Self) -> Result<Ordering> {
    if self.kind() != other.kind() || self.kind() == Kind::Complex {
      return Err("expected two ordered keys of the same type");
    }
    self.compare(other).ok_or("NaN collection key")
  }

  pub fn apply(self, op: Operation, other: Option<Self>) -> Result<Self> {
    let primitive = Primitive::new(op, self.kind(), other.as_ref().map(Self::kind));
    let kind = primitive.result().ok_or("invalid scalar operands")?;
    let value = if op == Operation::Round {
      self.round(other)?
    } else if primitive.parses_integer() {
      radix::Reader::parse(self, other, kind)?
    } else if let Some(b) = other {
      self.binary(op, b, kind)?
    } else {
      self.unary(op)?
    };
    debug_assert_eq!(value.kind(), kind);
    if value.size() > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    Ok(value)
  }

  pub(crate) fn into_octet(self) -> Result<u8> {
    use num_traits::ToPrimitive;
    match self {
      S::I32(n) => u8::try_from(n).ok(),
      S::Int(n) => n.to_u8(),
      _ => None,
    }
    .ok_or("integer outside the byte range")
  }

  fn binary(self, op: Operation, other: Self, kind: Kind) -> Result<Self> {
    use Operation::*;
    if op == Contains {
      return Ok(S::Bool(match (self, other) {
        (S::Str(text), S::Str(part)) => text.contains(&part),
        (S::Bytes(data), S::Bytes(part)) => memchr::memmem::find(&data, &part).is_some(),
        (S::Bytes(data), n) => data.contains(&n.into_octet()?),
        _ => return Err("invalid membership operands"),
      }));
    }
    if kind == Kind::Bool {
      let order = self.compare(&other);
      return Ok(Self::Bool(match op {
        Eq => order == Some(Ordering::Equal),
        Ne => order != Some(Ordering::Equal),
        Lt => order.is_some_and(Ordering::is_lt),
        Gt => order.is_some_and(Ordering::is_gt),
        Le => order.is_some_and(Ordering::is_le),
        Ge => order.is_some_and(Ordering::is_ge),
        _ => unreachable!(),
      }));
    }
    if op == ToComplex {
      return Ok(S::complex(self.as_float()?, other.as_float()?));
    }
    match (kind, self, other) {
      (Kind::Str, S::Str(a), S::Str(b)) => Ok(S::Str(a + &b)),
      (Kind::Bytes, S::Bytes(mut a), S::Bytes(b)) => {
        a.extend(b);
        Ok(S::Bytes(a))
      }
      (Kind::Str | Kind::Bytes, a, b) => {
        let (value, count) = if a.kind().integer() { (b, a) } else { (a, b) };
        let times = count.repeat_count(value.size())?;
        Ok(match value {
          S::Str(s) => S::Str(s.repeat(times)),
          S::Bytes(b) => S::Bytes(b.repeat(times)),
          _ => unreachable!(),
        })
      }
      (Kind::I32, S::I32(a), S::I32(b)) => numbers::fixed(a, op, b),
      (Kind::Complex, a, b) => numbers::complex(a.parts()?, op, b.parts()?),
      (Kind::Float, a, b) if !a.kind().integer() || !b.kind().integer() => {
        numbers::real(a.as_float()?, op, b.as_float()?)
      }
      (_, a, b) => numbers::integer(a.into_int()?, op, b.into_int()?),
    }
  }
}

#[cfg(test)]
mod tests;

opcodes!(Collection {
  Dict,
  Set,
  FrozenSet
});
opcodes!(Access {
  Collect,
  Contains,
  Index
});

#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
  pub form: Collection,
  pub key: Kind,
}

impl Table {
  pub fn encode(self, access: Access) -> u32 {
    u32::from_le_bytes([access as u8, self.key as u8, self.form as u8, 1])
  }

  pub fn decode(word: u32) -> Option<(Self, Access)> {
    let [op, key, form, 1] = word.to_le_bytes() else {
      return None;
    };
    Some((
      Self {
        form: Collection::decode(form)?,
        key: Kind::decode(key)?,
      },
      Access::decode(op)?,
    ))
  }
}

opcodes!(Sequence {
  Range,
  Start,
  Stop,
  Step,
  RangeIndex,
  RangeContains,
  RangeEqual,
  Array,
  Freeze,
  Replace,
  View,
  ReadOnly,
  ViewIndex,
  ViewBytes,
  SliceBytes,
  SliceView,
  SliceStr,
  SliceList,
  RangeText,
  Utf8Size,
  FloatRatio,
  ReplaceList,
  SpliceList,
  SpliceBytes,
  SpliceFromView,
  RangePosition,
  TextMap,
  ByteMap,
  ByteMin,
  ByteMax,
  ViewMin,
  ViewMax,
});

impl Sequence {
  pub fn encode(self) -> u32 {
    u32::from_le_bytes([self as u8, 0, 0, 2])
  }

  pub fn from_code(word: u32) -> Option<Self> {
    let [seq, 0, 0, 2] = word.to_le_bytes() else {
      return None;
    };
    Self::decode(seq)
  }
}

macro_rules! text_methods {
  ($($method:ident => $name:literal),+ $(,)?) => {
    opcodes!(TextMethod { $($method),+ });

    impl TextMethod {
      pub fn named(name: &str) -> Option<Self> {
        Some(match name {
          $($name => Self::$method,)+
          _ => return None,
        })
      }

      pub fn name(self) -> &'static str {
        match self { $(Self::$method => $name,)+ }
      }
    }
  };
}

text_methods! {
  StartsWith => "startswith",
  EndsWith => "endswith",
  Find => "find",
  RFind => "rfind",
  Count => "count",
  Replace => "replace",
  RemovePrefix => "removeprefix",
  RemoveSuffix => "removesuffix",
  Strip => "strip",
  LStrip => "lstrip",
  RStrip => "rstrip",
  Split => "split",
  Join => "join",
  RSplit => "rsplit",
  SplitLines => "splitlines",
  Partition => "partition",
  RPartition => "rpartition",
  Index => "index",
  RIndex => "rindex",
  LJust => "ljust",
  RJust => "rjust",
  Center => "center",
  ZFill => "zfill",
  ExpandTabs => "expandtabs",
  Translate => "translate",
}

impl TextMethod {
  pub fn padding(self) -> bool {
    matches!(self, Self::LJust | Self::RJust | Self::Center | Self::ZFill)
  }

  pub fn takes_width(self) -> bool {
    self.padding() || self == Self::ExpandTabs
  }

  /// Positional argument count, including the receiver.
  pub fn arity(self) -> std::ops::RangeInclusive<usize> {
    use TextMethod::*;
    match self {
      Strip | LStrip | RStrip | SplitLines | ExpandTabs => 1..=2,
      Split | RSplit => 1..=3,
      Find | RFind | Index | RIndex | Count | StartsWith | EndsWith => 2..=4,
      Replace => 3..=4,
      LJust | RJust | Center | Translate => 2..=3,
      _ => 2..=2,
    }
  }

  pub fn affix(self) -> bool {
    matches!(self, Self::StartsWith | Self::EndsWith)
  }

  pub fn search(self) -> bool {
    self.affix() || self.accepts_octet()
  }

  pub fn accepts_octet(self) -> bool {
    use TextMethod::*;
    matches!(self, Find | RFind | Index | RIndex | Count)
  }
}

opcodes!(IntegerBytes {
  Read,
  ReadView,
  WriteI32,
  WriteInt,
});

impl IntegerBytes {
  pub fn encode(self) -> u32 {
    u32::from_le_bytes([self as u8, 0, 0, 7])
  }

  pub fn from_code(word: u32) -> Option<Self> {
    let [code, 0, 0, 7] = word.to_le_bytes() else {
      return None;
    };
    Self::decode(code)
  }
}

opcodes!(TextSource { Bytes, View, Str });
opcodes!(HexOutput {
  Text,
  Bytes,
  ByteArray
});

#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hex {
  pub source: TextSource,
  pub output: HexOutput,
}

impl Hex {
  pub fn encode(self) -> u32 {
    u32::from_le_bytes([self.output as u8, self.source as u8, 0, 6])
  }

  pub fn from_code(word: u32) -> Option<Self> {
    let [kind, source, 0, 6] = word.to_le_bytes() else {
      return None;
    };
    let output = HexOutput::decode(kind)?;
    let source = TextSource::decode(source)?;
    (source != TextSource::Str || output != HexOutput::Text).then_some(Self { source, output })
  }
}

impl crate::character::CharacterTest {
  pub fn encode(self, source: TextSource) -> u32 {
    u32::from_le_bytes([self.op as u8, source as u8, 0, 5])
  }

  pub fn from_code(word: u32) -> Option<(Self, TextSource)> {
    let [op, source, 0, 5] = word.to_le_bytes() else {
      return None;
    };
    let test = Operation::decode(op)?.character_test()?;
    let source = TextSource::decode(source)?;
    (source == TextSource::Str || test.accepts(Kind::Bytes)).then_some((test, source))
  }
}

#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextPattern {
  Sequence,
  I32,
  Int,
  View,
  Tuple(u16),
  /// Pair of the candidate tuple and a byte per field marking views.
  Mixed,
}

#[cfg_attr(compiler_host, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
  pub method: TextMethod,
  pub source: TextSource,
  pub pattern: TextPattern,
}

impl Text {
  pub fn new(method: TextMethod, unicode: bool) -> Self {
    Self {
      method,
      source: if unicode {
        TextSource::Str
      } else {
        TextSource::Bytes
      },
      pattern: TextPattern::Sequence,
    }
  }

  pub fn unicode(self) -> bool {
    self.source == TextSource::Str
  }

  pub fn encode(self) -> u32 {
    // Seven method bits, two source bits and a 15-bit pattern code.
    // An expanded Goolang type has at most 16,384 nodes.
    let pattern = match self.pattern {
      TextPattern::Sequence => 0,
      TextPattern::I32 => 1,
      TextPattern::Int => 2,
      TextPattern::View => 3,
      TextPattern::Mixed => 4,
      TextPattern::Tuple(len) => u32::from(len) + 5,
    };
    assert!(pattern < 1 << 15 && (self.method as u8) < 128);
    (3 << 24) | (pattern << 9) | ((self.source as u32) << 7) | self.method as u32
  }

  pub fn from_code(word: u32) -> Option<Self> {
    if word >> 24 != 3 {
      return None;
    }
    let method = TextMethod::decode(word as u8 & 127)?;
    let source = TextSource::decode((word >> 7) as u8 & 3)?;
    if source == TextSource::View && !method.search() && method != TextMethod::Translate {
      return None;
    }
    let binary = source != TextSource::Str;
    let pattern = match (word >> 9) as u16 & 0x7fff {
      0 => TextPattern::Sequence,
      1 if binary && method.accepts_octet() => TextPattern::I32,
      2 if binary && method.accepts_octet() => TextPattern::Int,
      3 if binary && method.search() => TextPattern::View,
      4 if binary && method.affix() => TextPattern::Mixed,
      n @ 5.. if method.affix() => TextPattern::Tuple(n - 5),
      _ => return None,
    };
    Some(Self {
      method,
      source,
      pattern,
    })
  }
}
