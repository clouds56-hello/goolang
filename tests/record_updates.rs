use goolang::{
  Package,
  ir::{Inst, Op},
};

#[test]
fn update_errors_identify_the_bad_field_base_or_separator() {
  for (statement, message, token) in [
    ("P { x: 2, .. };", "expected a base expression", ".."),
    ("P { .., };", "expected a base expression", ".."),
    ("P { ..p, x: 1 };", "must end the record update", "x"),
    ("P { ..p, ..s };", "can have only one base", ".."),
    ("P { x: 2, x: 3, ..p };", "duplicate field `x`", "x"),
    ("P { ..p ..s };", "can have only one base", ".."),
    (
      "P { unknown: 0, ..p };",
      "unknown field `unknown` on P",
      "unknown",
    ),
    ("P { x: 2, ..q };", "expected P<i32>, found Q", "q"),
    ("P { x: 1, y: 2, ..s };", "expected str, found i32", "1"),
    ("P { ..q };", "expected a compatible `P` base, found Q", "q"),
    ("S { ..p };", "expected P<str>, found P<i32>", "p"),
    ("P::<str> { ..p };", "expected P<str>, found P<i32>", "p"),
    (
      "P { ..either };",
      "expected a compatible `P` base, found None | P<i32>",
      "either",
    ),
    ("P { x: true, ..p };", "expected i32, found bool", "true"),
    (
      "P { y: \"abc\", ..p };",
      "expected i32, found str",
      "\"abc\"",
    ),
    ("P { ..missing };", "unknown name `missing`", "missing"),
    (
      "P { ..1 };",
      "expected a compatible `P` base, found i32",
      "1",
    ),
    (
      "P { ..Option::Some(p) };",
      "found Option<P<i32>>",
      "Option::Some(p)",
    ),
    ("P { x: 0 };", "missing field `y` on P", "P"),
    ("P { ..=p };", "use `..base` to update a record", "..="),
    ("let P { x, ..p } = p;", "must end the struct pattern", "p"),
    ("P { x: 5 ..p };", "expected `,`", ".."),
    ("P { x: 5 /* spacing */ .. p };", "expected `,`", ".."),
    ("P { x: 5..p, y: 7 };", "expected i32, found P", "p"),
    ("P { x: 5..=p };", "expected i32, found P", "p"),
    ("P { x: 5..q };", "expected i32, found Q", "q"),
    ("P { x: 5..n };", "unknown name `n`", "n"),
    (
      "P { x: 3, ..if true { p } else { q } };",
      "expected P<i32>, found Q",
      "q",
    ),
    (
      "let r: P<str> = P { ..p };",
      "expected P<str>, found P<i32>",
      "p",
    ),
    ("P { x: 1, y: 2, ..q };", "expected P<i32>, found Q", "q"),
  ] {
    let source = format!(
      r#"
      struct P<T> {{ x: T, y: i32 }}
      struct Q {{ x: i32, y: i32 }}
      type S = P<str>;
      fn unused() {{
        let p = P {{ x: 1, y: 2 }};
        let q = Q {{ x: 1, y: 2 }};
        let s = S {{ x: "a", y: 3 }};
        let either: P<i32> | None = p;
        {statement}
      }}
      "#
    );
    let pkg = Package::single(&source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{statement}: {}",
      pkg.render(&err)
    );
    assert_eq!(&source[err.span.start..err.span.end], token, "{statement}");
    if message.starts_with("duplicate") || message.contains("only one base") {
      let earlier = err.previous.unwrap();
      assert!(earlier.start < err.span.start);
      assert_eq!(&source[earlier.start..earlier.end], token);
    }
  }
}

#[test]
fn lowering_reads_only_inherited_fields_and_reuses_an_unchanged_base() {
  let source = r#"
    struct Quad { a: i32, b: i32, c: i32, d: i32 }
    pub fn inherit(x: Quad) -> Quad { Quad { ..x } }
    pub fn some(x: Quad) -> Quad { Quad { d: 4, b: 2, ..x } }
    pub fn all(x: Quad) -> Quad { Quad { b: 2, d: 4, c: 3, a: 1, ..x } }
  "#;
  let program = Package::single(source).check().unwrap();
  for (name, reads, packs) in [
    ("inherit", vec![], 0),
    ("some", vec![0, 2], 1),
    ("all", vec![], 1),
  ] {
    let function = program.functions.iter().find(|f| f.name == name).unwrap();
    let mut indices = Vec::new();
    let mut packed = 0;
    for instruction in &function.body {
      match instruction {
        Inst::Set(_, Op::Field(_, i)) => indices.push(*i),
        Inst::Set(_, Op::Pack(fields)) => {
          assert_eq!(fields.len(), 4);
          packed += 1;
        }
        _ => (),
      }
    }
    assert_eq!(indices, reads, "{name}");
    assert_eq!(packed, packs, "{name}");
  }
}

#[test]
fn update_preview_has_a_work_limit_and_an_explicit_fallback() {
  let source = |count: usize, args: &str| {
    let locals = (0..count)
      .map(|i| format!("let v{i} = {i}; "))
      .collect::<String>();
    format!(
      "struct Container<T> {{ items: [T] }}
      fn clear(old: Container<i32>) {{
        let value = Container{args} {{ items: [], ..{{ {locals} old }} }};
      }}"
    )
  };
  // Extending a single scope should leave plenty of budget for this case.
  let ordinary = Package::single(source(2000, ""));
  ordinary
    .check()
    .unwrap_or_else(|err| panic!("{}", ordinary.render(&err)));
  let error = Package::single(source(14000, "")).check().unwrap_err();
  assert!(
    error.message.contains("cannot infer the element type"),
    "{error}"
  );
  let pkg = Package::single(source(14000, "::<i32>"));
  pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
}

#[test]
fn record_fields_and_the_base_have_separate_source_spans() {
  use goolang::syntax::{ExprKind, ItemKind};

  let source = "const row: R = R::<int> { λ, 値: read(), ..rows[0], };";
  let module = goolang::parse(source).unwrap();
  let ItemKind::Const(_, expr) = &module.items[0].kind else {
    panic!()
  };
  let ExprKind::Record(path, fields, Some(base)) = &expr.value else {
    panic!()
  };
  let slice = |span: goolang::Span| &source[span.start..span.end];
  assert_eq!(slice(path.name.span), "R");
  assert_eq!(slice(path.args[0].span), "int");
  assert_eq!(fields.len(), 2);
  assert_eq!(slice(fields[0].1.span), "λ");
  assert_eq!(slice(fields[1].0.span), "値");
  assert_eq!(slice(fields[1].1.span), "read()");
  assert_eq!(slice(base.span), "rows[0]");
}
