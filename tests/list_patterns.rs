use goolang::Package;

type Pattern<T> = (&'static str, fn(&[T]) -> bool);

// For these shapes, the enumerated lengths include at least one past
// every exact length and all possible prefix/suffix overlaps. Each bit
// represents a concrete input, classified by independent Rust patterns.
fn compare_coverage<T>(ty: &str, subjects: &[Vec<T>], patterns: &[Pattern<T>]) {
  assert!(subjects.len() < 64);
  let universe = (1u64 << subjects.len()) - 1;
  let accepts: Vec<u64> = patterns
    .iter()
    .map(|(_, test)| {
      subjects
        .iter()
        .enumerate()
        .fold(0, |bits, (i, v)| bits | (u64::from(test(v)) << i))
    })
    .collect();
  for mask in 0..1usize << patterns.len() {
    let mut source = format!("fn classify(xs: {ty}) {{ match xs {{ ");
    let mut covered = 0;
    let mut redundant = None;
    for i in 0..patterns.len() {
      let index = (i + mask % patterns.len()) % patterns.len();
      if mask & (1 << index) == 0 {
        continue;
      }
      if accepts[index] & !covered == 0 {
        redundant.get_or_insert(source.len());
      }
      covered |= accepts[index];
      source.push_str(patterns[index].0);
      source.push_str(" => (), ");
    }
    source.push_str("} }");
    let pkg = Package::single(source.clone());
    let result = pkg.check();
    if let Some(offset) = redundant {
      let error = result.unwrap_err();
      assert_eq!(error.message, "unreachable match arm", "{source}");
      assert_eq!(error.span.start, offset, "{source}");
    } else if covered != universe {
      let error = result.expect_err(&source);
      assert!(
        error.message.contains("non-exhaustive"),
        "{source}: {error}"
      );
    } else {
      result.unwrap_or_else(|e| panic!("{source}: {}", pkg.render(&e)));
    }
  }
}

fn lists(width: usize) -> Vec<Vec<bool>> {
  (0..=width)
    .flat_map(|n| (0..1 << n).map(move |mask| (0..n).map(|i| mask & (1 << i) != 0).collect()))
    .collect()
}

#[test]
fn exact_and_variable_lengths_agree_with_all_short_boolean_lists() {
  compare_coverage(
    "[bool]",
    &lists(5),
    &[
      ("[]", |xs| xs.is_empty()),
      ("[true, ..]", |xs| matches!(xs, [true, ..])),
      ("[.., false]", |xs| matches!(xs, [.., false])),
      ("[_]", |xs| matches!(xs, [_])),
      ("[false, true]", |xs| matches!(xs, [false, true])),
      ("[false, .., true]", |xs| matches!(xs, [false, .., true])),
      ("[_, _, ..]", |xs| matches!(xs, [_, _, ..])),
      ("[true, false, ..]", |xs| matches!(xs, [true, false, ..])),
      ("[.., true, false]", |xs| matches!(xs, [.., true, false])),
      ("[_, .., false]", |xs| matches!(xs, [_, .., false])),
      ("[_, _]", |xs| matches!(xs, [_, _])),
    ],
  );
}

#[test]
fn nested_prefix_and_suffix_aliases_agree_with_concrete_values() {
  let inner = lists(2);
  let mut subjects = vec![vec![]];
  for a in &inner {
    subjects.push(vec![a.clone()]);
    for b in &inner {
      subjects.push(vec![a.clone(), b.clone()]);
    }
  }
  compare_coverage(
    "[[bool]]",
    &subjects,
    &[
      ("[]", |xs| xs.is_empty()),
      ("[[], ..]", |xs| xs.first().is_some_and(Vec::is_empty)),
      ("[.., []]", |xs| xs.last().is_some_and(Vec::is_empty)),
      ("[[true, ..], ..]", |xs| {
        xs.first().and_then(|v| v.first()) == Some(&true)
      }),
      ("[.., [.., false]]", |xs| {
        xs.last().and_then(|v| v.last()) == Some(&false)
      }),
      ("[[false]]", |xs| xs == [vec![false]]),
      ("[_]", |xs| matches!(xs, [_])),
      ("[_, .., _]", |xs| xs.len() >= 2),
      (
        "[[false, ..], .., [true, ..]]",
        |xs| matches!(xs, [a, .., b] if a.first() == Some(&false) && b.first() == Some(&true)),
      ),
      ("[.., [_, ..]]", |xs| {
        xs.last().is_some_and(|v| !v.is_empty())
      }),
    ],
  );
}

#[test]
fn list_patterns_require_lists_and_bind_only_in_successful_scopes() {
  for (body, message) in [
    ("if let [x, ..x] = [1] {}", "duplicate pattern binding `x`"),
    (
      "if let [..4] = [1] {}",
      "expected a rest binding name after `..`",
    ),
    (
      "if let [..mut] = [1] {}",
      "expected a rest binding name after `..`",
    ),
    ("let [a, ..] = [1];", "this pattern can fail to match"),
    ("for [x] in [[1]] {}", "this pattern can fail to match"),
    (
      "let xs = [x for [x] in [[1]]];",
      "this pattern can fail to match",
    ),
    (
      "let [..t] = [2] else { return; };",
      "this pattern always matches",
    ),
    ("let mut [x] = [2];", "put `mut` before each mutable name"),
    ("if let [true] = [1] {}", "incompatible pattern for i32"),
    ("if let [x] = \"a\" {}", "expected a list, found str"),
    ("if let [..] = b\"abc\" {}", "expected a list, found bytes"),
    ("if let [..] = range(2) {}", "expected a list, found range"),
    (
      "if let [..] = bytearray(b\"abc\") {}",
      "expected a list, found bytearray",
    ),
    (
      "if let [x, ..] | [..x, _] = [1] {}",
      "has type [i32], expected i32",
    ),
    ("if let [_, ..mut t] | [..t, _] = [1] {}", "same mutability"),
    (
      "if let [] | [_, ..] = [1] {}",
      "this pattern always matches",
    ),
    (
      "if let [_, ..tail] = [2] { tail = [4]; }",
      "cannot assign to immutable `tail`",
    ),
    (
      "if let [_, ..tail] = [2] {} println(tail);",
      "unknown name `tail`",
    ),
    (
      "let [_, ..tail] = [2] else { println(tail); return; };",
      "unknown name `tail`",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn misplaced_rests_and_redundant_alternatives_report_the_offending_span() {
  let source = "fn f(xs: [i32]) { if let [..head, 0, ..tail] = xs {} }";
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "a list pattern can have only one `..`");
  assert_eq!(err.span.start, source.rfind("..").unwrap());
  assert_eq!(err.previous.unwrap().start, source.find("..").unwrap());

  let source =
    "fn f(xs: [bool]) { match xs { [true, ..] => (), [.., false] | [_] => (), _ => () } }";
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "unreachable pattern alternative");
  assert_eq!(err.span.start, source.find("[_]").unwrap());
}

#[test]
fn missing_examples_use_the_first_uncovered_length_and_shared_positions() {
  for (ty, arms, missing) in [
    ("[i32]", "[_, ..] => ()", "[]"),
    (
      "[bool]",
      "[true, ..] => (), [.., false] => (), [] => ()",
      "[false, true]",
    ),
    (
      "[[bool]]",
      "[] => (), [[], ..] => (), [[true, ..], ..] => ()",
      "[[false]]",
    ),
    (
      "Option<[bool]>",
      "Option::None => (), Option::Some([]) => (), Option::Some([.., true]) => ()",
      "Option::Some([false])",
    ),
    (
      "[bool] | None",
      "None => (), []: [bool] => (), [false, ..]: [bool] => ()",
      "[true]: [bool]",
    ),
    (
      "[bool]",
      "[] => (), [true, ..] if true => (), [false, ..] => ()",
      "[true]",
    ),
  ] {
    let src = format!("fn f(x: {ty}) {{ match x {{ {arms} }} }}");
    let pkg = Package::single(src);
    let err = pkg.check().unwrap_err();
    assert_eq!(
      err.message,
      format!("non-exhaustive match, missing `{missing}`"),
      "{}",
      pkg.render(&err)
    );
  }
}

#[test]
fn a_wide_suffix_does_not_recurse_over_siblings() {
  let fields = vec!["true"; 1500].join(", ");
  let pkg = Package::single(format!(
    "fn f(xs: [bool]) {{ match xs {{ [.., {fields}] => (), _ => () }} }}"
  ));
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn overlapping_front_and_back_tests_respect_the_coverage_budget() {
  // The last arm needs to exclude all 2^20 possible assignments in which
  // every prefix element equals the corresponding suffix element.
  let pairs = 20;
  let mut source = String::from("fn f(xs: [bool]) { match xs { ");
  for i in 0..=pairs {
    for (a, b) in [("true", "false"), ("false", "true")] {
      let mut fields = vec!["_"; 2 * pairs + 1];
      fields[pairs] = "..";
      if i == pairs {
        fields.insert(pairs, a);
      } else {
        fields[i] = a;
        fields[i + pairs + 1] = b;
      }
      source.push_str(&format!("[{}] => (), ", fields.join(", ")));
    }
  }
  let last = vec!["_"; 2 * pairs + 1].join(", ");
  source.push_str(&format!("[{last}] => () }} }}"));
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "match coverage limit exceeded");
  assert!(err.help.is_some());
}

#[test]
fn only_named_rests_allocate_windows_or_slices() {
  use goo_runtime::Sequence;
  use goolang::ir::{Inst, Op};

  #[derive(Debug, Default, PartialEq)]
  struct Costs {
    loops: usize,
    lists: usize,
    packs: usize,
    slices: usize,
  }

  fn count(code: &[Inst], costs: &mut Costs) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::Sequence(Sequence::SliceList, _)) => costs.slices += 1,
        Inst::Set(_, Op::Pack(_)) => costs.packs += 1,
        Inst::Set(_, Op::ListWithCapacity(_)) => costs.lists += 1,
        Inst::If(_, yes, no) => {
          count(yes, costs);
          count(no, costs);
        }
        Inst::Loop(body) => {
          costs.loops += 1;
          count(body, costs);
        }
        _ => {}
      }
    }
  }

  let pkg = Package::single(concat!(
    include_str!("fixtures/list_patterns.goo"),
    "
    pub fn whole(xs: [i32]) -> [i32] { let [..items] = xs; items }
    pub fn ends(xs: [i32]) -> i32 {
      match xs { [a, .._, b] => a + b, [a, ..] => a, [] => 0 }
    }
  ",
  ));
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let costs = |name: &str| {
    let f = program.functions.iter().find(|f| f.name == name).unwrap();
    let mut totals = Costs::default();
    count(&f.body, &mut totals);
    totals
  };
  for name in ["whole", "ends", "span"] {
    assert_eq!(costs(name), Costs::default(), "{name}");
  }
  assert_eq!(costs("middle").slices, 1);
  // The empty fallback and the successful window each allocate one list.
  assert_eq!(
    costs("numbered"),
    Costs {
      loops: 1,
      lists: 2,
      packs: 1,
      slices: 0
    }
  );
}
