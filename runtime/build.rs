//! Unicode decimal digits occur in consecutive groups of ten, zero
//! through nine. Only the group starts need to ship in the Wasm runtime.

use std::{env, fs, path::PathBuf};
use unicode_general_category::{GeneralCategory, get_general_category};

fn main() {
  println!("cargo:rerun-if-changed=build.rs");
  let digits = ('\0'..=char::MAX)
    .filter(|&c| get_general_category(c) == GeneralCategory::DecimalNumber)
    .map(u32::from)
    .collect::<Vec<_>>();
  let (groups, remainder) = digits.as_chunks::<10>();
  assert!(remainder.is_empty());
  let zeros = groups
    .iter()
    .map(|group| {
      assert_eq!(group[9] - group[0], 9);
      group[0]
    })
    .collect::<Vec<_>>();
  let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("decimal.rs");
  fs::write(output, format!("&{zeros:?}\n")).expect("write Unicode decimal group starts");
}
