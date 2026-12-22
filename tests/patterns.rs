use goolang::Package;

#[test]
fn every_subset_of_boolean_pair_patterns_agrees_with_enumeration() {
  // Generate each possible pattern and calculate which of the four
  // actual inputs it accepts without using the compiler's test plan.
  let vals = [Some(true), Some(false), None];
  let mut patterns = vec![];
  for x in vals {
    for y in vals {
      let show = |v: Option<bool>| v.map_or("_".into(), |b| b.to_string());
      let mut accepts = 0u8;
      for n in 0..4 {
        if x.is_none_or(|x| x == (n & 1 != 0)) && y.is_none_or(|y| y == (n & 2 != 0)) {
          accepts |= 1 << n;
        }
      }
      patterns.push((format!("({}, {})", show(x), show(y)), accepts));
    }
  }
  for subset in 0..1 << patterns.len() {
    let mut covered = 0u8;
    let mut redundant = None;
    let mut alternatives = Vec::new();
    let mut source = String::from("fn f(pair: (bool, bool)) { match pair { ");
    for (i, (pattern, accepts)) in patterns.iter().enumerate() {
      if subset & (1 << i) == 0 {
        continue;
      }
      if accepts & !covered == 0 && redundant.is_none() {
        redundant = Some(source.len());
      }
      covered |= accepts;
      alternatives.push(pattern.as_str());
      source.push_str(&format!("{pattern} => (), "));
    }
    source.push_str("} }");
    if !alternatives.is_empty() {
      let binding = format!(
        "fn f(pair: (bool, bool)) {{ let {} = pair; }}",
        alternatives.join(" | ")
      );
      let succeeds = Package::single(&binding).check().is_ok();
      assert_eq!(
        succeeds,
        covered == 0b1111 && redundant.is_none(),
        "{binding}"
      );
    }
    let pkg = Package::single(source.clone());
    let result = pkg.check();
    if let Some(offset) = redundant {
      let err = result.unwrap_err();
      assert_eq!(err.message, "unreachable match arm", "{source}");
      assert_eq!(err.span.start, offset, "{source}");
    } else if covered != 0b1111 {
      let err = result.unwrap_err();
      assert!(err.message.contains("non-exhaustive"), "{source}: {err}");
    } else {
      result.unwrap_or_else(|err| panic!("{source}: {}", pkg.render(&err)));
    }
  }
}

#[test]
fn missing_witnesses_use_declared_shapes_and_typed_members() {
  for (ty, arms, missing) in [
    (
      "(bool, bool)",
      "(true, _) => (), (_, false) => ()",
      "(false, true)",
    ),
    (
      "Option<(bool, bool)>",
      "Option::None => (), Option::Some((true, _)) => (), Option::Some((_, false)) => ()",
      "Option::Some((false, true))",
    ),
    (
      "Point<bool>",
      "Point { up: false, .. } => (), Point { right: true, .. } => ()",
      "Point { right: false, up: true }",
    ),
    (
      "Option<Point<bool>>",
      "Option::None => (), Option::Some(Point { up: false, .. }) => ()",
      "Option::Some(Point { up: true, .. })",
    ),
    ("(bool,)", "(false,) => ()", "(true,)"),
    (
      "(bool, str)",
      "(true, _) => (), (false, \"ok\") => ()",
      "(false, _)",
    ),
    (
      "Wrap<bool>",
      "Wrap::A(true, _) => (), Wrap::B => ()",
      "Wrap::A(false, _)",
    ),
    ("bool | None", "true: bool => (), None => ()", "false: bool"),
    (
      "Option<bool | None>",
      "Option::Some(None) => (), Option::Some(false: bool) => (), Option::None => ()",
      "Option::Some(true: bool)",
    ),
    (
      "Wrap<bool>",
      "Wrap::B => (), Wrap::A(_, _) if true => ()",
      "Wrap::A(_, _)",
    ),
    (
      "Option<Chain>",
      "Option::None => (), Option::Some(Chain::Done) => ()",
      "Option::Some(Chain::Next(_))",
    ),
  ] {
    let source = format!(
      "struct Point<T> {{ right: T, up: T }}
      enum Wrap<T> {{ A(T, T), B }}
      enum Chain {{ Next(Chain), Done }}
      fn f(x: {ty}) {{ match x {{ {arms} }} }}"
    );
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert_eq!(
      err.message,
      format!("non-exhaustive match, missing `{missing}`"),
      "{}",
      pkg.render(&err)
    );
    assert!(err.help.is_some());
  }
}

#[test]
fn earlier_arms_can_jointly_cover_a_later_pattern() {
  for (ty, arms) in [
    (
      "(bool, bool)",
      "(true, true) => (), (true, false) => (), (true, _) => ()",
    ),
    (
      "Option<bool>",
      "Option::Some(true) => (), Option::Some(false) => (), Option::Some(_) if false => ()",
    ),
    (
      "(bool, str)",
      "(true, _) => (), (false, \"n\") => (), (_, \"n\") => ()",
    ),
    (
      "Option<float>",
      "Option::Some(-0.0) => (), Option::Some(0.0) => ()",
    ),
    ("(int, bool)", "(3, _) => (), (3n, true) => ()"),
    (
      "(bool | None, bool)",
      "(None, true) => (), (None, false) => (), (_: None, _) => ()",
    ),
    (
      "Wrap",
      "Data { b: true, a: false } => (), Data { a: false, b: true } => ()",
    ),
  ] {
    let source = format!(
      "struct Data {{ a: bool, b: bool }}
      type Wrap = Data;
      fn f(x: {ty}) {{ match x {{ {arms}, _ => () }} }}"
    );
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, "unreachable match arm", "{}", pkg.render(&err));
  }
}

#[test]
fn nested_patterns_must_follow_the_projected_type() {
  for (ty, pattern, error) in [
    (
      "Option<bool>",
      "Option::Some(4)",
      "incompatible pattern for bool",
    ),
    (
      "Option<(bool, bool)>",
      "Option::Some((true, 4))",
      "incompatible pattern for bool",
    ),
    (
      "Option<(bool, bool)>",
      "Option::Some((true,))",
      "tuple has 2 fields",
    ),
    (
      "Option<str>",
      "Option::Some(s: str)",
      "typed pattern requires a union",
    ),
    ("Option<str | bool>", "Option::Some(1: int)", "not a member"),
    (
      "Result<Option<int>, i32>",
      "Result::Ok(Option::Some(0, 1))",
      "expected 1 binding",
    ),
    (
      "Option<Option<i32>>",
      "Option::Some(Result::Err(_))",
      "expected Option<i32>",
    ),
  ] {
    let source = format!("fn f(x: {ty}) {{ match x {{ {pattern} => (), _ => () }} }}");
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains(error), "{}", pkg.render(&err));
  }
}

#[test]
fn wide_patterns_do_not_recurse_over_sibling_fields() {
  let count = 1500;
  let ty = vec!["bool"; count].join(", ");
  let full = vec!["true"; count].join(", ");
  let src = format!("fn f(xs: ({ty})) {{ match xs {{ ({full}) => (), _ => () }} }}");
  let pkg = Package::single(src);
  pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
}

#[test]
fn pathological_combinations_have_a_work_limit() {
  // Each pair permits either equal assignment, so the last column
  // would be checked separately for 2^20 different combinations.
  let pairs = 20;
  let cols = 2 * pairs + 1;
  let ty = vec!["bool"; cols].join(", ");
  let mut source = format!("fn f(p: ({ty})) {{ match p {{ ");
  for i in 0..=pairs {
    for (a, b) in [("true", "false"), ("false", "true")] {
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
  let pkg = Package::single(source);
  let err = pkg.check().unwrap_err();
  assert_eq!(err.message, "match coverage limit exceeded");
  assert!(err.help.is_some());
}

#[test]
fn conditional_bindings_must_be_refutable_well_typed_and_local() {
  for (body, message) in [
    ("if let n = 2 {}", "always matches"),
    ("while let _ = xs.get(0) {}", "always matches"),
    ("if let (a, _) = (0, 1) {}", "always matches"),
    (
      "while let Single::Value(x) = Single::Value(3) {}",
      "always matches",
    ),
    ("if let None = None {}", "always matches"),
    (
      "if let Option::Some(n) = xs.get(0) {} else { println(n); }",
      "unknown name `n`",
    ),
    (
      "if let Option::Some(n) = xs.get(0) {} println(n);",
      "unknown name `n`",
    ),
    (
      "while let Option::Some(n) = xs.get(0) { break; } println(n);",
      "unknown name `n`",
    ),
    (
      "while let Option::Some(n) = xs.get(n) { break; }",
      "unknown name `n`",
    ),
    ("if let Option::Some(x) = xs.get(0) { x = 2; }", "immutable"),
    ("if let Option::Some(0) = xs.get(0) { 3 }", "expected None"),
    (
      "while let Option::Some(x) = xs.get(0) { x }",
      "expected None",
    ),
    (
      "let a = if let Option::Some(i) = xs.get(0) { i } else { false };",
      "expected i32",
    ),
    (
      "while let Option::Some(true) = xs.get(0) {}",
      "incompatible pattern",
    ),
    (
      "if let Option::Some((x, x)) = Option::Some((0, 2)) {}",
      "duplicate pattern binding",
    ),
    ("if let n: i32 = 1 {}", "typed pattern requires a union"),
    ("if let Option::Some(n) xs.get(0) {}", "expected `=`"),
  ] {
    let pkg = Package::single(format!(
      "enum Single {{ Value(i32) }}
      fn f(xs: [i32]) {{ {body} }}"
    ));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    if message == "always matches" {
      assert!(err.help.is_some());
    }
  }
}

#[test]
fn let_else_rejects_fallthrough_bad_patterns_and_invalid_scope() {
  let prefix = "let Option::Some(x) = xs.get(0) else ";
  for (body, message) in [
    ("{};", "must exit on every path"),
    ("{ println(0); };", "must exit on every path"),
    ("{ 42 };", "must exit on every path"),
    ("{ if flag { return; } };", "must exit on every path"),
    (
      "{ match flag { true => { return; }, _ => () } };",
      "must exit on every path",
    ),
    ("{ println(x); return; };", "unknown name `x`"),
    ("{ break; };", "loop control outside a loop"),
    ("{ continue; };", "loop control outside a loop"),
    ("{ return; } println(x);", "expected `;`"),
    ("return;", "expected `{`"),
    ("{ return; }; x = 0;", "immutable"),
    ("{ return; println(0); };", "unreachable statement"),
  ] {
    let source = format!("fn f(xs: [i32], flag: bool) {{ {prefix}{body} }}");
    let pkg = Package::single(source.clone());
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{source}: {}",
      pkg.render(&err)
    );
    if message == "must exit on every path" {
      assert_eq!(
        err.span.start,
        source.find("else ").unwrap() + "else ".len()
      );
      assert!(err.help.is_some());
    }
  }
  for (declaration, message) in [
    ("let (a, _) = (0, 1)", "always matches"),
    ("let n: i32 = 1", "typed pattern requires a union"),
    ("let n: str = v", "is not a member"),
    (
      "let Option::Some((n, n)) = Option::Some((1, 2))",
      "duplicate pattern binding",
    ),
    ("let Option::Some(n) = [1].get(n)", "unknown name `n`"),
  ] {
    let pkg = Package::single(format!(
      "fn f(v: int | bool) {{ {declaration} else {{ return; }}; }}"
    ));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{declaration}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn alternatives_require_the_same_names_types_and_mutability_in_every_path() {
  for (pattern, message) in [
    ("E::A(x) | E::B(y)", "does not bind `x`"),
    (
      "E::A(_) | E::B(y)",
      "first pattern alternative does not bind `y`",
    ),
    ("E::A(mut x) | E::B(x)", "same mutability"),
    ("E::A(x) | E::C(x)", "has type str, expected i32"),
    ("E::D((x, _) | (_, y))", "does not bind `x`"),
    ("E::D((x, x) | (_, x))", "duplicate pattern binding `x`"),
    (
      "E::D((x, 1 | x))",
      "first pattern alternative does not bind `x`",
    ),
    ("E::D((x, _) | (x, x))", "duplicate pattern binding `x`"),
  ] {
    let src = format!(
      "enum E {{ A(i32), B(i32), C(str), D((i32, i32)) }}
      fn test(v: E) {{ if let {pattern} = v {{}} }}"
    );
    let pkg = Package::single(src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{pattern}: {}",
      pkg.render(&err)
    );
    assert!(err.previous.is_some(), "{}", pkg.render(&err));
  }
}

#[test]
fn alternative_diagnostics_distinguish_partial_and_whole_redundancy() {
  for (ty, arms, message, at) in [
    (
      "bool",
      "true | true => (), false => ()",
      "unreachable pattern alternative",
      "true =>",
    ),
    (
      "bool",
      "true => (), false | true => ()",
      "unreachable pattern alternative",
      "true =>",
    ),
    (
      "bool",
      "true | false => (), _ => ()",
      "unreachable match arm",
      "_ =>",
    ),
    (
      "bool",
      "true => (), false => (), false | true => ()",
      "unreachable match arm",
      "false |",
    ),
    (
      "i32",
      "2 | 3 if true => (), 2 | 3 | 3 => (), _ => ()",
      "unreachable pattern alternative",
      "3 =>",
    ),
    (
      "i32",
      "1 | 2 | 1 if true => (), _ => ()",
      "unreachable pattern alternative",
      "1 if",
    ),
    (
      "float",
      "-0.0 | 0.0 => (), _ => ()",
      "unreachable pattern alternative",
      "0.0 =>",
    ),
    (
      "Option<i32>",
      "Option::Some(1 | 1) => (), _ => ()",
      "unreachable pattern alternative",
      "1)",
    ),
    (
      "Option<bool>",
      "Option::Some(true | false) => ()",
      "non-exhaustive match, missing `Option::None`",
      "v {",
    ),
    (
      "bool",
      "false | true if true => ()",
      "non-exhaustive match",
      "v {",
    ),
    ("i32", "1 | 2 => ()", "non-exhaustive match", "v {"),
  ] {
    let src = format!("fn f(v: {ty}) {{ match v {{ {arms} }} }}");
    let pkg = Package::single(src.clone());
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{arms}: {}",
      pkg.render(&err)
    );
    assert_eq!(
      err.span.start,
      src.rfind(at).unwrap(),
      "{arms}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn alternative_conditions_must_be_refutable_and_scoped() {
  for (body, message) in [
    ("if let true | false = flag {}", "always matches"),
    (
      "let false | true = flag else { return; };",
      "always matches",
    ),
    (
      "while let Option::Some(_) | Option::None = item {}",
      "always matches",
    ),
    (
      "[i for i in 0..2 if let true | false = flag];",
      "always matches",
    ),
    ("let 0 | 1 = 0;", "can fail to match"),
    ("for 0 | 1 in [0, 1] {}", "can fail to match"),
    (
      "if let (true, a) | (false, a) = (flag, 1) {}",
      "always matches",
    ),
    ("if let 0 | 1 | 0 = 1 {}", "unreachable pattern alternative"),
    (
      "if let (true, a) | (false, a) = (1, 2) {}",
      "incompatible pattern",
    ),
    (
      "if let (0, a) | (a, 1) = (1, 2) {} println(a);",
      "unknown name `a`",
    ),
    ("if let (0, a) | (a, 1) = (1, 2) { a = 1; }", "immutable"),
    ("if let 1 | = 1 {}", "expected"),
    ("match flag { true | => () }", "expected"),
  ] {
    let pkg = Package::single(format!("fn f(flag: bool, item: Option<bool>) {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn independent_choice_groups_allow_covered_combinations_when_each_choice_is_useful() {
  // Check every earlier subset of the four inputs. The last arm has two
  // independent groups. A branch is useful iff an uncovered pair uses it.
  for covered in 0u8..16 {
    let mut src = "fn f(v: (bool, bool)) { match v { ".to_owned();
    for i in 0..4 {
      if covered & (1 << i) != 0 {
        src.push_str(&format!("({}, {}) => (), ", i & 1 != 0, i & 2 != 0));
      }
    }
    src.push_str("(true | false, false | true) => () } }");
    let pkg = Package::single(src);
    let result = pkg.check();
    if covered == 15 {
      assert_eq!(result.unwrap_err().message, "unreachable match arm");
    } else if [0b0101, 0b1010, 0b0011, 0b1100]
      .iter()
      .any(|mask| covered & mask == *mask)
    {
      assert_eq!(
        result.unwrap_err().message,
        "unreachable pattern alternative"
      );
    } else {
      result.unwrap_or_else(|e| panic!("{covered}: {}", pkg.render(&e)));
    }
  }
}

#[test]
fn coverage_limits_nested_products_before_materializing_them() {
  for width in [13, 100, 1500] {
    let ty = vec!["bool"; width].join(", ");
    let fields = vec!["true | false"; width].join(", ");
    let pkg = Package::single(format!(
      "fn f(v: ({ty})) {{ match v {{ ({fields}) => () }} }}"
    ));
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, "pattern alternative expansion limit exceeded");
    assert!(err.help.is_some());
  }
}

#[test]
fn alternative_guard_and_body_have_one_copy_across_independent_groups() {
  use goolang::ir::{Inst, Op};

  fn tally(code: &[Inst], calls: &mut usize, comparisons: &mut usize) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::Call(..)) => *calls += 1,
        Inst::Set(_, Op::Binary(..)) => *comparisons += 1,
        Inst::If(_, yes, no) => {
          tally(yes, calls, comparisons);
          tally(no, calls, comparisons);
        }
        _ => (),
      }
    }
  }
  let fields = 8;
  let inputs = vec!["i32"; fields].join(", ");
  let pattern = vec!["0 | 1"; fields].join(", ");
  let pkg = Package::single(format!(
    "
    fn test() -> bool {{ true }}
    fn body() -> i32 {{ 2 }}
    pub fn f(v: ({inputs})) -> i32 {{
      match v {{ ({pattern}) if test() => body(), _ => 0 }}
    }}
  "
  ));
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let f = program.functions.iter().find(|f| f.name == "f").unwrap();
  let (mut calls, mut comparisons) = (0, 0);
  tally(&f.body, &mut calls, &mut comparisons);
  assert_eq!(calls, 2);
  assert_eq!(comparisons, fields * 2);
}

#[test]
fn condition_chains_do_not_narrow_unknown_failure_paths() {
  for (source, expected) in [
    (
      "fn f(x: str | i32) -> str { if let [ok] = [true] && x is str { x } else { str(x + 1) } }",
      "invalid operands for Add: i32 | str and i32",
    ),
    (
      "fn f(x: str | i32) -> i32 { if let [ok] = [true] && x is str { return x.len(); } x }",
      "expected i32, found i32 | str",
    ),
    (
      "fn f(x: str | i32) -> str { if x is str && let [v] = [x] {} else { return \"\"; } x }",
      "expected str, found i32 | str",
    ),
    (
      "fn f(x: str | i32) -> i32 { if x is str && let [n] = [x] { return n.len(); } x }",
      "expected i32, found i32 | str",
    ),
    (
      "fn f(x: str | i32) { let mut y = x; if y is str && let [a] = [y] { println(a.len()); } }",
      "expected a sequence, found i32 | str",
    ),
    (
      "fn f(x: Option<i32>) -> str { if let Option::Some(n) = x && n > 0 { \"ok\" } else { n } }",
      "unknown name `n`",
    ),
    (
      "fn f(x: Option<i32>) -> i32 { if let Option::Some(n) = x && n > 0 { 1 } else { \"zero\" } }",
      "expected i32, found str",
    ),
    (
      "fn f(x: Option<i32>) -> i32 { if let Option::Some(n) = x && n > 0 { return n; } n }",
      "unknown name `n`",
    ),
    (
      "fn f(v: Option<i32>) { if let Option::Some(n) = v && n > 2 {} else if let [m] = [n] && m > 1 {} }",
      "unknown name `n`",
    ),
    (
      "fn f(v: Option<i32>) { if let Option::Some(n) = v && let [s] = [n] && s > 1 { return; } else { return; } println(17); }",
      "unreachable statement",
    ),
    (
      "fn f() -> i32 { let x = if let [n] = [1] && n > 0 { \"ok\" } else { 3 }; 0 }",
      "expected str, found i32",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source} should report {expected:?}\n{}",
      pkg.render(&err)
    );
  }
}

#[test]
fn condition_chains_emit_one_fallback_and_keep_tests_at_constant_depth() {
  use goolang::ir::{Inst, Op};

  fn visit(code: &[Inst], depth: usize, calls: &mut [usize]) {
    assert!(
      depth < 4,
      "test depth should be independent of chain length"
    );
    for inst in code {
      match inst {
        Inst::Set(_, Op::Call(target, _)) => calls[*target] += 1,
        Inst::If(_, yes, no) => {
          visit(yes, depth + 1, calls);
          visit(no, depth + 1, calls);
        }
        _ => (),
      }
    }
  }

  let count = 48;
  let tests = vec!["let Option::Some(n) = next(n)"; count].join(" && ");
  for body in [
    format!("if {tests} {{ done(n) }} else {{ fallback(n) }}"),
    format!("match n {{ n if {tests} => done(n), _ => fallback(n) }}"),
  ] {
    let pkg = Package::single(format!(
      "
    pub fn start(n: i32) -> i32 {{ {body} }}
    fn next(n: i32) -> Option<i32> {{ Option::Some(n + 1) }}
    fn done(n: i32) -> i32 {{ n }}
    fn fallback(n: i32) -> i32 {{ -n }}
    "
    ));
    let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    let id = |name| {
      program
        .functions
        .iter()
        .position(|f| f.name == name)
        .unwrap()
    };
    let mut calls = vec![0; program.functions.len()];
    visit(&program.functions[id("start")].body, 0, &mut calls);
    assert_eq!(calls[id("next")], count);
    assert_eq!(calls[id("done")], 1);
    assert_eq!(calls[id("fallback")], 1);
  }
}

#[test]
fn whole_bindings_share_traversal_tuples_and_input_evaluation() {
  use goolang::ir::{Inst, Op};

  fn tally(code: &[Inst], calls: &mut usize, tuples: &mut usize) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::Call(..)) => *calls += 1,
        Inst::Set(_, Op::Pack(..)) => *tuples += 1,
        Inst::Loop(body) => tally(body, calls, tuples),
        Inst::If(_, yes, no) => {
          tally(yes, calls, tuples);
          tally(no, calls, tuples);
        }
        _ => (),
      }
    }
  }

  let pkg = Package::single(
    "
    fn count() -> i32 { 4 }
    pub fn projected() {
      for a @ b @ (_, c @ d @ (x, y)) in range(count()).zip(range(5)).enumerate() {
        println(a, b, c, d, x, y);
      }
    }
    pub fn matched() {
      if let [a @ b @ (_, c @ d @ (x, y)), ..] = range(count()).zip(range(5)).enumerate() {
        println(a, b, c, d, x, y);
      }
    }
  ",
  );
  let ir = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  for name in ["projected", "matched"] {
    let function = ir.functions.iter().find(|f| f.name == name).unwrap();
    let (mut calls, mut tuples) = (0, 0);
    tally(&function.body, &mut calls, &mut tuples);
    assert_eq!(calls, 1, "{name}");
    assert_eq!(tuples, 2, "{name}");
  }
}

#[test]
fn unconditional_patterns_reject_gaps_and_inconsistent_bindings_at_the_source() {
  for (src, expected, at) in [
    (
      "enum Id { V(i32) } fn f(Id::V(1): Id) {}",
      "this pattern can fail",
      "1",
    ),
    (
      "enum Id { V(i32) } fn f(Id::V(a, b): Id) {}",
      "expected 1 binding",
      "Id::V(a, b)",
    ),
    (
      "enum Id { V(i32) } fn f(Id::Missing(n): Id) {}",
      "no variant",
      "Missing",
    ),
    (
      "enum Id { V(i32) } fn f(Id::V(n): i32) {}",
      "expected i32",
      "Id",
    ),
    (
      "fn f(Result::Ok(n) | Result::Err(n): Result<str, i32>) {}",
      "expected str",
      "n",
    ),
    (
      "fn f(Result::Ok(n) | Result::Err(_): Result<str, i32>) {}",
      "does not bind",
      "Result::Err(_)",
    ),
    (
      "fn f(Result::Ok(n) | Result::Err(mut n): Result<i32, i32>) {}",
      "parameters are immutable",
      "n",
    ),
    (
      "fn f((true, _) | (false, mut _): (bool, i32)) {}",
      "parameters are immutable",
      "_",
    ),
    (
      "fn f() { let g = ((true, _) | (false, mut _): (bool, i32)) => 0; }",
      "lambda parameters are immutable",
      "_",
    ),
    (
      "fn f() { let g = ([] | [..mut _, _]: [i32]) => 0; }",
      "lambda parameters are immutable",
      "_",
    ),
    (
      "fn f((true, x) | (false, x): (bool, i32), x: i32) {}",
      "duplicate parameter",
      "x",
    ),
    (
      "fn f(v: (bool, i32)) { let (true, n) | (false, mut n) = v; }",
      "same mutability",
      "n",
    ),
    (
      "fn f(v: bool) { let true | true = v; }",
      "unreachable pattern alternative",
      "true",
    ),
    (
      "fn f(v: i32) { let x @ ..0 | x @ 1.. = v; }",
      "pattern can fail",
      "x @ ..0 | x @ 1..",
    ),
    (
      "fn f(v: int) { let x @ ..=2147483647 = v; }",
      "pattern can fail",
      "..=2147483647",
    ),
    (
      "fn f(v: None | i32) { let None = v; }",
      "pattern can fail",
      "None",
    ),
    (
      "fn f(v: Result<i32, i32>) { let Result::Ok(x) | Result::Err(x) = v else { return; }; }",
      "always matches",
      "Result::Ok(x) | Result::Err(x)",
    ),
    (
      "fn f(v: [i32]) { let [] | [_, _] = v; }",
      "pattern can fail",
      "[] | [_, _]",
    ),
    (
      "fn f(v: Option<i32>) { let Option::Some(n) = v; }",
      "pattern can fail",
      "Option::Some(n)",
    ),
    (
      "fn f(v: (i32, i32)) { let (n, n) | (n, _) = v; }",
      "duplicate pattern binding",
      "n",
    ),
    (
      "fn f(v: i32) { let n @ 0 | n @ 2 = v; }",
      "pattern can fail",
      "n @ 0 | n @ 2",
    ),
    (
      "enum Tag { A(i32), B(str, i32) } fn use_tag(t @ (Tag::A(x) | Tag::B(_, x)): Tag) {} fn main() { use_tag(x: Tag::A(2)); }",
      "unknown argument",
      "x",
    ),
  ] {
    let pkg = Package::single(src);
    let error = pkg.check().unwrap_err();
    assert!(
      error.message.contains(expected),
      "{src}\n{}",
      pkg.render(&error)
    );
    assert_eq!(&src[error.span.start..error.span.end], at, "{src}");
  }
}

#[test]
fn a_shared_projection_needs_no_tag_test_or_extra_copy_of_the_body() {
  use goolang::ir::{Inst, Op};

  let pkg = Package::single(
    "
    enum Id { Code(i32) }

    pub fn unwrap(Id::Code(value): Id) -> i32 { value }
    pub fn payload(Result::Ok(x) | Result::Err(x): Result<i32, i32>) -> i32 { x }
    pub fn branch(v: (i32, i32)) -> i32 {
      let (0 | 1, n) | (n, _) = v;
      n
    }
    ",
  );
  let p = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let body = |name: &str| &p.functions.iter().find(|f| f.name == name).unwrap().body;
  for name in ["unwrap", "payload"] {
    assert!(
      matches!(
        body(name).as_slice(),
        [Inst::Set(reg, Op::Field(1, 1)), Inst::Return(out)] if reg == out
      ),
      "{name}: {:?}",
      body(name)
    );
  }
  assert!(body("branch").iter().any(|i| matches!(i, Inst::If(..))));
}

#[test]
fn unconditional_bindings_observe_coverage_limits_in_every_position() {
  let fields = vec!["true | false"; 13].join(", ");
  let ty = vec!["bool"; 13].join(", ");
  for src in [
    format!("fn f(v: ({ty})) {{ let ({fields}) = v; }}"),
    format!("fn f(({fields}): ({ty})) {{}}"),
    format!("fn f(xs: [({ty})]) {{ for ({fields}) in xs {{}} }}"),
    format!("fn f(xs: [({ty})]) {{ let ys = [1 for ({fields}) in xs]; }}"),
    format!("fn f(xs: [({ty})]) {{ xs.map((({fields})) => 1); }}"),
  ] {
    let error = Package::single(src).check().unwrap_err();
    assert_eq!(
      error.message,
      "pattern alternative expansion limit exceeded"
    );
    assert!(error.help.is_some());
  }
}
