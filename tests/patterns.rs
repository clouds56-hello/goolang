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
    let mut source = String::from("fn f(pair: (bool, bool)) { match pair { ");
    for (i, (pattern, accepts)) in patterns.iter().enumerate() {
      if subset & (1 << i) == 0 {
        continue;
      }
      if accepts & !covered == 0 && redundant.is_none() {
        redundant = Some(source.len());
      }
      covered |= accepts;
      source.push_str(&format!("{pattern} => (), "));
    }
    source.push_str("} }");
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
    ("if let Option::Some(0) = xs.get(0) { 3 }", "expected ()"),
    ("while let Option::Some(x) = xs.get(0) { x }", "expected ()"),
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
