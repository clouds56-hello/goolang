//! Binary translation is shared by constant evaluation and Wasm. A
//! streamed input can shrink below the result limit through deletion.

use crate::MAX_SCALAR_BYTES;

fn identity() -> [u8; 256] {
  std::array::from_fn(|i| i as u8)
}

/// Construct the complete table without allocating the input sequences.
pub fn byte_table(
  from: impl ExactSizeIterator<Item = u8>,
  to: impl ExactSizeIterator<Item = u8>,
) -> Result<[u8; 256], &'static str> {
  if from.len() != to.len() {
    return Err("maketrans requires inputs of equal length");
  }
  let mut table = identity();
  for (source, target) in from.zip(to) {
    table[source as usize] = target;
  }
  Ok(table)
}

/// Apply deletions to original input bytes before translating them.
pub struct ByteTranslation {
  table: [u8; 256],
  deleted: [bool; 256],
}

impl ByteTranslation {
  pub fn new(table: Option<&[u8]>) -> Result<Self, &'static str> {
    let table = match table {
      Some(data) => data
        .try_into()
        .map_err(|_| "translate requires a table of exactly 256 bytes")?,
      None => identity(),
    };
    Ok(Self {
      table,
      deleted: [false; 256],
    })
  }

  pub fn delete(&mut self, bytes: &[u8]) {
    for &octet in bytes {
      self.deleted[octet as usize] = true;
    }
  }

  pub fn append(&self, out: &mut Vec<u8>, input: &[u8]) -> Result<(), &'static str> {
    for &octet in input {
      let slot = octet as usize;
      if !self.deleted[slot] {
        if out.len() >= MAX_SCALAR_BYTES {
          return Err("translation exceeds the resource limit");
        }
        out.push(self.table[slot]);
      }
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_octet_can_be_reassigned_and_deleted_before_lookup() {
    let all = (0..=255).collect::<Vec<u8>>();
    let table = byte_table(all.iter().copied(), all.iter().rev().copied()).unwrap();
    let mut map = ByteTranslation::new(Some(&table)).unwrap();
    map.delete(&[0, 0, 17, 255]);
    map.delete(&[3, 12]);
    let mut out = Vec::new();
    for chunk in all.chunks(11) {
      map.append(&mut out, chunk).unwrap();
    }
    let expected = all
      .into_iter()
      .filter(|n| ![0, 17, 255, 3, 12].contains(n))
      .map(|n| 255 - n);
    assert!(out.into_iter().eq(expected));
    let table = byte_table([8, 8].into_iter(), [0, 255].into_iter()).unwrap();
    assert_eq!(table[8], 255);
    assert!(byte_table([8].into_iter(), [].into_iter()).is_err());
    for n in [0, 1, 255, 257] {
      assert!(ByteTranslation::new(Some(&vec![0; n])).is_err());
    }
  }

  #[test]
  fn only_surviving_bytes_consume_the_remaining_capacity() {
    let mut map = ByteTranslation::new(None).unwrap();
    map.delete(b" ");
    let mut result = vec![0; MAX_SCALAR_BYTES - 1];
    map.append(&mut result, b" x  ").unwrap();
    assert_eq!(result.len(), MAX_SCALAR_BYTES);
    assert_eq!(result.last(), Some(&b'x'));
    map.append(&mut result, b"    ").unwrap();
    assert!(map.append(&mut result, b" y ").is_err());
  }
}
