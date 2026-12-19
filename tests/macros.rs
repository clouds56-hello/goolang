use goolang::Package;

#[track_caller]
fn reject(source: &str, message: &str) {
  let package = Package::single(source);
  let error = package.check().unwrap_err();
  assert!(
    error.message.contains(message),
    "expected {message:?}\n{}",
    package.render(&error)
  );
}

#[test]
fn invalid_macros_are_rejected_before_runtime() {
  for (source, message) in [
    ("fn f() { $unknown; }", "only valid in a macro template"),
    ("macro m($x) { $y }", "unknown macro variable `$y`"),
    ("macro m($x, $x) { $x }", "duplicate macro parameter"),
    ("macro m($_) {}", "needs a name"),
    ("macro m($x: str) {}", "unknown macro parameter kind"),
    (
      "macro m($x, $f: FunctionDecl) { $f.body }",
      "first macro parameter",
    ),
    ("macro m($f: FunctionDecl) { $f }", "expected `$f.name`"),
    (
      "macro m($f: FunctionDecl) { $f.args }",
      "expected `$f.name`",
    ),
    (
      "macro m($f: FunctionDecl) { $f.name }",
      "must include the function body",
    ),
    (
      "macro m($f: FunctionDecl) { $f.body; $f.body }",
      "only once",
    ),
    ("macro m() {} macro m() {}", "duplicate package name"),
    ("macro m() {} fn m() {}", "duplicate package name"),
    ("fn m() {} macro m() {}", "duplicate package name"),
    ("#[m] struct X {}", "requires a function"),
    ("#[m] fn f() {}", "unknown attribute `m`"),
    (
      "macro id($x) { $x } fn f() { id(7); }",
      "compile-time macro",
    ),
    (
      "macro m($f: FunctionDecl) { $f.body } fn f() { let a = m; }",
      "compile-time macro",
    ),
    ("macro _() {}", "macro needs a name"),
    ("fn f() { @m(); }", "unknown macro `m`"),
    ("@m fn f() {}", "invokes an expression macro"),
    ("macro m() {} #[m] fn f() {}", "is an expression macro"),
    (
      "macro m($f: FunctionDecl) { $f.body } fn f() { @m(); }",
      "is a declaration macro",
    ),
    (
      "macro m($x) { $x } fn f() { @m(); }",
      "missing argument `x`",
    ),
    (
      "macro m($x) { $x } fn f() { @m(1, 2); }",
      "too many arguments",
    ),
    (
      "macro m($x) { $x } fn f() { @m(z: 2); }",
      "unknown macro argument",
    ),
    (
      "macro m($x) { $x } fn f() { @m(1, x: 2); }",
      "duplicate macro argument",
    ),
    (
      "macro m($x) { $x } fn f() { @m(...(1,)); }",
      "cannot use tuple spread",
    ),
    (
      "macro m($x, $y) { $x } fn f() { @m(y: 1, 2); }",
      "must precede named",
    ),
    ("macro m($x) { $x } fn f() { @m; }", "expected `(`"),
    ("macro m() { @m() } fn f() { @m(); }", "recursive expansion"),
    (
      "macro a() { @b() } macro b() { @a() } fn f() { @a(); }",
      "recursive expansion",
    ),
    (
      "macro m($f: FunctionDecl, $n) { $f.body } #[m] fn f() {}",
      "missing argument `n`",
    ),
    (
      "macro m() { let y: T = 3; } fn f<T>() { @m(); }",
      "unknown type `T`",
    ),
    (
      "macro m() { let x = 1; x } fn f() { @m(); x; }",
      "unknown name `x`",
    ),
    (
      "macro m() { x = 1; } fn f() { let mut x = 2; @m(); }",
      "unknown local `x`",
    ),
    (
      "macro m() { println(1); } #[kernel] pub fn f(x: float) -> float { @m(); x }",
      "unsupported operation",
    ),
    ("#[kernel] #[test] fn f() {}", "both a test and a kernel"),
    ("#[test] #[test] fn f() {}", "duplicate `#[test]`"),
  ] {
    reject(source, message);
  }
}

#[test]
fn limits_apply_to_expanded_syntax_and_repeated_arguments() {
  let double = format!("{}1{}", "@double(".repeat(30), ")".repeat(30));
  reject(
    &format!("macro double($x) {{ $x + $x }} fn f() {{ {double}; }}"),
    "size limit",
  );
  let tall = format!("{}1{}", "@next(".repeat(30), ")".repeat(30));
  reject(
    &format!("macro next($x) {{ $x + 1 + 1 + 1 }} fn f() {{ {tall}; }}"),
    "nesting limit",
  );
  let mut chain = "fn f() { @step_0(); }".to_owned();
  for n in 0..50 {
    chain.push_str(&format!("macro step_{n}() {{ @step_{}() }}", n + 1));
  }
  reject(&chain, "expansion limit");
  let stack = "#[wrap] ".repeat(1000);
  reject(
    &format!(
      "macro wrap($f: FunctionDecl) {{ let n = 1; $f.body }} {stack} fn f() {{ println(1); }}"
    ),
    "nesting limit",
  );
  let calls = "@zero(); ".repeat(4200);
  reject(
    &format!("macro zero() {{ 0 }} fn f() {{ {calls} }}"),
    "expansion limit",
  );
}

#[test]
fn diagnostics_follow_the_origin_of_spliced_expressions() {
  for (source, sites) in [
    ("macro id($x) { $x } fn f() { @id(missing); }", vec![]),
    (
      "macro wrap($f: FunctionDecl) { $f.body } #[wrap] fn f() { missing; }",
      vec![],
    ),
    (
      "macro id($x) { $x } macro bad() { missing } fn f() { @id(@bad()); }",
      vec!["bad"],
    ),
    (
      "macro fail() { missing } const N: i32 = @fail();",
      vec!["fail"],
    ),
    ("macro bad() { @bad() } fn f() { @bad(); }", vec!["bad"]),
    (
      "macro bad() { @id(typo: 1) } macro id($x) { $x } fn f() { @bad(); }",
      vec!["bad"],
    ),
  ] {
    let package = Package::single(source);
    let error = package.check().unwrap_err();
    let names = error
      .expansions
      .iter()
      .map(|site| site.value.as_str())
      .collect::<Vec<_>>();
    assert_eq!(names, sites, "{}", package.render(&error));
  }
}

#[test]
fn nested_expressions_and_statement_blocks_share_the_expansion_depth_limit() {
  for (prefix, suffix) in [
    ("while false { ", " }"),
    ("int(", ")"),
    ("match 1 { _ => ", " }"),
  ] {
    let mut source = "fn main() { @step_0(); }".to_owned();
    let open = prefix.repeat(55);
    let close = suffix.repeat(55);
    for n in 0..31 {
      source.push_str(&format!(
        "macro step_{n}() {{ {open}@step_{}(){close} }}",
        n + 1
      ));
    }
    source.push_str("macro step_31() { 0 }");
    reject(&source, "nesting limit");
  }
}

#[test]
fn standalone_parse_expands_the_same_templates() {
  let module =
    goolang::parse("fn main() { println(@square(3)); } macro square($x) { $x * $x }").unwrap();
  assert_eq!(module.items.len(), 1);
  assert!(goolang::check(&module).unwrap().entry.is_some());
  Package::single("fn macro() -> i32 { 1 } fn main() { println(macro()); }")
    .check()
    .unwrap();
}

#[test]
fn macro_inputs_at_the_source_nesting_limit_do_not_overflow_the_compiler() {
  for (op, suffix, count) in [("@id(", ")", 59), ("int(", ")", 60)] {
    let expr = format!("{}1{}", op.repeat(count), suffix.repeat(count));
    let text = format!("macro id($x) {{ $x }} fn main() {{ println(@id({expr})); }}");
    let package = Package::single(text);
    package
      .check()
      .unwrap_or_else(|e| panic!("{}", package.render(&e)));
  }
}
