use goolang::Package;

fn reject(source: &str, expected: &str) {
  let pkg = Package::single(source);
  let err = pkg.check().unwrap_err();
  assert!(
    err.message.contains(expected),
    "{source}: expected {expected}, got {}",
    pkg.render(&err)
  );
}

#[test]
fn default_expressions_are_checked_at_declaration_including_unused_ones() {
  for (source, expected) in [
    (
      "fn bad(a: i32 = 2, b: i32) {}",
      "a required parameter cannot follow",
    ),
    ("fn bad(a: i32 = ) {}", "expected an expression"),
    ("fn bad(a: i32 = true) {}", "expected i32, found bool"),
    ("fn bad(x: i32 = x) {}", "unknown name `x`"),
    ("fn bad(x: i32 = y, y: i32 = 2) {}", "unknown name `y`"),
    (
      "fn f<T>(xs: [T] = []) -> [T] { xs } fn bad() { f(); }",
      "cannot infer the type of omitted argument `xs`",
    ),
    (
      "fn f<T>(xs: [T] = []) {} fn bad() { f(); }",
      "cannot infer the type of omitted argument `xs`",
    ),
    ("fn f<T>(x: T = 3) {}", "expected T0, found i32"),
    (
      "fn f(a: i32, b: i32 = { a = 2; a }) {}",
      "cannot assign to immutable `a`",
    ),
    (
      "fn f(a: i32 = { return true; }) {}",
      "expected i32, found bool",
    ),
    (
      "fn f(a: i32 = Option::Some(3)?) {}",
      "`?` requires an Option or Result",
    ),
    (
      "fn bad() { let f = (a: i32 = 2) => a; }",
      "only declared function parameters can have defaults",
    ),
    (
      "struct Bad { a: i32 = 3 }",
      "only declared function parameters can have defaults",
    ),
    (
      "enum Bad { E(i32 = 3) }",
      "only declared function parameters can have defaults",
    ),
    (
      "type F = (i32 = 1) => i32;",
      "only declared function parameters can have defaults",
    ),
    ("fn main(a: i32 = 0) {}", "main must be a single function"),
    ("#[test] fn test(a: i32 = 0) {}", "invalid test function"),
    (
      "multi fn f(a: i32=0){} multi fn f(b: i32=2){}",
      "duplicate overload of `f`",
    ),
    (
      "multi fn f(a:i32, b:i32=0){} multi fn f(a:i32, c:str=\"v\"){} fn bad(){ f(3); }",
      "ambiguous call to `f` for (i32)",
    ),
    (
      "fn bad(b: bool = missing) {} fn main() { bad(true); }",
      "unknown name `missing`",
    ),
    ("fn f(v:i32 = { break; }) {}", "loop control outside a loop"),
    (
      "fn f(a:i32 = { continue; }) {}",
      "loop control outside a loop",
    ),
    ("fn f(a: i32 = 1, a: i32 = 2) {}", "duplicate parameter `a`"),
    (
      "fn bad(s: str = f\"{v}\") {} fn main() { let v = 1; bad(); }",
      "unknown name `v`",
    ),
    (
      "fn bad(n:i32 = 1) {} const DATA:i32 = bad();",
      "expected a scalar constant expression",
    ),
    (
      "fn f(_: i32=3) {} fn main(){ f(_:1); }",
      "discarded parameter is positional only",
    ),
    (
      "fn bad(x: str = \"ok\", y: str = x, z: i32 = y) {}",
      "expected i32, found str",
    ),
    (
      "fn bad<T>(x: T, f: (T)=>T = v => 3) {}",
      "expected T0, found i32",
    ),
    (
      "fn f(x:bool = false) {} fn main() { let f = (x: bool) => x; f(); }",
      "expected 1 argument, found 0",
    ),
  ] {
    reject(source, expected);
  }
}

#[test]
fn only_direct_calls_can_supply_missing_arguments() {
  for (call, expected) in [
    ("f()", "expected 1 to 2 arguments, found 0"),
    ("f(2, b = 1)", "use `:` for a named argument"),
    ("f(b: 3)", "missing argument `a` for `f`"),
    ("f(1, 2, 3)", "expected 1 to 2 arguments, found 3"),
    (
      "f(1, 2, b: 3)",
      "argument `b` was already supplied positionally",
    ),
    ("f(1, b: 2, b: 3)", "duplicate named argument `b`"),
    ("f(1, x: 2)", "unknown argument `x` for `f`"),
    ("f(1, b: false)", "expected i32, found bool"),
    ("let g = f; g(4)", "expected 2 arguments, found 1"),
    ("let g = f; g(a: 1)", "require a declared function"),
    (
      "let g: (i32) => () = f",
      "expected (i32) => (), found (i32, i32) => ()",
    ),
  ] {
    reject(
      &format!("fn f(a: i32, b: i32 = 2) {{}} fn unused() {{ {call}; }}"),
      expected,
    );
  }
}

#[test]
fn initializer_diagnostics_retain_declaration_spans() {
  for (declaration, part) in [
    ("a: i32 = 1, b: i32", "b"),
    ("a: i32 = 1, b: str = a", "a"),
    ("a: i32 = other(), b: i32 = 2", "other"),
    ("a: i32 = 1, b: i32 = { a = 2; a }", "a"),
    ("a: i32 = b, b: i32 = 2", "b"),
  ] {
    let pkg = Package::single(format!("fn f({declaration}) {{}} fn main() {{ f(1, 2); }}"));
    let err = pkg.check().unwrap_err();
    let text = &pkg.sources[0].text;
    assert_eq!(&text[err.span.start..err.span.end], part, "{declaration}");
    assert!(err.span.end < text.find("fn main").unwrap());
  }
}

#[test]
fn repeated_calls_share_initializers_and_full_calls_drop_them() {
  let build = |body: &str| {
    Package::single(format!(
      "fn f<T>(x: T, y: T = x, z: [T] = [x, y]) -> [T] {{ z }}
      fn main() {{ {body} }}"
    ))
    .check()
    .unwrap()
  };
  let full = build("f(1, 2, [3]);");
  assert_eq!(full.functions.len(), 2);

  let some = build("f(1, 2); f(true, false);");
  assert_eq!(some.functions.len(), 3);
  assert_eq!(some.functions[2].params.len(), 2);

  let all = build("f(1); f(true); f(3, z: []);");
  // The default for y reuses the evaluated x directly. The allocating
  // initializer for z is shared across all calls and specializations.
  assert_eq!(all.functions.len(), 3);
  assert_eq!(all.functions[2].params.len(), 2);
  assert!(all.functions.iter().all(|f| !f.public));
}

#[test]
fn independent_word_defaults_need_no_linked_helpers() {
  let params = (0..1000)
    .map(|i| format!("x{i}: i32 = {i}"))
    .collect::<Vec<_>>()
    .join(",");
  let pkg = Package::single(format!(
    "fn sum({params}) -> i32 {{ x0 + x200 + x500 + x999 }}
    fn main() {{ println(sum()); }}"
  ));
  assert_eq!(pkg.check().unwrap().functions.len(), 2);
}
