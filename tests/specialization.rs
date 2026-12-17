use goolang::{Package, python, wasm};

#[test]
fn specializations_are_checked_even_when_unused() {
  for (expr, message) in [
    ("id::<>(1)", "expected at least one type argument"),
    ("id::<Missing>(1)", "unknown type `Missing`"),
    ("id::<int, str>(1)", "expects 1 type argument"),
    ("id::<str>(1)", "expected str, found i32"),
    ("id::<int>(false)", "expected int, found bool"),
    ("id::<bool>()", "expected 1 argument"),
    ("plain::<int>(1)", "expects 0 type arguments"),
    ("Option::<int, str>::None", "expects 1 type argument"),
    ("Result::<int>::Ok(1)", "expects 2 type arguments"),
    ("Result::<int, str>::Err(3)", "expected str, found i32"),
    ("Cell::<bool> { value: 3 }", "expected bool, found i32"),
    ("Cell::<str, i32> { value: 3 }", "expects 1 type argument"),
    ("set::<[int]>()", "orderable scalar key"),
    ("dict::<str>()", "expects 2 type arguments"),
    ("dict::<str, bool>([(1, true)])", "expected str, found i32"),
    ("list::<str>([true])", "expected str, found bool"),
    ("list::<str>(range(3))", "expected [str], found [i32]"),
    ("list::<str>([1], [2])", "takes zero or one argument"),
    ("len::<int>([1])", "does not take type arguments"),
    (
      "[1].map::<str>(n => str(n))",
      "does not take type arguments",
    ),
    (
      "{ let id = plain; id::<i32>(3) }",
      "cannot take type arguments",
    ),
    (
      "{ let id = plain; id::<i32> }",
      "cannot take type arguments",
    ),
    ("3.id::<int>", "specialized method needs a call"),
    ("which::<int>", "ambiguous reference"),
    ("which::<int, i32>(1)", "no overload"),
    ("which::<int>(false)", "no matching overload"),
    (
      "id::<Checked<[str]>>(Checked::Err(3))",
      "expected str, found i32",
    ),
  ] {
    let code = format!(
      "type Checked<T> = Result<T, str>;
      struct Cell<T> {{ value: T }}
      fn id<T>(x: T) -> T {{ x }}
      fn plain(x: i32) -> i32 {{ x }}
      multi fn which<T>(x: T) -> str {{ \"one\" }}
      multi fn which<T>(x: [T]) -> str {{ \"many\" }}
      fn unused() {{ let v = {expr}; }}"
    );
    let pkg = Package::single(code);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{expr}: expected {message}, got {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn caller_parameters_cannot_be_reinferred_or_reordered() {
  for expr in [
    "id::<A>(b)",
    "id::<B>(a)",
    "Option::<A>::Some(b)",
    "Cell::<B> { value: a }",
    "Check::<A>::Ok(b)",
    "which::<A>(b)",
    "which::<B>([a])",
    "list::<A>([b])",
    "id::<A>(1)",
    "pass::<B, A>(a, b)",
    "id::<A>(b).id::<B>()",
    "b.id::<A>()",
  ] {
    let pkg = Package::single(format!(
      "struct Cell<T> {{ value: T }}
      type Check<T> = Result<T, str>;
      fn id<T>(x: T) -> T {{ x }}
      fn pass<X, Y>(x: X, y: Y) -> X {{ x }}
      multi fn which<T>(x: T) -> str {{ \"one\" }}
      multi fn which<T>(x: [T]) -> str {{ \"many\" }}
      fn outer<A, B>(a: A, b: B) {{ let v = {expr}; }}"
    ));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains("expected") || err.message.contains("no matching overload"),
      "{expr}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn explicit_and_inferred_calls_share_a_single_body_and_emit_identical_binaries() {
  fn compile(body: &str) -> Vec<Vec<u8>> {
    let pkg = Package::single(format!(
      "fn id<T>(x: T) -> T {{ x }}
      fn main() {{ {body} }}"
    ));
    let p = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    assert_eq!(p.functions.iter().filter(|f| f.name == "id").count(), 1);
    let mut bins = vec![wasm::emit(&p).unwrap()];
    for ver in [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ] {
      bins.push(python::emit_for(&p, ver).unwrap());
    }
    bins
  }
  let inferred = compile(r#"println(id("x"), id(true), id(3n), id(8));"#);
  let explicit =
    compile(r#"println(id::<str>("x"), id::<bool>(true), id::<int>(3), id::<i32>(8));"#);
  for (a, b) in inferred.iter().zip(explicit) {
    assert!(a == &b, "type arguments changed emitted code");
  }
}

#[test]
fn result_context_requires_a_complete_unambiguous_match() {
  for (body, message) in [
    (
      "let x = blank();",
      "cannot infer all type arguments of `blank`",
    ),
    (
      "let x: [int] | [str] = blank();",
      "cannot infer all type arguments",
    ),
    ("let x: str = blank();", "cannot infer all type arguments"),
    (
      "let x: [int] = blank::<i32>();",
      "expected [int], found [i32]",
    ),
    ("let x: int = keep(n);", "expected int, found i32"),
    ("let x: i32 = keep::<int>(2);", "expected i32, found int"),
    (
      "let x: bytearray = keep(data);",
      "expected bytearray, found bytes",
    ),
    (
      "let x: [int] = page(items: [true]);",
      "expected int, found bool",
    ),
    ("let x: [int] = page(xs);", "expected [int], found [i32]"),
    (
      "let x: Result<int, str> = fail(5);",
      "expected str, found i32",
    ),
    ("let x: str = apply(1, v => v);", "expected str, found i32"),
    (
      "let x: (int, str) = pair(1, 2);",
      "expected (int, str), found (i32, i32)",
    ),
    (
      "let x: [int] = blank() + page([true]);",
      "expected int, found bool",
    ),
    (
      "let x: [int] | [str] = page();",
      "cannot infer the type of omitted argument",
    ),
    (
      "let x: [int] = missing();",
      "cannot infer the type of omitted argument",
    ),
    ("let x: A = keep(b);", "expected T0, found T1"),
    ("let x: B = keep(a);", "expected T1, found T0"),
    ("let x: [B] = page([a]);", "expected T1, found T0"),
    ("let x: A = apply(a, v => b);", "expected T0, found T1"),
    ("let x: i32 = tie(3, 4);", "ambiguous call to `tie`"),
    ("let x: str = choose(3);", "expected str, found i32"),
    (
      "let x: [int] = select(3);",
      "no matching overload of `select`",
    ),
  ] {
    let src = format!(
      r#"
      fn blank<T>() -> [T] {{ [] }}
      fn keep<T>(value: T) -> T {{ value }}
      fn page<T>(items: [T] = []) -> [T] {{ items }}
      fn missing<T, U>(more: [U] = []) -> [T] {{ [] }}
      fn apply<T, U>(value: T, f: (T) => U) -> U {{ f(value) }}
      fn fail<T, E>(reason: E) -> Result<T, E> {{ Result::Err(reason) }}
      fn pair<T>(x: T, y: T) -> (T, T) {{ (x, y) }}
      multi fn tie<T>(x: i32, y: T) -> T {{ y }}
      multi fn tie<T>(x: T, y: i32) -> str {{ "other" }}
      multi fn choose<T>(x: T) -> str {{ "general" }}
      multi fn choose(x: i32) -> i32 {{ x }}
      multi fn select<T>(x: i32) -> [T] {{ [] }}
      multi fn select(x: bool) -> bool {{ x }}
      fn unused<A, B>(a: A, b: B) {{
        let data = b"goo";
        let n = 3;
        let xs = [n];
        {body}
      }}
      "#
    );
    let pkg = Package::single(src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: expected {message}, got {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn named_callbacks_require_one_exact_signature_in_scope() {
  let source = r#"
  multi fn render(n: i32) -> str { str(n) }
  multi fn render(flag: bool) -> str { "bool" }
  multi fn accept(x: i32 | str) -> str { "choice" }
  multi fn accept(x: bool) -> str { "bool" }
  multi fn ambiguous<T>(x: T, n: i32) -> i32 { n }
  multi fn ambiguous<T>(x: i32, n: T) -> i32 { x }
  multi fn tie<T>(x: T, n: i32) -> i32 { n }
  multi fn tie<T>(x: i32, n: T) -> str { "other" }
  multi fn select(f: (i32) => str, a: i32) -> str { f(a) }
  multi fn select(f: (bool) => str, a: bool) -> str { f(a) }
  fn keep<T>(x: T) -> T { x }
  fn missing<T, U>(x: T) -> [U] { [] }
  fn required<T>(x: T, n: i32 = 9) -> T { x }
  fn action<A, B>(f: (A, B) => str, first: A) {}
  type Callback = ((i32) => str) | ((bool) => str);
  struct Tag<T> { value: T }
  type Choice<A, B> = Tag<A | B>;
  impl<T> Tag<T> {
    fn mark<U>(self, value: U) -> T { self.value }
    fn make(value: T) -> Self { Self { value } }
    multi fn tag(self, value: T) -> T { value }
    multi fn tag(self) -> T { self.value }
    fn constant() -> i32 { 1 }
  }
  fn extra(n: Tag<i32>, x: i32) -> i32 { x }
  fn bad<A, B>(x: A, y: B, tag: Tag<i32>) {
    BODY
  }
  "#;
  for (body, message) in [
    ("let f = render;", "use a direct call"),
    (
      "let f: (str) => str = render;",
      "no matching reference to `render` for (str) => str",
    ),
    (
      "let f: (i32) => str = accept;",
      "no matching reference to `accept`",
    ),
    (
      "let f: (i32) => (i32 | str) = render;",
      "no matching reference to `render`",
    ),
    ("let f: Callback = render;", "use a direct call"),
    (
      "let f: (i32, i32) => i32 = ambiguous;",
      "ambiguous reference to `ambiguous`",
    ),
    ("let x: str = tie(1, 2);", "ambiguous call to `tie`"),
    (
      "let f: (i32) => i32 = required;",
      "no matching reference to `required`",
    ),
    ("let f: (A) => B = keep;", "no matching reference to `keep`"),
    (
      "let f: (B) => B = keep::<A>;",
      "expected (T1) => T1, found (T0) => T0",
    ),
    (
      "let f: (bool) => str = tag.mark;",
      "no matching reference to `mark`",
    ),
    ("let f: (i32) => i32 = tag.extra;", "no field `extra`"),
    (
      "let f: (i32) => i32 = Tag::tag;",
      "no matching reference to `tag`",
    ),
    (
      "let f: () => i32 = Tag::constant;",
      "no matching reference to `constant`",
    ),
    (
      "let f: (i32) => Tag<str> = Tag::make;",
      "no matching reference to `make`",
    ),
    (
      "let f: (i32 | str) => Tag<i32 | str> = Choice::make;",
      "no matching reference to `make`",
    ),
    (
      "let v = [3].map(missing);",
      "no matching reference to `missing` for (i32) => _",
    ),
    (
      "let v = [3].map(required);",
      "no matching reference to `required`",
    ),
    ("action(ambiguous, 3);", "use a direct call"),
    ("select(render, true);", "use a direct call"),
    (
      "let render = 1; let f: (i32) => str = render;",
      "expected (i32) => str, found i32",
    ),
    (
      "let f: (str) => str = tag.mark::<str>;",
      "expected (str) => str, found (str) => i32",
    ),
  ] {
    let pkg = Package::single(source.replace("BODY", body));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: expected {message}, got {}",
      pkg.render(&err)
    );
    assert!(err.help.is_some() || !message.contains("reference"));
  }
}

#[test]
fn callback_result_expansion_obeys_the_ordinary_type_limit() {
  let mut source = "type Row0 = i32;".to_string();
  for n in 1..=12 {
    let i = n - 1;
    source.push_str(&format!("type Row{n} = (Row{i}, Row{i});"));
  }
  source.push_str(
    "fn duplicate<T>(v: T) -> (T, T) { (v, v) }
    fn check(xs: [Row12]) { let rows = xs.map(duplicate); }",
  );
  let pkg = Package::single(source);
  let err = pkg.check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
}
