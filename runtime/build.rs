//! Build the compact Unicode 16.0 data shared by the compiler and Wasm.
//! The two build dependencies for case data stay off both runtime targets.

use regex_syntax::hir::{Class, ClassUnicode, HirKind};
use std::{env, fmt::Write, fs, path::PathBuf};
use unicode_general_category::{GeneralCategory, get_general_category};

fn main() {
  println!("cargo:rerun-if-changed=build.rs");
  let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  fs::write(dir.join("decimal.rs"), decimal_groups()).expect("write Unicode decimal group starts");
  fs::write(dir.join("casing.rs"), case_tables()).expect("write Unicode case tables");
}

fn decimal_groups() -> String {
  // Decimal digits occur in consecutive groups of ten, zero through nine.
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
  format!("&{zeros:?}\n")
}

fn property(pattern: &str) -> ClassUnicode {
  let hir = regex_syntax::parse(pattern).expect("valid Unicode property");
  let HirKind::Class(Class::Unicode(class)) = hir.into_kind() else {
    panic!("expected a Unicode character class");
  };
  class
}

fn case_tables() -> String {
  use unicode_case_mapping::{UNICODE_VERSION, to_lowercase, to_uppercase};
  assert_eq!(UNICODE_VERSION, (16, 0, 0));
  let mut out = String::new();
  mapping(&mut out, "UPPER", to_uppercase);
  mapping(&mut out, "LOWER", to_lowercase);

  // A few characters are both cased and case-ignorable. Ignoring them
  // takes priority when looking on either side of a capital sigma.
  let ignore = property(r"\p{Case_Ignorable}");
  let mut cased = property(r"\p{Cased}");
  cased.difference(&ignore);
  for (name, class) in [("IGNORABLE", ignore), ("CASED", cased)] {
    let ranges: Vec<_> = class
      .ranges()
      .iter()
      .map(|r| (r.start(), r.end()))
      .collect();
    writeln!(out, "pub const {name}: &[(char, char)] = &{ranges:?};").unwrap();
  }
  out
}

fn mapping<const N: usize>(out: &mut String, name: &str, convert: fn(char) -> [u32; N]) {
  // Most simple mappings form contiguous ranges or alternate between
  // capitals and small letters. Encode each run as start, end, step, delta.
  let mut runs: Vec<(u32, u32, u32, i32)> = vec![];
  let mut expansions = vec![];
  for ch in '\0'..=char::MAX {
    let codes = convert(ch);
    if codes[0] == 0 {
      continue;
    }
    if codes[1] != 0 {
      let replacement: String = codes
        .into_iter()
        .take_while(|&code| code != 0)
        .map(|code| char::from_u32(code).unwrap())
        .collect();
      expansions.push((ch, replacement));
      continue;
    }
    let n = u32::from(ch);
    let delta = codes[0] as i32 - n as i32;
    if let Some((start, end, step, change)) = runs.last_mut()
      && *change == delta
      && n - *end <= 2
      && (*start == *end || *step == n - *end)
    {
      *step = n - *end;
      *end = n;
    } else {
      runs.push((n, n, 1, delta));
    }
  }
  writeln!(
    out,
    "pub const {name}: Mapping = Mapping {{ runs: &{runs:?}, expansions: &{expansions:?} }};"
  )
  .unwrap();
}
