use goolang::Package;

// Each representative covers a different combination of comparisons or
// one of the two signed extremes. The second axis models a sibling field.
type Rule = (&'static str, fn(i32, bool) -> bool);

fn verify(ty: &str, prefix: &str, rules: &[Rule]) {
  let mut numbers = vec![i32::MIN, i32::MAX];
  numbers.extend(-5..=5);
  let values: Vec<_> = numbers
    .into_iter()
    .flat_map(|n| [(n, false), (n, true)])
    .collect();
  let full = (1u32 << values.len()) - 1;
  let masks: Vec<_> = rules
    .iter()
    .map(|(_, test)| {
      values
        .iter()
        .enumerate()
        .fold(0, |bits, (i, &(n, b))| bits | (u32::from(test(n, b)) << i))
    })
    .collect();
  for subset in 1..1 << rules.len() {
    let mut covered = 0;
    let mut redundant = None;
    let mut source = format!("fn test(v: {ty}) {{ match v {{ {prefix}");
    for (i, &(pat, _)) in rules.iter().enumerate() {
      if subset & (1 << i) == 0 {
        continue;
      }
      if masks[i] & !covered == 0 && redundant.is_none() {
        redundant = Some(source.len());
      }
      if !pat.contains(" if ") {
        covered |= masks[i];
      }
      source.push_str(&format!("{pat} => (), "));
    }
    source.push_str("} }");
    let pkg = Package::single(source.clone());
    let result = pkg.check();
    if let Some(offset) = redundant {
      let error = result.unwrap_err();
      assert_eq!(error.message, "unreachable match arm", "{source}");
      assert_eq!(error.span.start, offset, "{source}");
    } else if covered == full {
      result.unwrap_or_else(|e| panic!("{source}: {}", pkg.render(&e)));
    } else {
      let error = result.unwrap_err();
      let hole = error
        .message
        .strip_prefix("non-exhaustive match, missing `")
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or_else(|| panic!("{source}: {error}"));
      let (number, flag) = if ty.starts_with('(') {
        hole.trim_matches(['(', ')']).split_once(", ").unwrap()
      } else {
        (hole.trim_matches(['[', ']']), "_")
      };
      let possible = values.iter().enumerate().any(|(i, &(n, b))| {
        (number == "_" || number.parse() == Ok(n))
          && (flag == "_" || flag.parse() == Ok(b))
          && covered & (1 << i) == 0
      });
      assert!(possible, "{source}: {hole} cannot be an uncovered input");
    }
  }
}

#[test]
fn integer_arms_match_enumeration_on_both_integer_types() {
  let rules: &[Rule] = &[
    ("..-2", |n, _| n < -2),
    ("2", |n, _| n == 2),
    ("-1..=0", |n, _| (-1..=0).contains(&n)),
    ("-4..3 if true", |n, _| (-4..3).contains(&n)),
    ("3..", |n, _| n >= 3),
    ("0..2", |n, _| (0..2).contains(&n)),
    ("..=1", |n, _| n <= 1),
    ("-2..=-2", |n, _| n == -2),
    ("-3..=4", |n, _| (-3..=4).contains(&n)),
    ("_", |_, _| true),
  ];
  for ty in ["i32", "int"] {
    verify(ty, "", rules);
  }
}

#[test]
fn nested_integer_arms_preserve_sibling_constraints_and_guards() {
  let rules: &[Rule] = &[
    ("(..0, false)", |n, b| n < 0 && !b),
    ("(0.., true)", |n, b| n >= 0 && b),
    ("(1, false)", |n, b| n == 1 && !b),
    ("(-2..3, _) if false", |n, _| (-2..3).contains(&n)),
    ("(_, true)", |_, b| b),
    ("(..=0, _)", |n, _| n <= 0),
    ("(-2..2, false)", |n, b| (-2..2).contains(&n) && !b),
    ("(2.., _)", |n, _| n >= 2),
    ("(-1..=3, _)", |n, _| (-1..=3).contains(&n)),
    ("(_, false)", |_, b| !b),
  ];
  for ty in ["(i32, bool)", "(int, bool)"] {
    verify(ty, "", rules);
  }
}

#[test]
fn integer_arms_specialize_after_list_lengths() {
  verify(
    "[i32]",
    "[] => (), [_, _, ..] => (), ",
    &[
      ("[(..0)]", |n, _| n < 0),
      ("[2..]", |n, _| n >= 2),
      ("[0]", |n, _| n == 0),
      ("[..=1]", |n, _| n <= 1),
      ("[1..=3]", |n, _| (1..=3).contains(&n)),
      ("[-2..1] if true", |n, _| (-2..1).contains(&n)),
      ("[-1..]", |n, _| n >= -1),
      ("[1]", |n, _| n == 1),
      ("[_]", |_, _| true),
    ],
  );
}

#[test]
fn a_wide_interval_switch_with_overlapping_guards_stays_compact() {
  // An unbounded domain and thousands of gaps must work without
  // materializing all the values or duplicating earlier arms per guard.
  let mut source = String::from("fn f(n: int) { match n { ");
  for i in 0..3000 {
    source.push_str(&format!("{}..{} => (), ", i * 4, i * 4 + 2));
  }
  for _ in 0..256 {
    source.push_str("..5000 | 5000.. if false => (), ");
  }
  source.push_str("..0 => (), 0.. => () } }");
  let pkg = Package::single(source);
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn integer_partitions_count_toward_the_nested_coverage_limit() {
  let pairs = 20;
  let cols = 2 * pairs + 1;
  let ty = vec!["i32"; cols].join(", ");
  let mut source = format!("fn f(p: ({ty})) {{ match p {{ ");
  for i in 0..=pairs {
    for (a, b) in [("..0", "0.."), ("0..", "..0")] {
      let mut parts = vec!["_"; cols];
      if i == pairs {
        parts[cols - 1] = a;
      } else {
        parts[i] = a;
        parts[i + pairs] = b;
      }
      source.push_str(&format!("({}) => (), ", parts.join(", ")));
    }
  }
  source.push_str("} }");
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "match coverage limit exceeded");
  assert!(err.help.is_some());
}
