use goolang::Package;

fn example(body: &str) -> Package {
  Package::single(format!(
    r#"
    struct Row {{ name: str, price: i32 }}
    fn unused() {{
      let rows = [Row {{ name: "pea", price: 4 }}];
      let pairs = [("pear", 2), ("fig", 3)];
      {body}
    }}
    "#
  ))
}

#[test]
fn rejected_patterns_keep_errors_at_the_relevant_input() {
  for (body, message, at) in [
    (
      "let f = ((x, y)) => x + y;",
      "cannot infer the input type",
      "(x, y)",
    ),
    (
      "let f = (Row { price, .. }) => price;",
      "cannot infer the input type",
      "Row { price, .. }",
    ),
    (
      "pairs.map((a, b) => a);",
      "expected 1 argument, found 2",
      "(a, b) => a",
    ),
    (
      "pairs.map(((s, n): (i32, i32)) => n);",
      "expected (str, i32), found (i32, i32)",
      "(s, n)",
    ),
    (
      "pairs.map(((s, _, _)) => s);",
      "tuple has 2 fields, pattern has 3",
      "(s, _, _)",
    ),
    (
      "pairs.map((Row { price, .. }) => price);",
      "cannot unpack (str, i32)",
      "Row",
    ),
    (
      "pairs.map(((_, mut n)) => n);",
      "lambda parameters are immutable",
      "n",
    ),
    (
      "pairs.map(((s, n)) => { n += 1; s });",
      "cannot assign to immutable `n`",
      "n",
    ),
    (
      "pairs.map(((s, n)) => { let f = () => { n += 1; n }; f() });",
      "cannot assign to immutable `n`",
      "n",
    ),
    ("pairs.map(((_, 1)) => true);", "this pattern can fail", "1"),
    (
      "rows.map((Row { name }) => name);",
      "missing field `price`",
      "Row { name }",
    ),
    (
      "rows.map((Row { missing, .. }) => missing);",
      "no field `missing`",
      "missing",
    ),
    (
      "rows.map((Row { mut price, .. }) => price);",
      "lambda parameters are immutable",
      "price",
    ),
    (
      r#"rows.map((Row { name: "pea", .. }) => true);"#,
      "this pattern can fail",
      r#""pea""#,
    ),
    (
      "[[1, 2]].map(([x, ..]) => x);",
      "this pattern can fail",
      "[x, ..]",
    ),
    (
      "[Option::Some(1)].map((Option::Some(n)) => n);",
      "this pattern can fail",
      "Option::Some(n)",
    ),
    (
      "pairs.map(((s, n) = (1, 2)) => s);",
      "only declared function parameters",
      "=",
    ),
    (
      "let f = (mut _: i32) => 1;",
      "lambda parameters are immutable",
      "_",
    ),
    (
      "pairs.map(((mut _, _)) => 1);",
      "lambda parameters are immutable",
      "_",
    ),
    (
      "pairs.map(((x, ..mut tail)) => tail);",
      "lambda parameters are immutable",
      "tail",
    ),
    (
      "[[1]].map(([..mut vals]) => vals);",
      "lambda parameters are immutable",
      "vals",
    ),
    (
      "pairs.map(((s: str, n)) => n);",
      "this pattern can fail",
      "s: str",
    ),
    (
      "pairs.map(((s, n)) => s).map(s => n);",
      "unknown name `n`",
      "n",
    ),
    (
      "pairs.map(((a, (b, c))) => a);",
      "expected a tuple, found i32",
      "(b, c)",
    ),
    (
      "pairs.map((((s, 1 | 2))) => s);",
      "this pattern can fail",
      "1 | 2",
    ),
  ] {
    let pkg = example(body);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    assert_eq!(
      &pkg.sources[0].text[err.span.start..err.span.end],
      at,
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn duplicate_names_link_both_parameters_even_before_inference() {
  for (body, name) in [
    ("let f = (a, a) => 1;", "a"),
    ("let f = ((n, n)) => n;", "n"),
    ("pairs.map(((x, x)) => x);", "x"),
    ("pairs.fold(0, (x, (_, x)) => x);", "x"),
    ("rows.map((Row { name: n, price: n }) => n);", "n"),
    ("let f = ((x, y): (i32, i32), y: i32) => x * y;", "y"),
    ("let f = ((p, [..p])) => p;", "p"),
    ("pairs.map(((x, ..x)) => x);", "x"),
    ("let f = ((..y, y)) => y;", "y"),
    ("let f = ((_, ..a), a) => a;", "a"),
  ] {
    let pkg = example(body);
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, format!("duplicate lambda parameter `{name}`"));
    let original = err.previous.unwrap();
    let src = &pkg.sources[0].text;
    assert!(original.start < err.span.start);
    assert_eq!(&src[original.start..original.end], name);
    assert_eq!(&src[err.span.start..err.span.end], name);
  }
}
