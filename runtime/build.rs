//! Build the compact Unicode 16.0 data shared by the compiler and Wasm.
//! The data dependencies stay off both runtime targets.

#[path = "src/character/flags.rs"]
mod flags;

use regex_syntax::hir::{Class, ClassUnicode, HirKind};
use std::{env, fmt::Write, fs, path::PathBuf};
use unicode_general_category::{GeneralCategory, get_general_category};

fn main() {
  // A browser can host the compiler itself. Its embedded runtime
  // variants still omit the compiler's formatting and IR metadata.
  println!("cargo:rustc-check-cfg=cfg(compiler_host)");
  if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32")
    || env::var_os("CARGO_FEATURE_COMPILER").is_some()
  {
    println!("cargo:rustc-cfg=compiler_host");
  }
  println!("cargo:rerun-if-changed=build.rs");
  println!("cargo:rerun-if-changed=src/character/flags.rs");
  println!("cargo:rerun-if-changed=data/DerivedNumericType-16.0.0.txt");
  println!("cargo:rerun-if-changed=data/CaseFolding-16.0.0.txt");
  let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  fs::write(dir.join("decimal.rs"), decimal_groups()).expect("write Unicode decimal group starts");
  fs::write(dir.join("casing.rs"), case_tables()).expect("write Unicode case tables");
  fs::write(dir.join("properties.rs"), properties()).expect("write Unicode character properties");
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
  use unicode_case_mapping::{UNICODE_VERSION, to_lowercase, to_titlecase, to_uppercase};
  assert_eq!(UNICODE_VERSION, (16, 0, 0));
  let mut out = String::new();
  mapping(&mut out, "UPPER", to_uppercase);
  mapping(&mut out, "LOWER", to_lowercase);
  mapping(&mut out, "TITLE", to_titlecase);
  casefold(&mut out);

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

fn casefold(out: &mut String) {
  // Unicode lists the mappings in ascending scalar order. Use the
  // default full mappings and skip both simple-only and Turkic entries.
  let data = include_str!("data/CaseFolding-16.0.0.txt");
  let mut folds = data
    .lines()
    .filter_map(|line| {
      let spec = line.split('#').next()?.trim();
      if spec.is_empty() {
        return None;
      }
      let mut fields = spec.split(';').map(str::trim);
      let point = |s| u32::from_str_radix(s, 16).expect("hexadecimal code point");
      let ch = point(fields.next().unwrap());
      match fields.next().unwrap() {
        "S" | "T" => return None,
        "C" | "F" => (),
        _ => panic!("unknown Unicode folding status"),
      }
      let mut mapped = [0; 3];
      for (i, cp) in fields.next().unwrap().split_whitespace().enumerate() {
        mapped[i] = point(cp);
      }
      Some((ch, mapped))
    })
    .peekable();
  mapping(out, "FOLD", |ch| {
    folds
      .next_if(|(cp, _)| *cp == ch as u32)
      .map_or([0; 3], |(_, mapped)| mapped)
  });
  assert!(folds.next().is_none());
}

fn mapping<const N: usize>(
  out: &mut String,
  name: &str,
  mut convert: impl FnMut(char) -> [u32; N],
) {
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

// The Numeric_Type property includes letters with numeric values and
// distinguishes superscripts and subscripts from decimal digits.
fn properties() -> String {
  use GeneralCategory::*;
  use flags::*;

  let mut bits = vec![0u16; 0x110000];
  for line in include_str!("data/DerivedNumericType-16.0.0.txt").lines() {
    let spec = line.split('#').next().unwrap().trim();
    if spec.is_empty() {
      continue;
    }
    let (range, kind) = spec.split_once(';').expect("Unicode numeric property");
    let range = range.trim();
    let (low, high) = range.split_once("..").unwrap_or((range, range));
    let point = |s| usize::from_str_radix(s, 16).expect("hexadecimal code point");
    let value = match kind.trim() {
      "Decimal" => DECIMAL | DIGIT | NUMERIC,
      "Digit" => DIGIT | NUMERIC,
      "Numeric" => NUMERIC,
      _ => panic!("unexpected Unicode numeric property"),
    };
    bits[point(low)..=point(high)].fill(value);
  }

  for (flag, class) in [
    (LOWERCASE, property(r"\p{Lowercase}")),
    (UPPERCASE, property(r"\p{Uppercase}")),
    (IDENT_START, property(r"\p{XID_Start}")),
    (IDENT_CONTINUE, property(r"\p{XID_Continue}")),
  ] {
    for range in class.ranges() {
      for value in &mut bits[range.start() as usize..=range.end() as usize] {
        *value |= flag;
      }
    }
  }

  // Python also accepts an underscore in the first position.
  bits[b'_' as usize] |= IDENT_START;

  for ch in '\0'..=char::MAX {
    let value = &mut bits[ch as usize];
    let category = get_general_category(ch);
    assert_eq!(*value & DECIMAL != 0, category == DecimalNumber);
    if category == TitlecaseLetter {
      *value |= TITLECASE;
    }
    assert!((*value & CASED).count_ones() <= 1);
    if matches!(
      category,
      UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter
    ) {
      *value |= LETTER;
    }
    if ch == ' '
      || !matches!(
        category,
        Control
          | Format
          | Unassigned
          | PrivateUse
          | Surrogate
          | SpaceSeparator
          | LineSeparator
          | ParagraphSeparator
      )
    {
      *value |= PRINTABLE;
    }
  }

  // Store one word per change in properties. Leave surrogates at zero
  // so the compiler can also recover disjoint scalar ranges.
  let mut changes = Vec::new();
  for (point, &flags) in bits.iter().enumerate() {
    if point == 0 || bits[point - 1] != flags {
      changes.push(((point as u32) << FLAG_BITS) | u32::from(flags));
    }
  }
  format!("&{changes:?}\n")
}
