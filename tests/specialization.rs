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
  let callback = format!("{source}fn check(xs: [[Row12]]) {{ let items = xs.map(first); }}");
  let err = Package::single(&callback).check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
  assert_eq!(&callback[err.span.start..err.span.end], "first");
  let specialized = callback.replace("map(first)", "map(list::<Row12>)");
  let err = Package::single(&specialized).check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
  assert_eq!(&specialized[err.span.start..err.span.end], "list::<Row12>");
  source.push_str(
    "fn duplicate<T>(v: T) -> (T, T) { (v, v) }
    fn check(xs: [Row12]) { let rows = xs.map(duplicate); }",
  );
  let pkg = Package::single(source);
  let err = pkg.check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
}

#[test]
fn prelude_references_require_known_inputs_and_an_exact_result() {
  let source = r#"
  type Choice = ((str) => i32) | ((bytes) => i32);
  fn apply<A, B>(f: (A, B) => i32, a: A) {}
  fn bad() { BODY }
  "#;
  for (body, name, message) in [
    ("let f = len;", "len", "needs a callback type"),
    ("let f: Choice = len;", "len", "needs a callback type"),
    ("apply(count, [1]);", "count", "needs a callback type"),
    (
      "let f: (str) => int = len;",
      "len",
      "expected int, found i32",
    ),
    (
      "let f: (str) => (i32 | int) = len;",
      "len",
      "expected i32 | int, found i32",
    ),
    ("let f: (i32) => i32 = len;", "len", "expected a sequence"),
    (
      "let f: () => i32 = len;",
      "len",
      "expected 1 argument, found 0",
    ),
    (
      "let f: (str, str) => i32 = len;",
      "len",
      "expected 1 argument, found 2",
    ),
    (
      "let f: (str) => bool = contains;",
      "contains",
      "expected 2 arguments",
    ),
    (
      "let f: (bytes) => bytearray = upper;",
      "upper",
      "expected bytearray, found bytes",
    ),
    ("let f = list::<i32>;", "list", "needs a callback type"),
    (
      "let f = int::from_bytes;",
      "from_bytes",
      "needs a callback type",
    ),
    (
      "let rows = [\"x\"].filter(int);",
      "int",
      "expected bool, found int",
    ),
    (
      "let len = 3; let f: (str) => i32 = len;",
      "len",
      "expected (str) => i32, found i32",
    ),
  ] {
    let src = source.replace("BODY", body);
    let pkg = Package::single(&src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    assert_eq!(&src[err.span.start..err.span.end], name, "{body}");
  }
}

#[test]
fn a_callback_parameter_cannot_supply_a_receiver_method() {
  let methods = r#"
  struct N {}
  impl N {
    fn sum(self) -> i32 { 1 }
    fn reversed(self) -> i32 { 2 }
    fn bytes(self) -> i32 { 3 }
    fn sorted(self) -> i32 { 4 }
    fn keys(self) -> i32 { 5 }
    fn upper(self) -> bytearray { b"OK" }
    fn hidden(self) -> i32 { 6 }
  }
  "#;
  for name in [
    "sum", "reversed", "bytes", "sorted", "keys", "upper", "hidden",
  ] {
    let src = format!(
      "{methods} fn main() {{ let n = N {{}}; {name}(n); n.{name}(); [n].map(N::{name}); }}"
    );
    Package::single(&src).check().unwrap();
    let src = src.replace(&format!("map(N::{name})"), &format!("map({name})"));
    let pkg = Package::single(&src);
    let err = pkg.check().unwrap_err();
    assert_eq!(&src[err.span.start..err.span.end], name);
    if name == "hidden" {
      assert_eq!(err.message, "unknown name `hidden`");
    } else {
      assert!(
        err
          .message
          .contains(&format!("cannot use `{name}` as (N) => _")),
        "{}",
        pkg.render(&err)
      );
    }
  }
}

#[test]
fn repeated_prelude_references_share_only_the_same_operation_and_signature() {
  let source = r#"
  fn main() {
    let plain: (str) => i32 = len;
    let lengths: [(str) => i32] = [REPEAT];
    let size: (bytes) => i32 = len;
    let code: (str) => i32 = ord;
    let numbers: () => [i32] = list;
    let names: () => [str] = list;
    println(["x"].map(len), lengths[0]("go"), plain("λ"), code("A"), size(b"x"));
    println(numbers(), names());
  }
  "#;
  let repeated = vec!["len"; 512].join(", ");
  let pkg = Package::single(source.replace("REPEAT", &repeated));
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let private = program
    .functions
    .iter()
    .filter(|f| f.name.starts_with("$prelude_"));
  assert_eq!(private.clone().count(), 5);
  assert!(private.clone().all(|f| !f.public));
  assert_eq!(
    private
      .filter(|f| f.name.starts_with("$prelude_len_"))
      .count(),
    2
  );
}

#[test]
fn qualified_callbacks_report_the_failing_name_or_type_argument() {
  let source = r#"
  type Rows<T> = dict<str, [T]>;
  type Same<T> = dict<T, T>;
  fn bad() { BODY }
  "#;
  for (body, name, message) in [
    ("let f = len::<i32>;", "len", "does not take type arguments"),
    ("let f = list::<Missing>;", "Missing", "unknown type"),
    (
      "let f: (str) => bytes = bytes::from_hex;",
      "from_hex",
      "no associated function `from_hex` on `bytes`",
    ),
    (
      "int::frombytes(b\"a\");",
      "frombytes",
      "no associated function `frombytes` on `int`",
    ),
    (
      "let f = Rows::missing;",
      "missing",
      "no associated function `missing` on `Rows`",
    ),
    (
      "let f: () => [str] = list::<i32>;",
      "list",
      "expected [str], found [i32]",
    ),
    (
      "let f: (str, str) => [str] = list::<str>;",
      "list",
      "takes zero or one argument",
    ),
    (
      "let f: () => dict<str, i32> = dict::<str>;",
      "dict",
      "expects 2 type arguments",
    ),
    (
      "let list = (s: str) => s; let f: (str) => [str] = list::<str>;",
      "list",
      "a local or constant",
    ),
    (
      "let f: (str) => bytes = bytes::fromhex::<str>;",
      "fromhex",
      "does not take type arguments",
    ),
    (
      "let f: (str) => bytes = bytes::<str>::fromhex;",
      "fromhex",
      "does not take type arguments",
    ),
    (
      "let f: (str) => bytes = fromhex;",
      "fromhex",
      "unknown name",
    ),
    (
      "let f: (i32) => bytes = bytes::fromhex;",
      "fromhex",
      "requires str, bytes, bytearray or memoryview",
    ),
    (
      "let f: (str) => bytearray = bytes::fromhex;",
      "fromhex",
      "expected bytearray, found bytes",
    ),
    (
      "let f: (str) => bytes = bytearray::fromhex;",
      "fromhex",
      "expected bytes, found bytearray",
    ),
    (
      "let f: () => float = float::fromhex;",
      "fromhex",
      "expected 1 argument, found 0",
    ),
    (
      "let f: (bytes, bool) => int = int::from_bytes;",
      "from_bytes",
      "expected str, found bool",
    ),
    (
      "let f: (bytes, str, i32) => int = int::from_bytes;",
      "from_bytes",
      "expected bool, found i32",
    ),
    (
      "let f: (bytes) => bytes = bytearray::maketrans;",
      "maketrans",
      "expects two binary sequences",
    ),
    (
      "let f: (str) => dict<str, int> = dict::fromkeys;",
      "fromkeys",
      "expected int, found None",
    ),
    (
      "let f: (str, int) => dict<str, int> = dict::<str>::fromkeys;",
      "dict",
      "expects 2 type arguments",
    ),
    (
      "let f = dict::fromkeys::<str, int>;",
      "fromkeys",
      "does not take type arguments",
    ),
    (
      "let f: (str, i32) => dict<str, i32> = Same::fromkeys;",
      "fromkeys",
      "expected str, found i32",
    ),
    (
      "let f: (str, i32) => dict<str, i32> = Rows::<str>::fromkeys;",
      "fromkeys",
      "expected [str], found i32",
    ),
    (
      "let f = dict::<Missing, int>::fromkeys;",
      "Missing",
      "unknown type",
    ),
    (
      "let f: (str) => dict<str, None> = dict::<str, Missing>::fromkeys;",
      "Missing",
      "unknown type",
    ),
  ] {
    let src = source.replace("BODY", body);
    let pkg = Package::single(&src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    assert_eq!(&src[err.span.start..err.span.end], name, "{body}");
  }
}

#[test]
fn qualified_callbacks_share_private_bodies_by_operation_and_signature() {
  let src = r#"
  type Packet = bytes;
  type Rows<V> = dict<str, V>;
  fn main() {
    let codecs: [(str) => bytes] = [bytes::fromhex, REPEAT];
    let tables: [(bytes, bytes) => bytes] = [bytes::maketrans, bytearray::maketrans];
    let build: [(str, int) => Rows<int>] = [
      dict::fromkeys, dict::<str, int>::fromkeys, Rows::fromkeys, Rows::<int>::fromkeys
    ];
    let words: [(str) => [str]] = [list, list::<str>];
    let from_text: (str) => bytearray = bytearray::fromhex;
    let from_bytes: (bytes) => bytes = Packet::fromhex;
    println(codecs[1]("41"), tables[0](b"A", b"B"), build[0]("ab", 3));
    println(words[0]("go"), from_text("62"), from_bytes(b"43"));
  }
  "#;
  let repeated = vec!["Packet::fromhex"; 512].join(", ");
  let pkg = Package::single(src.replace("REPEAT", &repeated));
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let members = program
    .functions
    .iter()
    .filter(|f| f.name.starts_with("$member_"));
  assert_eq!(members.clone().count(), 5);
  assert!(members.clone().all(|f| !f.public));
  assert_eq!(
    members
      .filter(|f| f.name.starts_with("$member_bytes_fromhex_"))
      .count(),
    2
  );
  assert_eq!(
    program
      .functions
      .iter()
      .filter(|f| f.name.starts_with("$prelude_list_"))
      .count(),
    1
  );
}

#[test]
fn unresolved_placeholders_report_the_missing_position() {
  for (stmt, argument) in [
    ("let v = Result::<_, str>::Err(\"x\");", 0),
    ("let v = Result::<_, _>::Ok(1);", 1),
    ("let v = Marker::<_> {};", 0),
    ("let v = dict::<str, _>();", 0),
    ("let v = list::<_>();", 0),
    ("let v = pick::<_, str>;", 0),
    ("let v = unused::<i32, _>(4);", 0),
    ("let f: (i32) => i32 = unused::<_, _>;", 1),
    ("let v = Marker::<_>::make::<_>();", 0),
    ("let v = Marker::<int>::make::<_>();", 0),
  ] {
    let src = format!(
      "struct Marker<T> {{}}
      impl<T> Marker<T> {{ fn make<U>() -> i32 {{ 0 }} }}
      fn pick<A, B>(x: A, y: B) -> A {{ x }}
      fn unused<A, B>(x: A) -> A {{ x }}
      fn main() {{ {stmt} }}"
    );
    let pkg = Package::single(&src);
    let error = pkg.check().unwrap_err();
    let offset = src.match_indices('_').nth(argument).unwrap().0;
    assert_eq!(error.message, "cannot infer this type argument", "{stmt}");
    assert_eq!(
      (error.span.start, error.span.end),
      (offset, offset + 1),
      "{stmt}"
    );
    assert!(pkg.render(&error).contains("Replace `_`"), "{stmt}");
  }
}

#[test]
fn placeholders_cannot_change_explicit_or_stored_types() {
  for (body, message) in [
    ("let t: _ = 1;", "whole type argument"),
    ("let t: Option<_> = Option::Some(3);", "whole type argument"),
    ("id::<Option<_>>(Option::Some(1));", "whole type argument"),
    ("pair::<_>(1, 2);", "expects 2 type arguments"),
    ("pair::<_, _, _>(1, 2);", "expects 2 type arguments"),
    ("pair::<_, Missing>(1, 2);", "unknown type `Missing`"),
    ("len::<_>([true]);", "does not take type arguments"),
    (
      "let f = id::<int>; f::<_>(2);",
      "cannot take type arguments",
    ),
    (
      "let n = 1; pair::<int, _>(n, 2);",
      "expected int, found i32",
    ),
    (
      "let n = 1; dict::<int, _>([(n, 3)]);",
      "expected int, found i32",
    ),
    (
      "let n = 1; dict::<_, int>([(3, n)]);",
      "expected int, found i32",
    ),
    ("dict::<[i32], _>();", "orderable scalar key"),
    ("set::<_>([[1]]);", "orderable scalar key"),
    ("Result::<_, str>::Err(3);", "expected str, found i32"),
    ("let f: (str) => i32 = id::<_>;", "no matching reference"),
    (
      "let x: Choice = Result::<_, str>::Err(\"x\");",
      "cannot infer this type argument",
    ),
    (
      "let base = Tag { a: 3, b: true }; Tag::<int, _> { b: true, ..base };",
      "expected Tag<int, bool>",
    ),
  ] {
    let src = format!(
      "type Choice = Result<i32, str> | Result<int, str>;
      struct Tag<A, B> {{ a: A, b: B }}
      fn id<T>(x: T) -> T {{ x }}
      fn pair<A, B>(x: A, y: B) -> (A, B) {{ (x, y) }}
      fn main() {{ {body} }}"
    );
    let pkg = Package::single(src);
    let error = pkg.check().unwrap_err();
    assert!(
      error.message.contains(message),
      "{body} expected {message}\n{}",
      pkg.render(&error)
    );
  }
}

#[test]
fn in_scope_parameters_are_fixed_even_when_another_position_is_open() {
  for body in [
    "fn f<X, Y>(x: X, y: Y) { pair::<X, _>(y, x); }",
    "fn f<X, Y>(x: X, y: Y) { pair::<_, X>(x, y); }",
    "fn f<_>(x: _) { pair::<_, str>(1, \"s\"); }",
    "fn f<_>(x: _) { let y: _ = 3; }",
  ] {
    let pkg = Package::single(format!(
      "fn pair<A, B>(x: A, y: B) -> (A, B) {{ (x, y) }} {body}"
    ));
    let error = pkg.check().unwrap_err();
    assert!(
      error.message.contains("expected T"),
      "{}",
      pkg.render(&error)
    );
  }
}
