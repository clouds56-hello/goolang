//! Read operands from linear memory through one linker-supplied word
//! load. Return failures to generated code after Rust temporaries and
//! collector borrows have gone out of scope.

mod sequence;
mod table;
mod text;

use crate::{
  ExceptionKind as Error, Kind, Primitive, Scalar as S, Sequence, Table, heap, scalar::MAX_BYTES,
};
use num_bigint::BigInt;

#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
#[link(wasm_import_module = "goo")]
unsafe extern "C" {
  // The Wasm linker implements this with a bounds-checked i32.load.
  safe fn goo_read_word(address: u32) -> u32;
}

#[cfg(not(target_arch = "wasm32"))]
use heap::native::goo_read_word;

fn words(ptr: u32) -> u64 {
  let mut bytes = [0; 8];
  bytes[..4].copy_from_slice(&goo_read_word(ptr).to_ne_bytes());
  bytes[4..].copy_from_slice(&goo_read_word(ptr + 4).to_ne_bytes());
  u64::from_ne_bytes(bytes)
}

fn byte(address: u32) -> u8 {
  goo_read_word(address & !3).to_ne_bytes()[(address & 3) as usize]
}

fn byte_len(ptr: u32) -> Option<usize> {
  let n = goo_read_word(ptr) as usize;
  (n <= MAX_BYTES + 1).then_some(n)
}

// Read aligned words, including the last one when only part is needed.
fn copy_words(address: u32, len: usize, data: &mut Vec<u8>) {
  data.clear();
  if len == 0 {
    return;
  }
  #[cfg(target_arch = "wasm32")]
  for i in (0..len).step_by(4) {
    data.extend(goo_read_word(address + i as u32).to_le_bytes());
  }
  #[cfg(not(target_arch = "wasm32"))]
  heap::native::with_words(address, len.div_ceil(4), |words| {
    data.resize(words.len() * 4, 0);
    for (chunk, word) in data.as_chunks_mut::<4>().0.iter_mut().zip(words) {
      *chunk = word.to_ne_bytes();
    }
  });
}

fn bytes(ptr: u32) -> Option<Vec<u8>> {
  let n = byte_len(ptr)?;
  let mut data = Vec::with_capacity(n.next_multiple_of(4));
  copy_words(ptr + 4, n, &mut data);
  data.truncate(n);
  Some(data)
}

fn read(ty: Kind, word: u32) -> Option<S> {
  Some(match ty {
    Kind::I32 => S::I32(word as i32),
    Kind::Int => S::Int(BigInt::from_signed_bytes_le(&bytes(word)?)),
    Kind::Float => S::Float(words(word)),
    Kind::Complex => S::Complex(words(word), words(word + 8)),
    Kind::Bool => S::Bool(word != 0),
    Kind::Str => S::Str(String::from_utf8(bytes(word)?).ok()?),
    Kind::Bytes => S::Bytes(bytes(word)?),
    Kind::NoneType => S::None,
  })
}

fn integer_bytes(
  op: crate::IntegerBytes,
  a: u32,
  b: u32,
  c: u32,
  d: i32,
  error: &mut Error,
) -> Option<u32> {
  use crate::IntegerBytes::*;

  let reading = matches!(op, Read | ReadView);
  let (order, signed) = if reading { (b, c != 0) } else { (c, d != 0) };
  if !matches!(goo_read_word(order), 3 | 6) {
    return None;
  }
  let format = crate::IntegerFormat::new(&bytes(order)?, signed).ok()?;
  if reading {
    let value = text::parse_integer(a, op == ReadView, format)?;
    store(value)
  } else {
    let kind = if op == WriteInt { Kind::Int } else { Kind::I32 };
    let value = read(kind, a)?;
    let result = checked(format.encode(&value, b as i32), error)?;
    Some(heap::buffer(&result))
  }
}

fn checked<T>(result: Result<T, &str>, error: &mut Error) -> Option<T> {
  result
    .inspect_err(|reason| *error = crate::scalar::errors::exception(reason))
    .ok()
}

fn evaluate(operation: u32, a: u32, b: u32, c: u32, d: i32, error: &mut Error) -> Option<u32> {
  if let Some(kind) = Kind::sort_key(operation) {
    return table::sort(kind, a, b, c != 0);
  }
  if let Some(seq) = Sequence::from_code(operation) {
    return sequence::evaluate(seq, a, b, c, d as u32).or_else(|| {
      *error = match seq {
        Sequence::Range if c != 0 => Error::OverflowError,
        Sequence::FloatRatio if f64::from_bits(words(a)).is_infinite() => Error::OverflowError,
        Sequence::Replace if b < goo_read_word(a) => Error::ValueError,
        Sequence::RangeIndex | Sequence::ViewIndex | Sequence::Replace | Sequence::ReplaceList => {
          Error::IndexError
        }
        _ => Error::ValueError,
      };
      None
    });
  }
  if let Some(op) = crate::Text::from_code(operation) {
    return text::evaluate(op, a, b, c, d);
  }
  if let Some((table, action)) = Table::decode(operation) {
    if action == crate::Access::Index {
      *error = Error::KeyError;
    }
    return table.evaluate(action, a, b);
  }
  if let Some((test, source)) = crate::character::CharacterTest::from_code(operation) {
    return text::classify(test, source, a);
  }
  if let Some(hex) = crate::Hex::from_code(operation) {
    return text::hex(hex, a, b, c as i32);
  }
  if let Some(op) = crate::IntegerBytes::from_code(operation) {
    return integer_bytes(op, a, b, c, d, error);
  }
  if let Some(op) = crate::Divmod::from_code(operation) {
    let pair = checked(read(op.lhs, a)?.divmod(read(op.rhs, b)?), error)?;
    return Some(match pair {
      (S::Int(q), S::Int(r)) => {
        heap::buffer_tuple([&q.to_signed_bytes_le(), &r.to_signed_bytes_le()])
      }
      (S::Float(q), S::Float(r)) => heap::float_pair(q, r),
      _ => return None,
    });
  }
  if let Some(op) = crate::ModularPower::from_code(operation) {
    let base = read(op.base, a)?;
    let exponent = read(op.exponent, b)?;
    let modulus = read(op.modulus, c)?;
    return store(checked(base.modular_power(exponent, modulus), error)?);
  }
  if let Some(format) = crate::FieldFormat::decode([operation, b, c, d as u32]) {
    let value = match (format.kind, format.precision) {
      (Kind::Str, Some(n)) if goo_read_word(a) > n => text::field_prefix(a, n as usize)?,
      _ => read(format.kind, a)?,
    };
    return store(checked(format.render(value), error)?);
  }
  let primitive = Primitive::decode(operation)?;
  if primitive.parses_integer() {
    let base = match primitive.rhs {
      Some(kind) => read(kind, b)?,
      None => S::I32(10),
    };
    let result = text::parse_digits(
      a,
      primitive.lhs == Kind::Str,
      base,
      primitive.result()?,
      error,
    )?;
    return store(result);
  }
  if primitive == Primitive::new(crate::Operation::FloatFromHex, Kind::Str, None) {
    // Read directly from linear memory, even for a long host string.
    let start = a.checked_add(4)?;
    let end = start.checked_add(goo_read_word(a))?;
    let bits = checked(crate::hex::float::parse((start..end).map(byte)), error)?;
    return store(S::Float(bits));
  }
  let lhs = read(primitive.lhs, a)?;
  let rhs = match primitive.rhs {
    Some(ty) => Some(read(ty, b)?),
    None => None,
  };
  store(checked(lhs.apply(primitive.op, rhs), error)?)
}

fn store(value: S) -> Option<u32> {
  if value.size() > MAX_BYTES {
    return None;
  }
  Some(match value {
    S::I32(n) => n as u32,
    S::Bool(b) => u32::from(b),
    S::None => 0,
    S::Str(s) => heap::buffer(s.as_bytes()),
    S::Bytes(bytes) => heap::buffer(&bytes),
    value => {
      let mut bytes = value.native_storage()?;
      bytes.resize(bytes.len().next_multiple_of(4), 0);
      let data = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_ne_bytes)
        .collect();
      heap::atomic(data)
    }
  })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn gc_eval(operation: u32, a: u32, b: u32, c: u32, d: i32) -> u64 {
  // High word 1 denotes success even for 0 or a null handle. A zero
  // high word carries the portable exception class in the low word.
  let mut error = Error::ValueError;
  evaluate(operation, a, b, c, d, &mut error)
    .map_or(error as u64, |word| (1 << 32) | u64::from(word))
}
