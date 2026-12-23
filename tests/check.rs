use goolang::{Package, Source, ir::Program};
#[path = "support/guides.rs"]
mod guides;

fn check(source: &str) -> Program {
  let pkg = Package::single(source);
  pkg
    .check()
    .unwrap_or_else(|e| panic!("{}\n{source}", pkg.render(&e)))
}

#[track_caller]
fn assert_body_error(body: &str, expected: &str) {
  let pkg = Package::single(format!("fn main() {{ {body} }}"));
  let err = pkg.check().expect_err(body);
  assert!(
    err.message.contains(expected),
    "{body} should report {expected:?}\n{}",
    pkg.render(&err)
  );
}

#[test]
fn check_all_rfc_packages() {
  for (mut pkg, _) in guides::packages() {
    for _ in 0..2 {
      let code = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
      assert!(code.entry.is_some());
      pkg.sources.reverse();
    }
  }
}

#[test]
fn lambdas_generics_and_data() {
  let p = check(
    r#"
    struct Pair { a: i32, b: i32 }
    enum Step { Done, Move(Pair, i32) }
    type Num = i32 | bool;
    fn main() {
      let n = identity(2);
      let step = Step::Move(Pair { b: n, a: 1 }, 4);
      let t = match step {
        Step::Done => (0, false),
        Step::Move(p, d) if d > 0 => (p.a + p.b + d, true),
        Step::Move(_, _) => (-1, false),
      };
      let mut xs: [Num] = [t.0, t.1];
      xs = xs.append(false);
      let plus: (i32) => i32 = x => x + n;
      let ys = xs.map(x => if x is bool { if x { 1 } else { 0 } } else { plus(x) });
      let ok = ys.filter(x => x > 0).any(x => x == 9);
      assert(ok && apply(5, plus) == 7);
    }
    fn identity<T>(v: T) -> T { v }
    fn apply<T>(v: T, f: (T) => T) -> T { f(v) }
  "#,
  );
  assert_eq!(p.functions.len(), 7);
}

#[test]
fn loop_control_and_early_returns() {
  check(
    r#"
    pub fn count(n: i32) -> i32 {
      if n < 0 { return 0; }
      let mut acc = 0;
      for i in 1..=n {
        if i % 2 == 0 { continue; }
        acc += i;
      }
      while acc > 100 {
        acc -= 10;
        if acc == 90 { break; }
      }
      for ch in "héllo" { acc += ch.len(); }
      if acc > 0 { return acc; } else { return 0; }
    }
  "#,
  );
}

#[test]
fn reject_errors_in_unused_functions_and_local_scopes() {
  let cases = [
    (
      "fn main() {} fn hidden() -> i32 { true }",
      "expected i32, found bool",
    ),
    ("pub const memory: i32 = 0;", "reserved host export"),
    ("fn f() { let x = y; let y = 1; }", "unknown name"),
    ("fn f() { let x = 0; x = 1; }", "immutable"),
    ("fn f() { let mut x = 0; x = true; }", "expected i32"),
    ("fn f() { if 1 { } }", "expected bool"),
    ("fn f() { break; }", "outside a loop"),
    ("fn f() { return; let later = 2; }", "unreachable"),
    ("fn f() { let xs = []; }", "empty list"),
    ("fn f() { let xs = [1, false]; }", "expected i32"),
    (
      "fn f() { let x: i32 = 2147483648; }",
      "outside the i32 range",
    ),
    (
      "fn f(v: float) { match v { -0.0 => (), 0.0 => (), _ => () } }",
      "unreachable match",
    ),
    (
      "fn f(v: complex) { match v { 0j => (), -0j => (), _ => () } }",
      "unreachable match",
    ),
    ("fn f() { let fun = x => x; }", "cannot infer"),
    ("fn f(x: (i32) => i32) { println(x); }", "cannot display"),
    ("fn f<T>(x: [T]) -> str { repr(x) }", "cannot display"),
    (
      "struct Pair { apply: (i32) => i32 } fn f(x: Pair | None) { println(x); }",
      "cannot display (i32) => i32",
    ),
    (
      "fn f() { let xs = [1].filter(x => x + 1); }",
      "expected bool",
    ),
    (
      "fn f() { let mut m = 0; let f = (x: i32) => { m += x; }; }",
      "immutable",
    ),
    (
      "fn f(b: bool) -> i32 { match b { true => 1 } }",
      "non-exhaustive",
    ),
    (
      "fn f(b: bool) { match b { _ => (), true => () } }",
      "unreachable match",
    ),
    (
      "enum E { A, B } fn f(e: E) { match e { E::A => (), E::B if true => () } }",
      "E::B",
    ),
    ("enum E { A(i32) } fn f() { E::A(); }", "variant fields"),
    (
      "type U = i32 | str; fn f(x: U) { match x { n: bool => (), _ => () } }",
      "not a member",
    ),
    ("struct P { x: i32 } fn f() { P {}; }", "missing field"),
    ("fn f() { let xs = (1, true); xs.2; }", "no field"),
    ("fn f() { fncall(1); }", "unknown function"),
    ("fn f() { f(1); }", "expected 0 arguments"),
    (
      "multi fn f(x: i32 | str) {} multi fn f(x: i32 | bool) {} fn main() { f(1); }",
      "ambiguous",
    ),
    (
      "fn f<T>(x: T, y: T) {} fn main() { f(1, true); }",
      "expected i32",
    ),
  ];
  for (source, needle) in cases {
    let pkg = Package::single(source);
    let error = pkg.check().expect_err(source);
    assert!(
      error.message.contains(needle),
      "{source}\n{}",
      pkg.render(&error)
    );
  }
}

#[test]
fn result_lifting_is_confined_to_return_values() {
  for (source, message) in [
    (
      "fn f() { let r: Result<i32, str> = 1; }",
      "expected Result<i32, str>, found i32",
    ),
    (
      "fn take(r: Result<i32, str>) {} fn f() { take(1); }",
      "expected Result<i32, str>, found i32",
    ),
    (
      "fn f() -> Result<i32, str> { let x: Result<i32, str> = 1; x }",
      "expected Result<i32, str>",
    ),
    (
      "fn f() -> Result<i32, str> { [1] }",
      "expected i32, found [i32]",
    ),
    (
      "fn f() -> Result<i32, str> { Result::Err(1) }",
      "expected str, found i32",
    ),
    (
      "fn f(x: Result<i32, str>) -> i32? { x! }",
      "cannot propagate",
    ),
    (
      "fn f(x: i32?) -> Result<i32, str> { x! }",
      "cannot propagate",
    ),
    (
      "fn f() -> Result<int, str> { return; }",
      "expected int, found None",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().expect_err(source);
    assert!(
      err.message.contains(message),
      "{source}: {}",
      pkg.render(&err)
    );
    if source.contains("x: i32?") {
      assert!(err.help.as_ref().is_some_and(|s| s.contains("ok_or")));
    }
  }
}

#[test]
fn transparent_enums_reject_ambiguous_shapes_and_keep_nominal_identity() {
  for (source, message) in [
    ("#[transparent] struct S {}", "requires an enum"),
    ("#[transparent] fn f() {}", "requires an enum"),
    ("#[transparent] #[transparent] enum A { B }", "duplicate"),
    ("#[transparent] enum A { B(int, str) }", "at most one field"),
    ("#[transparent] enum A { B, C }", "overlapping"),
    ("#[transparent] enum A { B, C(i32?) }", "overlapping"),
    (
      "#[transparent] enum A { B(str | int), C(bool | str) }",
      "overlapping",
    ),
    (
      "type Label = str; #[transparent] enum A { B(str), C(Label) }",
      "overlapping",
    ),
    ("#[transparent] enum A<T> { B(T), C(str) }", "cannot prove"),
    (
      "#[transparent] enum A<T> { B([T]), C([i32]) }",
      "cannot prove",
    ),
    (
      "#[transparent] enum A { B(int) } fn f(a: A) -> int { a }",
      "expected int, found A",
    ),
    (
      "#[transparent] enum A { B(str), C(bool) } fn f(a: A) -> bool { match a { A::B(_) => true } }",
      "A::C",
    ),
    ("enum A { B(str) } fn f() -> A { \"text\" }", "expected A"),
    (
      "#[transparent] enum A { X(str) } #[transparent] enum B { Y(str) } fn f(a: A) -> B { a }",
      "expected B, found A",
    ),
    (
      "#[transparent] enum A { X(str) } #[transparent] enum B { Y(str) } multi fn f(a: A) {} multi fn f(b: B) {} fn main() { f(\"x\"); }",
      "ambiguous call",
    ),
  ] {
    let package = Package::single(source);
    let err = package.check().expect_err(source);
    assert!(
      package.render(&err).contains(message),
      "{source}\n{}",
      package.render(&err)
    );
  }
}

#[test]
fn transparent_storage_is_the_payload_or_its_existing_union() {
  use goolang::ir::{Inst, Op};
  let program = check(
    r#"
    #[transparent]
    enum Input { Binary(bytes), Text(str) }
    #[transparent]
    enum Name { Text(str) }
    pub fn wrap(s: str) -> Name { Name::Text(s) }
    pub fn unwrap(n: Name) -> str { let Name::Text(s) = n; s }
    pub fn forward(x: str | bytes) -> Input { x }
    pub fn explicit(s: str) -> Input { Input::Text(s) }
    pub fn implicit(s: str) -> Input { s }
    pub fn plain(s: str) -> str | bytes { s }
    pub fn tagged(s: str) -> Result<str, str> { Result::Err(s) }
    "#,
  );
  let body = |name| {
    &program
      .functions
      .iter()
      .find(|f| f.name == name)
      .unwrap()
      .body
  };
  for name in ["wrap", "unwrap", "forward"] {
    assert!(
      matches!(body(name).as_slice(), [Inst::Return(1)]),
      "{name} {:?}",
      body(name)
    );
  }
  for name in ["implicit", "explicit"] {
    assert_eq!(
      serde_json::to_vec(body(name)).unwrap(),
      serde_json::to_vec(body("plain")).unwrap()
    );
  }
  assert!(matches!(body("tagged").as_slice(), [
    Inst::Set(dest, Op::MakeResult { failed: true, payload: 1 }), Inst::Return(value),
  ] if dest == value));
}

#[test]
fn context_probes_preserve_ordinary_recursion_and_nested_lambdas() {
  let plain = r#"
    fn enter(n: i32) {}
    fn exit(n: i32) {}
    fn run(n: i32) {
      if n > 0 { run(n - 1); }
      with n {}
    }
  "#;
  check(plain);
  let pending = Package::single(plain.replace(
    "fn exit(n: i32) {}",
    "fn exit(n: i32, s: Result<(), i32>) -> Result<(), str> {}",
  ));
  assert!(
    pending
      .check()
      .unwrap_err()
      .message
      .contains("recursive result")
  );

  // Every lambda contains a manager that leaves its result unchanged.
  // The preliminary pass must visit each nested body only once.
  check(&format!(
    "{plain} fn main() {{ let v = 1; {} 3 {} ; }}",
    "let f = () => { with v {} ".repeat(18),
    " }; f()".repeat(18),
  ));
}

#[test]
fn context_exit_signatures_and_error_destinations_are_checked_separately() {
  let code = r#"
    struct Guard {}
    impl Guard {
      fn enter(self) {}
      fn exit(self, s: Result<(), i32>) -> Result<(), str> {}
    }
    fn run(x: Result<i32, i32>) -> Result<i32, str> {
      with (Guard {}) { x! }
      42
    }
  "#;
  check(code);
  for (before, after, message) in [
    (
      "s: Result<(), i32>",
      "s: i32?",
      "must accept a Result<(), E> status",
    ),
    (
      "s: Result<(), i32>",
      "s: Result<str, i32>",
      "must accept a Result<(), E> status",
    ),
    (
      "-> Result<(), str> {}",
      "-> str? { None }",
      "must return Result<(), F>",
    ),
    (
      "-> Result<(), str> {}",
      "-> Result<i32, str> { 0 }",
      "must return Result<(), F>",
    ),
    (
      "fn exit(self, s: Result<(), i32>)",
      "#[protocol(exit)] fn leave(self, s: i32?)",
      "protocol `exit` with a status requires",
    ),
    (
      "fn exit(self, s: Result<(), i32>) -> Result<(), str>",
      "#[protocol(exit)] fn leave(self, s: Result<(), i32>)",
      "protocol `exit` with a status requires",
    ),
    (
      "x: Result<i32, i32>",
      "x: Result<i32, str>",
      "to context manager `exit` expecting Result<(), i32>",
    ),
    (
      "x!",
      "None!",
      "to context manager `exit` expecting Result<(), i32>",
    ),
    (
      "-> Result<i32, str>",
      "-> i32",
      "context manager `exit`: cannot propagate",
    ),
    (
      "-> Result<i32, str>",
      "-> Result<i32, i32>",
      "from a function returning Result<i32, i32>",
    ),
    ("x! }\n      42", "return x; }", "expected i32, found None"),
    ("x!", "return 1;", "unreachable expression"),
    ("x!", "Result::Ok([])", "cannot infer the element type"),
  ] {
    let pkg = Package::single(code.replace(before, after));
    let err = pkg.check().expect_err(after);
    assert!(
      err.message.contains(message),
      "{after}\n{}",
      pkg.render(&err)
    );
  }
}

#[test]
fn inferred_result_contracts_need_a_success_type_and_a_base_signature_for_recursion() {
  for (source, expected) in [
    ("fn a() { b()! } fn b() { a()! }", "recursive result"),
    (
      "fn one(x: i32?) { if x.is_none() { return true; } x! }",
      "incompatible inferred successes",
    ),
    (
      "#[test] fn hidden() { None!; }",
      "test cannot return an inferred Result",
    ),
    (
      "struct M {} impl M { #[protocol(exit)] fn leave(self) { None!; } }",
      "exit",
    ),
    ("fn f(x: i32?) -> () { x!; }", "cannot propagate"),
  ] {
    let pkg = Package::single(source);
    let error = pkg.check().expect_err(source);
    assert!(
      error.message.contains(expected),
      "{source}\n{}",
      pkg.render(&error)
    );
  }
  check("fn a(x: i32?) -> Result<i32, NoneError> { b(x)! } fn b(x: i32?) { a(x)! }");
}

#[test]
fn type_arguments_and_propagation_must_be_consistent() {
  for (source, error) in [
    ("fn f(x: Option<int>) -> Option<int> { x? }", "postfix `!`"),
    ("fn f(x: Option) {}", "expects 1 type arguments"),
    ("fn f(x: Result<i32>) {}", "expects 2 type arguments"),
    ("fn f(x: i32<bool>) {}", "expects 0 type arguments"),
    ("struct A<T, T> { x: T }", "duplicate type parameter"),
    (
      "struct Pair<T> { x: T, y: T } fn f() { Pair { x: true, y: 1 }; }",
      "expected bool",
    ),
    (
      "fn f() { let x = Result::Err(false); }",
      "cannot infer all type arguments",
    ),
    (
      "fn f() -> Result<i32, bool> { Result::Err(1) }",
      "expected bool",
    ),
    ("fn f() { let _ = 1!; }", "cannot propagate"),
    ("fn f(x: Option<i32>) -> i32 { x! }", "cannot propagate"),
    (
      "fn f(x: Result<i32, str>) -> Result<i32, i32> { Result::Ok(x!) }",
      "cannot propagate",
    ),
    (
      "fn f(x: Option<i32>) -> Result<i32, bool> { Result::Ok(x!) }",
      "cannot propagate",
    ),
    (
      "enum User<T> { Some(T) } fn f(x: User<i32>) -> User<i32> { User::Some(x!) }",
      "cannot propagate",
    ),
    (
      "type X = Option<i32>; fn f(x: Option<bool>) { match x { X::Some(i) => (), _ => () } }",
      "expected bool | None",
    ),
  ] {
    let e = Package::single(source).check().expect_err(source);
    assert!(e.message.contains(error), "{source}: {e}");
  }
}

#[test]
fn generic_types_resolve_across_the_package() {
  let mut pkg = Package::single(
    "
    use pair::{Pair, first};
    type Nested = Option<Pair<i32>>;
    fn main() {
      let field: Nested = Option::Some(Pair { a: 1, b: 2 });
      let v: Option<Option<i32>>=Option::Some(Option::None);
      let check: Option<i32>=Option::Some(8 >> 2);
      println(first(field));
    }
  ",
  );
  pkg.sources.push(Source {
    path: "pair.goo".into(),
    text: "
    fn first(x: main::Nested) -> i32 {
      match x { Option::Some(p) => p.a, Option::None => -1 }
    }
    struct Pair<T> { a: T, b: T }
  "
    .into(),
  });
  for _ in 0..2 {
    pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    pkg.sources.reverse();
  }
}

#[test]
fn long_alias_and_constant_chains_do_not_depend_on_the_call_stack() {
  let mut items = vec!["fn main() { println(c0); }".to_owned()];
  for i in 0..2048 {
    items.push(format!("type A{i} = A{};", i + 1));
    items.push(format!("const c{i}: A{i} = c{} + 1;", i + 1));
  }
  items.push("type A2048 = i32; const c2048: i32 = 0;".into());
  for _ in 0..2 {
    let p = check(&items.join("\n"));
    assert!(matches!(
      p.functions[0].body[0],
      goolang::ir::Inst::Set(_, goolang::ir::Op::Int(2048))
    ));
    items.reverse();
  }
}

#[test]
fn cycle_diagnostics_only_show_the_cycle() {
  let source = "type A = B; type B = [C]; type C = Option<B>;";
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "type alias cycle: B -> C -> B");
  let source = "const a: i32 = b; const b: i32 = c; const c: i32 = 1 + b;";
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.message, "constant cycle: b -> c -> b");
}

#[test]
fn tests_are_checked_and_linked_as_independent_roots() {
  let package = Package::single(
    "pub fn answer() -> i32 { 42 }
    fn main() { assert(false); }
    #[test] fn passes() { assert(answer() == 42); }
    #[test] fn fails() { assert(false); }",
  );
  let regular = package.check().unwrap();
  assert_eq!(regular.functions.len(), 2);
  let suite = package.test_suite("pass").unwrap();
  assert_eq!(suite.names().collect::<Vec<_>>(), ["passes"]);
  assert_eq!(suite.program.entry, None);
  assert_eq!(suite.program.functions.len(), 2);
  assert!(!suite.program.functions[0].public);
  for (bad, message) in [
    ("pub fn check() {}", "invalid test function"),
    ("multi fn check() {}", "invalid test function"),
    ("fn check<T>() {}", "invalid test function"),
    ("fn check(x: bool) {}", "invalid test function"),
    ("fn check() -> bool { true }", "invalid test function"),
    ("fn main() {}", "invalid test function"),
    ("fn memory() {}", "reserved host export"),
    (
      "fn check() {} #[test] fn check() {}",
      "duplicate package name",
    ),
    ("type Size = i32;", "requires a function"),
    ("fn check() { assert(1); }", "expected bool"),
  ] {
    let err = Package::single(format!("#[test] {bad}"))
      .check()
      .unwrap_err();
    assert!(err.message.contains(message), "{bad}: {err}");
  }
}

#[test]
fn duplicate_declarations_reference_both_source_locations() {
  for (first, second) in [
    ("fn score() {}", "fn score() {}"),
    ("struct score {}", "type score = bool;"),
    ("multi fn score(x: i32) {}", "multi fn score(n: i32) {}"),
  ] {
    let pkg = Package::single(format!("\n  {first}\n{second}"));
    let message = pkg.render(&pkg.check().unwrap_err());
    let col = |source: &str| source.find("score").unwrap() + 1;
    assert!(
      message.contains(&format!("main.goo:3:{}", col(second))),
      "{message}"
    );
    assert!(
      message.contains(&format!("first declared at main.goo:2:{}", col(first) + 2)),
      "{message}"
    );
  }
}

#[test]
fn repeated_expansion_produces_a_diagnostic_without_unbounded_cloning() {
  let mut aliases = String::from("type A0 = i32;");
  let mut deep = aliases.clone();
  let mut values = String::from("fn f() { let a0 = true;");
  let mut constants = String::from("const a0: str = \"x\";");
  for n in 1..=200 {
    let i = n - 1;
    aliases.push_str(&format!("type A{n} = (A{i}, A{i});"));
    deep.push_str(&format!("type A{n} = [A{i}];"));
    values.push_str(&format!("let a{n} = (a{i}, a{i});"));
    constants.push_str(&format!("const a{n}: str = a{i} + a{i};"));
  }
  values.push('}');
  let calls = format!(
    "fn pair<T>(x: T) -> (T, T) {{ (x, x) }} fn f() {{ let a = {}1{}; }}",
    "pair(".repeat(20),
    ")".repeat(20)
  );
  for source in [aliases, deep, values, calls] {
    let err = Package::single(source).check().unwrap_err();
    assert_eq!(err.message, "expanded type is too large");
  }
  let err = Package::single(constants).check().unwrap_err();
  assert!(err.message.contains("string constant exceeds"));
}

#[test]
fn closures_only_store_the_names_they_use() {
  use goolang::ir::{Inst, Op};
  let program = check(
    "
    fn main() {
      let x = 1;
      let y = 2;
      let z = 3;
      let add: (i32) => i32 = n => x + n + x;
      let double: (i32) => i32 = x => x + x;
      let make: () => () => i32 = () => () => y;
      println(add(0), double(1), make()());
    }
  ",
  );
  let sizes = program
    .functions
    .iter()
    .flat_map(|f| &f.body)
    .filter_map(|inst| match inst {
      Inst::Set(_, Op::Closure(_, slots)) => Some(slots.len()),
      _ => None,
    })
    .collect::<Vec<_>>();
  assert_eq!(sizes, [1, 0, 1, 1]);
}

#[test]
fn overloads_need_a_unique_most_specific_signature() {
  for (source, message) in [
    (
      "multi fn f(v: i32 | str) {}
      multi fn f(v: i32 | bool | ()) {} fn main() { f(1); }",
      "ambiguous",
    ),
    (
      "multi fn f<T,U>(x: T, y: U) {} multi fn f<T,U>(x: U, y: T) {}",
      "duplicate overload",
    ),
    (
      "multi fn f<T>(x: T, y: T) {} multi fn f<T>(x: T, y: i32) {}
      fn main() { f(1, 2); }",
      "ambiguous",
    ),
    ("fn f(x: i32 | bool) -> i32 | str { x }", "expected"),
    (
      "fn f(x: [bool | i32]) -> [i32 | bool | str] { x }",
      "expected",
    ),
    (
      "fn f() { let mut x: i32 | str = 5; if x is i32 { let y: i32 = x; } }",
      "expected",
    ),
  ] {
    let err = Package::single(source).check().unwrap_err();
    assert!(err.message.contains(message), "{source}: {err}");
  }
}

#[test]
fn scalar_kinds_are_static_and_bad_literals_have_diagnostics() {
  for (code, message) in [
    ("2j < 3j", "invalid operands"),
    ("true + 1n", "invalid operands"),
    ("1n & 2.0", "invalid operands"),
    ("b\"text\" + \"text\"", "invalid operands"),
    ("complex(1j, 2j)", "invalid operands"),
    ("bytes(\"text\")", "invalid operand"),
    ("b\"海\"", "ASCII"),
    (r#"b"\xF""#, "two hexadecimal digits"),
    ("10n ** 2.5", "invalid operands"),
    ("1.2.3", "no field"),
    ("1e+", "digit group"),
    ("0x1j", "invalid numeric"),
    ("1.0n", "invalid numeric"),
    ("2__0n", "invalid base"),
    ("int(None)", "invalid operand"),
  ] {
    let package = Package::single(format!("fn main() {{ let x = {code}; }}"));
    let error = package.check().unwrap_err();
    assert!(
      error.message.contains(message),
      "{code}: {}",
      package.render(&error)
    );
  }
  for (source, error) in [
    (
      "fn main() { let mut x: int = 3; x /= 2; }",
      "expected int, found float",
    ),
    ("fn main() { let a: i32 = 1n; }", "expected i32"),
    ("const BAD: int = 1n << -1;", "negative shift count"),
    ("const BAD: int = 1n << 1000000000000;", "resource limit"),
    ("const BAD: int = 10 ** -1;", "negative integer exponent"),
    ("const BAD: float = 1n / 0;", "division by zero"),
    (
      "const C: int = int(D); const D: int = int(C);",
      "constant cycle",
    ),
    (
      "fn f(a: int | None) -> int { match a { v: int => v } }",
      "non-exhaustive",
    ),
  ] {
    let pkg = Package::single(source);
    let diag = pkg.check().unwrap_err();
    assert!(
      diag.message.contains(error),
      "{source}: {}",
      pkg.render(&diag)
    );
  }
}

#[test]
fn invalid_collection_types_and_operations_have_diagnostics() {
  for (expression, expected) in [
    (r#"{"a": 1, "b": "x"}"#, "expected i32"),
    ("{[1]: 2}", "orderable scalar key"),
    ("{1j, 2j}", "orderable scalar key"),
    ("{1, true}", "expected i32"),
    ("set()", "cannot infer"),
    ("dict()", "cannot infer"),
    ("dict([1,2])", "key-value pairs"),
    ("dict([(1,2,3)])", "exactly two"),
    ("{1, 2}[0]", "cannot index"),
    (r#"{"x": 42}[0]"#, "expected str"),
    ("{1, 2} | {true,}", "invalid operands"),
    ("{1: 2}.add(1)", "cannot call"),
    ("1 in 2", "membership requires"),
    ("i32(1) in {1n,}", "expected int, found i32"),
  ] {
    let pkg = Package::single(format!("fn main() {{ let x = {expression}; }}"));
    let e = pkg.check().unwrap_err();
    assert!(
      e.message.contains(expected),
      "{expression}: {}",
      pkg.render(&e)
    );
  }
  for src in [
    "type Bad = dict<[i32], i32>;",
    "fn f<K>(xs: set<[K]>) {}",
    "type Key = complex; type Bad = frozenset<Key>;",
  ] {
    assert!(
      Package::single(src)
        .check()
        .unwrap_err()
        .message
        .contains("orderable scalar key")
    );
  }
}

#[test]
fn range_and_buffer_type_errors() {
  for (body, message) in [
    ("let r = range();", "one, two or three"),
    ("let r = range(3.0);", "expected i32"),
    ("let r = range(1, 2, 3, 4);", "one, two or three"),
    ("let x = memoryview([1, 2]);", "memoryview requires"),
    ("let x = bytearray([true]);", "integer elements"),
    ("let a = bytearray(1); a[0] = 1;", "immutable"),
    ("let mut a = bytearray(1); a[0] = false;", "expected i32"),
    (
      "let mut a = memoryview(b\"x\"); a[0] = 0;",
      "requires a bytearray",
    ),
    ("let mut xs = [2]; xs[0] = false;", "expected i32"),
    ("let xs = [2]; xs[0] = 3;", "immutable"),
    ("let v = [1, 2][true..];", "expected i32"),
    ("let n = 10[..];", "cannot slice"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn annotations_distinguish_byte_literals_from_existing_byte_strings() {
  for (body, message, help) in [
    (
      r#"let mut data = b"goo"; data[0] = 71;"#,
      "requires a bytearray",
      "let mut data: bytearray",
    ),
    (
      r#"let x = b"goo"; let data: bytearray = x;"#,
      "expected bytearray, found bytes",
      "bytearray(value)",
    ),
    (
      r#"let data: bytearray = b"goo"; data[0] = 71;"#,
      "cannot assign to immutable",
      "let mut",
    ),
  ] {
    let package = Package::single(format!("fn main() {{ {body} }}"));
    let err = package.check().unwrap_err();
    assert!(err.message.contains(message), "{}", package.render(&err));
    assert!(
      err.help.as_deref().unwrap().contains(help),
      "{}",
      package.render(&err)
    );
  }
}

#[test]
fn destructuring_reports_shape_scope_and_binding_errors() {
  for (body, expected) in [
    (
      "let (a, b) = (1, 2, 3);",
      "tuple has 3 fields, pattern has 2",
    ),
    ("let (a,) = 1;", "expected a tuple, found i32"),
    ("let () = (1,);", "tuple has 1 field, pattern has 0"),
    (
      "let (a, (a, _)) = (1, (2, 3));",
      "duplicate pattern binding `a`",
    ),
    (
      "let Item { left, left: _, .. } = item;",
      "duplicate field `left`",
    ),
    ("let Item { absent, .. } = item;", "no field `absent`"),
    (
      "let Item { left } = item;",
      "missing field `right` in pattern",
    ),
    ("let Flag { left, .. } = item;", "cannot unpack Item<i32>"),
    ("let Other { .. } = item;", "unknown struct `Other`"),
    ("let Item { .., left } = item;", "`..` must end"),
    (
      "let Item { mut left: a, .. } = item;",
      "before the new binding",
    ),
    ("let mut (a, b) = (1, 2);", "before each mutable name"),
    (
      "let Option::Some(x) = Option::Some(1);",
      "can fail to match",
    ),
    ("let (0, y) = (1, 2);", "can fail to match"),
    ("let (x, mut y) = (1, 2); x = y;", "immutable"),
    ("for (x, y) in [item] {}", "expected a tuple"),
    ("for (k, v) in {1: true} {}", "expected a tuple, found i32"),
    ("for (x, y) in [(1, 2)] {} println(x);", "unknown name `x`"),
    ("for (x, x) in [(1, 2)] {}", "duplicate pattern binding `x`"),
    ("for (i,) in 0..2 {}", "expected a tuple, found i32"),
    (
      "match Option::Some((1, 2)) { Option::Some((x, x)) => (), _ => () }",
      "duplicate pattern binding `x`",
    ),
  ] {
    let pkg = Package::single(format!(
      "struct Item<T> {{ left: T, right: T }}
      type Flag = Item<bool>;
      fn f(item: Item<i32>) {{ {body} }}"
    ));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{body}: expected {expected} in {}",
      pkg.render(&err)
    );
    if expected.starts_with("duplicate") {
      assert!(err.previous.is_some(), "{body}");
    }
    if expected.starts_with("missing") || expected == "can fail to match" {
      assert!(err.help.is_some(), "{body}");
    }
  }
}

#[test]
fn text_methods_diagnose_mixed_kinds_counts_and_limits() {
  for (expr, expected) in [
    (
      r#"b"left|right".split("|")"#,
      "expected bytes, bytearray or memoryview, found str",
    ),
    (r#""tea".find(b"a")"#, "expected str, found bytes"),
    (r#""tea".replace("e", None)"#, "expected str, found None"),
    (
      r#"b"aa".rstrip(97)"#,
      "expected bytes, bytearray or memoryview, found i32",
    ),
    (r#""a".split(None, 1n)"#, "expected i32, found int"),
    (r#""a".replace("b")"#, "expects 3 to 4 arguments"),
    (r#"strip()"#, "expects 1 to 2 arguments"),
    (r#""x".split("x", 1, 2)"#, "expects 1 to 3 arguments"),
    (r#"1.find(1)"#, "requires text or a binary sequence"),
    (
      r#"b"".join(["a"])"#,
      "expects bytes, bytearray or memoryview items",
    ),
    (r#""".join([b"x"])"#, "expected str"),
    (
      r#"b"".join(b"no")"#,
      "expects bytes, bytearray or memoryview items",
    ),
    (r#"let x: str = b"x".strip()"#, "expected str, found bytes"),
    (
      r#"let raw = b"x"; let x: bytearray = raw.strip()"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: [bytearray] = memoryview(b"x").split()"#,
      "expected [bytearray]",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {expr}; }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{expr}: expected {expected} in {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn interpolation_reports_the_original_field_location() {
  for (field, message, fragment) in [
    (
      r#"f"{}""#,
      "expected an expression in an interpolation",
      "}",
    ),
    (r#"f"broken }""#, "unmatched `}`", "}"),
    (r#"f"{value""#, "unterminated interpolation field", "{"),
    (r#"f"{1}{2""#, "unterminated interpolation field", "{"),
    (r#"f"{1!z}""#, "unsupported interpolation conversion", "z"),
    (r#"f"{2!a:08x}""#, "text requires the `s` format", ":08x"),
    (r#"f"{1:02q}""#, "unknown format presentation", ":02q"),
    (r#"f"{1.0:08x}""#, "float requires a real number", ":08x"),
    (r#"f"{1j:.0%}""#, "complex numbers require", ":.0%"),
    (r#"f"{1j:0>8g}""#, "do not support zero fill", ":0>8g"),
    (r#"f"{-1:+z04d}""#, "`z` requires a real number", ":+z04d"),
    (
      r#"f"{1:.2d}""#,
      "integer format does not allow a precision",
      ":.2d",
    ),
    (r#"f"{1+}""#, "expected an expression", "}"),
    (r#"f"hello {f"内側 {missing}"}""#, "unknown name", "missing"),
    (r#"f"{1=!}""#, "unsupported interpolation conversion", "}"),
    (
      r#"f"{=}""#,
      "expected an expression in an interpolation",
      "=",
    ),
    (r#"f"{1 = 2}""#, "after an interpolation label", "2"),
    (r#"f"{s = =}""#, "after an interpolation label", "="),
    (r#"f"{p!r=}""#, "before the interpolation conversion", "="),
    (r#"f"{2=!z}""#, "unsupported interpolation conversion", "z"),
    (r#"f"{3=!a:04x}""#, "text requires the `s` format", ":04x"),
    (r#"f"{f"海 {missing=}"}""#, "unknown name", "missing"),
    (r#"f"{p=}""#, "cannot display () => i32", "p"),
    (r#"f"{1 2}""#, "expected `}`", "2"),
    (r#"f"{p}""#, "cannot display () => i32", "p"),
    (r#"f"prefix {12+foo()}""#, "unknown function", "foo"),
  ] {
    let mut pkg = Package::single("struct Point { compute: () => i32 }");
    let text = format!("fn message(p: main::Point) -> str {{\n  {field}\n}}");
    pkg.sources.push(Source {
      path: "more.goo".into(),
      text,
    });
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{field}: {}",
      pkg.render(&err)
    );
    assert_eq!(err.span.file, 1);
    assert_eq!(
      &pkg.sources[1].text[err.span.start..err.span.end],
      fragment,
      "{field}"
    );
  }
}

#[test]
fn interpolation_constants_follow_scalar_dependency_and_size_rules() {
  for (source, expected) in [
    (
      r#"const A: str = f"{B}"; const B: str = f"{f"{A}"}";"#,
      "constant cycle",
    ),
    (r#"const A: str = f"field {A}";"#, "constant cycle"),
    (
      r#"const A: str = f"{[1, 2]}";"#,
      "expected a scalar constant",
    ),
    (r#"const A: str = f"{1 / 0}";"#, "division by zero"),
    (r#"const A: str = f"{absent}";"#, "unknown constant"),
    (
      r#"const big: str = "梨" * 2796203; const total: str = f"{big}{big}";"#,
      "exceeds 16 MiB",
    ),
    (
      r#"fn bad() -> str { f"{ { return "x"; } }{oops}" }"#,
      "unknown name",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn nested_interpolation_is_bounded_and_malformed_strings_report_a_diagnostic() {
  let inner = "f\"{".repeat(8192);
  let outer = "}\"".repeat(8192);
  let deep = format!("fn main() {{ let x = {inner}0{outer}; }}");
  for (source, expected) in [
    (deep.as_str(), "nesting limit"),
    ("fn f() { f\"unfinished", "unterminated interpolated string"),
    ("fn f() { f\"{1}", "unterminated interpolated string"),
    ("fn f() { f\"{1", "unterminated interpolation field"),
    ("fn f() { f\"{ /* } */", "unterminated interpolation field"),
    ("fn f() { f\"\\q\"; }", "invalid string escape"),
  ] {
    let err = goolang::parse(source).unwrap_err();
    assert!(err.message.contains(expected), "{}", err.message);
  }
}

#[test]
fn comprehensions_check_inputs_bindings_guards_and_result_types() {
  for (body, expected) in [
    (r#"let x = [y for z in 0..5];"#, "unknown name `y`"),
    (r#"[i for i in i];"#, "unknown name `i`"),
    (r#"[i for i in 0..3]; println(i);"#, "unknown name `i`"),
    (r#"[i for i in 0..10 if i];"#, "expected bool, found i32"),
    (r#"[i for i in true];"#, "expected a sequence, found bool"),
    (r#"[i for i in 1n..2];"#, "expected i32, found int"),
    (r#"[a for (a, b) in [1]];"#, "expected a tuple, found i32"),
    (
      r#"[a for (a, a) in [(1, 2)]];"#,
      "duplicate pattern binding `a`",
    ),
    (
      r#"[x for Option::Some(x) in [Option::Some(1)]];"#,
      "this pattern can fail to match",
    ),
    (
      r#"[x for i in 0..1 if let x = i];"#,
      "this pattern always matches",
    ),
    (
      r#"{[n] for n in 0..1};"#,
      "[i32] is not an orderable scalar key",
    ),
    (
      r#"{[n]: n for n in 0..1};"#,
      "[i32] is not an orderable scalar key",
    ),
    (
      r#"let t: [str] = [1 for n in 0..1];"#,
      "expected str, found i32",
    ),
    (
      r#"let t: set<str> = {1 for i in 0..1};"#,
      "expected str, found i32",
    ),
    (
      r#"let t: dict<str, bool> = {"a": i for i in 0..1};"#,
      "expected bool, found i32",
    ),
    (r#"[x for x 0..3];"#, "expected `in`"),
    (
      r#"[x for x in xs,];"#,
      "expected `for`, `if` or `]` after comprehension clause",
    ),
    (r#"[i if i > 0 for i in xs];"#, "expected `,`"),
    (
      r#"[i for i in []];"#,
      "cannot infer the element type of an empty list",
    ),
    (
      r#"[{break;} for n in 0..10];"#,
      "cannot infer a comprehension result from an expression that always exits",
    ),
    (
      r#"[x for i in 0..5 if x > 0 for x in 0..i];"#,
      "unknown name `x`",
    ),
    (
      r#"let m: [str|i32] = [1,"2"]; [x + 1 for mut x in m if x is i32];"#,
      "invalid operands for Add: i32 | str and i32",
    ),
    (
      r#"[x for y in 0..1 if let Option::Some(x) = Option::Some(y)]; println(x);"#,
      "unknown name `x`",
    ),
  ] {
    assert_body_error(body, expected);
  }
  let clauses = "for x in 0..1 ".repeat(1024);
  let pkg = Package::single(format!("fn f() {{ [x {clauses}]; }}"));
  assert!(pkg.check().unwrap_err().message.contains("nesting limit"));
}

#[test]
fn structural_equality_checks_even_inactive_fields_and_finite_expansion() {
  for (source, expected) in [
    (
      "enum Shape<T> { Leaf, Next(Shape<[T]>) }
      pub fn eq(a: Shape<i32>, b: Shape<i32>) -> bool { a == b }",
      "expanded type is too large",
    ),
    (
      "struct A { p: i32 } struct B { p: i32 }
      fn compare(x: A, y: B) -> bool { x == y }",
      "invalid operands for Eq",
    ),
    (
      "struct Task { x: i32, f: (i32) => i32 }
      fn eq(a: Task, b: Task) -> bool { a == b }",
      "cannot compare a component",
    ),
    (
      "enum State { Off, On(() => str) }
      fn eq() -> bool { State::Off == State::Off }",
      "cannot compare a component",
    ),
    (
      "fn bad() -> bool { let callbacks: [(i32) => i32] = []; callbacks == [] }",
      "cannot compare a component",
    ),
    (
      "fn same<T>(x: T, y: T) -> bool { [x] == [y] }",
      "cannot compare a component",
    ),
    (
      "fn eq(x: [i32], y: [int]) -> bool { x == y }",
      "invalid operands for Eq",
    ),
    (
      "fn eq(x: i32 | str, y: float) -> bool { x == y }",
      "cannot compare",
    ),
    (
      "fn lt(x: [i32], y: [i32]) -> bool { x < y }",
      "invalid operands for Lt",
    ),
    (
      "fn eq() -> bool { [] == [] }",
      "cannot infer the element type",
    ),
    (
      "fn eq(a: Option<i32>, b: Option<int>) -> bool { a != b }",
      "cannot compare",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn comparison_helpers_are_shared_and_pruned_after_checking() {
  let p = check(
    "
    struct Row { value: i32 }
    type Alias = Row;
    fn unused(a: [str], b: [str]) -> bool { a == b }
    pub fn equal(a: [Row], b: [Alias]) -> bool { a == b && a == b }
    pub fn diff(a: [Alias], b: [Row]) -> bool { a != b }
  ",
  );
  let helpers = p
    .functions
    .iter()
    .filter(|f| f.name.starts_with("$equal"))
    .collect::<Vec<_>>();
  assert_eq!(helpers.len(), 2);
  assert!(helpers.iter().all(|f| !f.public && f.params.len() == 2));

  let mut defs = String::from("pub fn eq(x: T0, y: T0) -> bool { x == y }\n");
  for i in 0..1024 {
    defs.push_str(&format!("struct T{i} {{ inner: T{} }}\n", i + 1));
  }
  defs.push_str("struct T1024 { value: i32 }");
  let p = check(&defs);
  assert_eq!(p.functions.len(), 1026);
}

#[test]
fn display_requires_all_fields_and_bounds_generic_expansion() {
  for (src, expected, field) in [
    (
      "struct Job { run: () => i32 }
      fn show(x: Job) -> str { str(x) }",
      "cannot display () => i32",
      "run",
    ),
    (
      "enum Action { Reset, Callback((bool) => str) }
      fn show() -> str { repr(Action::Reset) }",
      "cannot display (bool) => str",
      "#1",
    ),
    (
      "struct Generic<T> { value: T }
      fn show<T>(x: Generic<T>) { println(x); }",
      "cannot display T0",
      "value",
    ),
    (
      "fn show<T>(x: Option<T>) { println(x); }",
      "cannot display T0",
      "match",
    ),
    (
      "enum Nest<T> { End, Next(Nest<[T]>) }
      fn show(x: Nest<i32>) { print(x); }",
      "expanded type is too large",
      "",
    ),
  ] {
    let pkg = Package::single(src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{src}: {}",
      pkg.render(&err)
    );
    if !field.is_empty() {
      assert!(
        err.help.as_ref().is_some_and(|h| h.contains(field)),
        "{}",
        pkg.render(&err)
      );
    }
  }
}

#[test]
fn display_and_equality_have_distinct_shared_private_helpers() {
  let p = check(
    "
    struct Boxed<T> { item: T }
    type Label = Boxed<str>;
    pub fn debug(x: Label, y: Boxed<str>) {
      println(x == y, x, y, str(y), x != y, repr(x));
    }
  ",
  );
  for prefix in ["$equal", "$display"] {
    let helpers: Vec<_> = p
      .functions
      .iter()
      .filter(|f| f.name.starts_with(prefix))
      .collect();
    assert_eq!(helpers.len(), 1);
    assert!(!helpers[0].public);
  }
}

#[test]
fn union_context_never_picks_the_first_of_multiple_candidates() {
  for (left, right, expr, message) in [
    (
      "Result<i32, str>",
      "Result<str, str>",
      "Result::Err(\"x\")",
      "cannot infer all type arguments",
    ),
    ("[i32]", "[str]", "[]", "cannot infer the element type"),
    (
      "[int]",
      "[bool]",
      "list()",
      "cannot infer the type of empty list",
    ),
    (
      "dict<int, bool>",
      "dict<str, i32>",
      "dict()",
      "cannot infer the type of empty dict",
    ),
    (
      "set<int>",
      "set<bool>",
      "set()",
      "cannot infer the type of empty set",
    ),
    (
      "((i32) => str)",
      "((str) => str)",
      "x => str(x)",
      "cannot infer the type of `x`",
    ),
    (
      "Option<str>",
      "None",
      "Option::<int>::None",
      "found int | None",
    ),
    (
      "Option<bytearray>",
      "None",
      "Option::Some(raw)",
      "expected bytearray | None, found bytes",
    ),
    (
      "[bytearray]",
      "None",
      "[raw]",
      "expected bytearray, found bytes",
    ),
    ("(int, str)", "bool", "(1, 2)", "expected str, found i32"),
    ("[str]", "int", "list::<bool>()", "found [bool]"),
  ] {
    for (a, b) in [(left, right), (right, left)] {
      let source = format!("fn test(raw: bytes) {{ let v: {a} | {b} = {expr}; }}");
      let pkg = Package::single(source.clone());
      let err = pkg.check().unwrap_err();
      assert!(
        err.message.contains(message),
        "{source}: {}",
        pkg.render(&err)
      );
    }
  }
}

#[test]
fn related_literals_require_complete_and_compatible_evidence() {
  for (body, message) in [
    (r#"let rows = [[], []];"#, "cannot infer the element type"),
    (
      r#"let entries = [Result::Err(0), Result::Err(1)];"#,
      "cannot infer all type arguments",
    ),
    (
      r#"let values = [Result::Ok(1), Result::Ok(2)];"#,
      "cannot infer all type arguments",
    ),
    (
      r#"let values = [Result::Ok(1), Result::Err(3), Result::Ok("wrong")];"#,
      "expected i32, found str",
    ),
    (
      r#"let values = [Option::None, Result::Ok(1)];"#,
      "cannot infer all type arguments",
    ),
    (r#"let values = [[1], ["x"]];"#, "expected i32, found str"),
    (
      r#"let values = [Option::None, Option::Some(1), Option::Some("x")];"#,
      "expected i32 | None, found str",
    ),
    (
      r#"let outcome = if true { Result::Ok(1) } else { Result::Ok(2) };"#,
      "cannot infer all type arguments",
    ),
    (
      r#"let callback = [x => x, (x: i32) => x];"#,
      "cannot infer the type of `x`",
    ),
    (
      r#"let values: [Option<str>] = [Option::None, Option::Some(7)];"#,
      "expected str | None, found i32",
    ),
    (
      r#"let xs = [Option::None, Option::Some(missing)];"#,
      "unknown name `missing`",
    ),
    (
      r#"let values = [Result::Ok(1), Result::Err("x"), Result::Err(None)];"#,
      "expected str, found None",
    ),
    (
      r#"let v = Result::Ok(1);"#,
      "cannot infer all type arguments",
    ),
    (
      r#"let n = [Option::None, Option::Some(1), Option::<int>::None];"#,
      "expected i32 | None, found int | None",
    ),
    (
      r#"let v = [Option::Some("x"),Option::Some(b"foo")];"#,
      "expected str | None, found bytes",
    ),
  ] {
    let pkg = Package::single(format!("fn f() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn related_literals_limit_lookahead_and_accept_an_explicit_type() {
  let results = format!("{}Result::Ok(1)", "Result::Err(false), ".repeat(12000));
  let pkg = Package::single(format!("fn f() {{ let values = [{results}]; }}"));
  let err = pkg.check().unwrap_err();
  assert!(err.message.contains("cannot infer all type arguments"));
  assert!(err.help.is_some());
  check(&format!(
    "fn f() {{ let values: [Result<i32, bool>] = [{results}]; }}"
  ));

  let fields = "i32, ".repeat(16382);
  let pkg = Package::single(format!(
    "type Wide = ({fields}); fn f(x: Wide) {{ let values = [Option::Some(x), None]; }}"
  ));
  let err = pkg.check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
}

#[test]
fn related_literals_preserve_deeply_nested_argument_types() {
  let mut some = "5".to_string();
  for _ in 0..40 {
    some = format!("Option::Some({some})");
  }
  check(&format!(
    "fn f() {{ let values = [Option::None, {some}]; }}"
  ));
}

#[test]
fn traversal_errors_report_input_start_shape_and_binding_types() {
  for (body, message) in [
    ("len();", "expected 1 argument, found 0"),
    ("range(3).reversed().get(true);", "expected i32, found bool"),
    ("zip(range(3))[4n];", "expected i32, found int"),
    ("zip().any(1);", "expected (None) => bool, found i32"),
    (r#"zip("a").sum();"#, "sum requires numeric elements"),
    (r#"zip("a").filter(x => x.0);"#, "expected bool, found str"),
    (
      "range(2).enumerate().fold(0, (a,p) => p);",
      "expected i32, found (i32, i32)",
    ),
    (r#""xz".reversed().map();"#, "expected 2 arguments, found 1"),
    ("{1,2}[0];", "cannot index set<i32>"),
    ("enumerate();", "enumerate expects an iterable"),
    ("enumerate(1);", "expected a sequence, found i32"),
    ("enumerate([1], 0n);", "expected i32, found int"),
    ("enumerate([1], 0, 1);", "enumerate expects an iterable"),
    ("enumerate([1], true);", "expected i32, found bool"),
    ("reversed();", "reversed expects exactly one iterable"),
    (
      "reversed(range(1), [3]);",
      "reversed expects exactly one iterable",
    ),
    ("reversed(0);", "expected a sequence, found i32"),
    (
      r#"let s: str = reversed("cat");"#,
      "expected str, found [str]",
    ),
    (
      "reversed([]);",
      "cannot infer the element type of an empty list",
    ),
    (
      "[1].reversed::<i32>();",
      "`reversed` does not take type arguments",
    ),
    (
      "let out: [int] = reversed([true]);",
      "expected int, found bool",
    ),
    ("zip(1);", "expected a sequence, found i32"),
    (
      "zip([], range(2));",
      "cannot infer the element type of an empty list",
    ),
    ("zip([0], None);", "expected a sequence, found None"),
    ("zip::<i32>([1]);", "`zip` does not take type arguments"),
    (
      "[1].enumerate::<str>();",
      "`enumerate` does not take type arguments",
    ),
    (
      "let out: [(i32, int)] = zip([0],[false]);",
      "expected int, found bool",
    ),
    (
      "for (a,b) in zip([1]) {}",
      "tuple has 1 field, pattern has 2",
    ),
    ("for (a,b) in zip() {}", "tuple has 0 fields, pattern has 2"),
    (
      "for (i,x) in [1].enumerate() { x = 2; }",
      "cannot assign to immutable `x`",
    ),
    (
      "let out: [i32] = enumerate([1]);",
      "expected [i32], found [(i32, i32)]",
    ),
  ] {
    let pkg = Package::single(format!("fn f() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn nested_direct_traversal_materializes_only_the_requested_result() {
  use goolang::ir::{Inst, Op};

  fn allocations(code: &[Inst], lists: &mut usize, tuples: &mut usize) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::ListWithCapacity(_)) => *lists += 1,
        Inst::Set(_, Op::Pack(_)) => *tuples += 1,
        Inst::If(_, yes, no) => {
          allocations(yes, lists, tuples);
          allocations(no, lists, tuples);
        }
        Inst::Loop(body) => allocations(body, lists, tuples),
        _ => (),
      }
    }
  }
  let program = check(
    r#"
    pub fn first(xs: [i32], ys: str) -> i32 {
      for (_, (x, _)) in xs.zip(ys).enumerate() { return x; }
      -1
    }
    pub fn last(xs: [i32], ys: str) -> i32 {
      for (_, (x, _)) in xs.zip(ys.reversed()).enumerate().reversed() { return x; }
      -1
    }
    pub fn kept(xs: [i32], ys: str) -> [i32] {
      [x for (_, (x, _)) in xs.zip(ys).enumerate()]
    }
    pub fn saved(xs: [i32], ys: str) -> [(i32, (i32, str))] {
      xs.zip(ys).enumerate()
    }
    pub fn rest(xs: [i32], ys: str) -> [(i32, str)] {
      [middle for (_, ..middle, _) in zip(xs, xs, ys, ys)]
    }
    pub fn discard(xs: [i32], ys: str) -> [str] {
      [last for (.., last) in zip(xs, xs, ys, ys)]
    }
    pub fn paired(xs: [i32], ys: str) -> [(i32, str)] {
      [pair for (_, pair) in xs.zip(ys).enumerate()]
    }
    pub fn whole(xs: [i32], ys: str) -> [(i32, (i32, str))] {
      [row for row in xs.zip(ys).enumerate()]
    }
    pub fn split(xs: [i32], ys: str) -> ([i32], [str]) {
      xs.zip(ys).unzip()
    }
    pub fn inner(xs: [i32], ys: str) -> ([i32], [(i32, str)]) {
      xs.zip(ys).enumerate().unzip()
    }
    pub fn linear(xs: [i32]) -> [i32] {
      xs.zip(xs).flatten()
    }
    pub fn retained(xs: [i32]) -> [(i32, i32)] {
      xs.enumerate().pairwise().flatten()
    }
  "#,
  );
  for (name, expected) in [
    ("first", (0, 0)),
    ("last", (0, 0)),
    ("kept", (1, 0)),
    ("saved", (1, 2)),
    ("rest", (1, 1)),
    ("discard", (1, 0)),
    ("paired", (1, 1)),
    ("whole", (1, 2)),
    ("split", (2, 1)),
    ("inner", (2, 2)),
    ("linear", (1, 0)),
    ("retained", (1, 2)),
  ] {
    let f = program.functions.iter().find(|f| f.name == name).unwrap();
    let (mut lists, mut tuples) = (0, 0);
    allocations(&f.body, &mut lists, &mut tuples);
    assert_eq!((lists, tuples), expected, "{name}");
  }
}

#[test]
fn character_code_types_arities_and_constant_diagnostics() {
  for (source, expected) in [
    ("fn f() { ord(); }", "expected 1 argument, found 0"),
    ("fn f() { chr(0, 1); }", "expected 1 argument, found 2"),
    ("fn f() { ord(1); }", "invalid operand for Ord: i32"),
    ("fn f() { chr(true); }", "invalid operand for Chr: bool"),
    ("fn f() { chr(1.0); }", "invalid operand for Chr: float"),
    (r#"fn f() { chr("a"); }"#, "invalid operand for Chr: str"),
    (
      r#"const X: i32 = ord("");"#,
      "exactly one Unicode scalar in constant",
    ),
    (
      r#"const X: i32 = ord("é");"#,
      "exactly one Unicode scalar in constant",
    ),
    (
      r#"const X: i32 = ord(b"ab");"#,
      "exactly one byte in constant",
    ),
    (
      "const X: str = chr(-1);",
      "Unicode scalar value in constant",
    ),
    (
      "const X: str = chr(0xd800);",
      "Unicode scalar value in constant",
    ),
    (
      "const X: str = chr(0xdfffn);",
      "Unicode scalar value in constant",
    ),
    (
      "const X: str = chr(0x110000);",
      "Unicode scalar value in constant",
    ),
    (
      "const X: str = chr(1n << 200);",
      "Unicode scalar value in constant",
    ),
    (
      r#"const X: i32 = ord("a"); fn ord(x: str) -> i32 { 0 }"#,
      "scalar constant expression",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn case_methods_validate_inputs_and_constant_byte_lengths() {
  for (source, expected) in [
    ("fn f() { upper(); }", "expected 1 argument, found 0"),
    (
      r#"fn f() { "a".lower(1); }"#,
      "expected 1 argument, found 2",
    ),
    ("fn f() { lower(7); }", "invalid operand for Lower: i32"),
    ("fn f() { upper([0]); }", "invalid operand for Upper: [i32]"),
    (
      r#"const X: str = b"a".upper();"#,
      "expected str, found bytes",
    ),
    (
      r#"const X: str = ("İ" * 5592406).lower();"#,
      "scalar value exceeds the resource limit in constant",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn extrema_diagnose_invalid_keys_and_call_shapes() {
  for (body, message) in [
    ("min();", "min needs an input"),
    ("min(1);", "expected a sequence, found i32"),
    ("max([]);", "cannot infer the element type of an empty list"),
    ("min_by([1]);", "expected 2 arguments, found 1"),
    ("max_by([1], n => n, 2);", "expected 2 arguments, found 3"),
    (r#"max(3, "x");"#, "expected i32, found str"),
    ("min([1j]);", "complex is not an orderable scalar key"),
    (
      "min_by([1], n => [n]);",
      "[i32] is not an orderable scalar key",
    ),
    ("max_by([1], 3);", "expected (i32) => _, found i32"),
    ("min_by([1], (x: str) => x);", "expected i32, found str"),
    ("min_by([1], (x, y) => x);", "expected 1 argument, found 2"),
    ("let x: i32 = max([1]);", "expected i32, found i32 | None"),
  ] {
    assert_body_error(body, message);
  }
  for (source, expected) in [
    ("const X: i32 = max(1);", "at least two scalar values"),
    ("const X: i32 = min(1, 2n);", "expected i32, found int"),
    ("const X: complex = min(2j, 3j);", "orderable scalar key"),
    (
      r#"const X: float = max(1.0, float("nan"));"#,
      "NaN collection key in constant",
    ),
    (
      "const X: i32 = min(1, 2); fn min(a: i32, b: i32) -> i32 { a }",
      "scalar constant expression",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn sorting_requires_a_valid_key_direction_and_arity() {
  for (body, expected) in [
    ("sorted();", "sorted needs an input"),
    ("sorted(42);", "expected a sequence, found i32"),
    ("sorted_by([1]);", "sorted_by expects 2 or 3 arguments"),
    ("[1].sorted(1);", "expected bool, found i32"),
    ("sorted_by([1], x => x, 1);", "expected bool, found i32"),
    (
      "sorted_by([1], x => x, true, false);",
      "sorted_by expects 2 or 3 arguments",
    ),
    (
      "sorted([(1, 2)]);",
      "(i32, i32) is not an orderable scalar key",
    ),
    ("sorted([1j]);", "complex is not an orderable scalar key"),
    (
      "sorted_by([4], n => [n]);",
      "[i32] is not an orderable scalar key",
    ),
    (
      "[1, 2].sorted_by((a, b) => a > b);",
      "expected 1 argument, found 2",
    ),
  ] {
    assert_body_error(body, expected);
  }
}

#[test]
fn length_and_lookup_do_not_build_or_visit_all_rows() {
  use goolang::ir::{Inst, Op};

  fn independent(code: &[Inst]) -> bool {
    code.iter().all(|inst| match inst {
      Inst::Loop(_) | Inst::Set(_, Op::ListWithCapacity(_) | Op::GrowList(..)) => false,
      Inst::If(_, yes, no) => independent(yes) && independent(no),
      _ => true,
    })
  }

  for (source, names) in [
    (
      include_str!("fixtures/traversal.goo"),
      &["row_count", "pair_at", "try_pair"][..],
    ),
    (
      include_str!("fixtures/windows.goo"),
      &["section", "measure"][..],
    ),
    (include_str!("fixtures/sampling.goo"), &["stats"][..]),
  ] {
    let program = check(source);
    for &name in names {
      let query = program.functions.iter().find(|f| f.name == name).unwrap();
      assert!(independent(&query.body), "{name}");
    }
  }
}

#[test]
fn reductions_need_numeric_sums_and_convertible_items_or_predicates() {
  for (body, message) in [
    ("any();", "any expects 1 or 2 arguments, found 0"),
    ("all(1);", "expected a sequence, found i32"),
    ("sum();", "sum expects 1 or 2 arguments, found 0"),
    ("any([1], x => x, true);", "any expects 1 or 2 arguments"),
    ("[1].sum(0,0);", "sum expects 1 or 2 arguments"),
    (
      "any([Option::Some(1)]);",
      "any needs a predicate for elements of type i32 | None",
    ),
    ("sum([1j], false);", "sum needs a numeric start, found bool"),
    ("[true].sum(0);", "sum requires numeric elements"),
    (r#"["a"].sum(0);"#, "sum requires numeric elements"),
    ("all([true], false);", "expected (bool) => bool, found bool"),
    ("let a: i32 = [1,2].sum(0n);", "expected i32, found int"),
    ("range(2).all(x => x);", "expected bool, found i32"),
    ("[1].sum::<int>(0n);", "`sum` does not take type arguments"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn compact_range_reductions_share_one_helper_and_need_no_loops() {
  use goolang::ir::Inst;

  fn straight_line(code: &[Inst]) -> bool {
    code.iter().all(|inst| match inst {
      Inst::Loop(_) => false,
      Inst::If(_, yes, no) => straight_line(yes) && straight_line(no),
      _ => true,
    })
  }
  let program = check(include_str!("fixtures/reductions.goo"));
  let mut helpers = 0;
  for f in &program.functions {
    if f.name.starts_with("$range_sum") {
      helpers += 1;
      assert!(!f.public);
    } else if !matches!(f.name.as_str(), "stats" | "wide") {
      continue;
    }
    assert!(straight_line(&f.body), "unexpected loop in {}", f.name);
  }
  assert_eq!(helpers, 1);
}

#[test]
fn windows_and_endpoints_require_iterables_and_i32_counts() {
  for (body, message) in [
    ("first();", "expected 1 argument, found 0"),
    ("last(1);", "expected a sequence, found i32"),
    ("[1].first(0);", "expected 1 argument, found 2"),
    ("drop([1]);", "expected 2 arguments, found 1"),
    ("[2].take(true);", "expected i32, found bool"),
    ("range(4).drop(2n);", "expected i32, found int"),
    ("take([],1);", "cannot infer the element type"),
    ("first([]);", "cannot infer the element type"),
    ("let x: i32 = [2].last();", "expected i32, found i32 | None"),
    (
      "let x: range = range(3).take(2);",
      "expected range, found [i32]",
    ),
    (
      "let x: [i32] = range(3)[..];",
      "expected [i32], found range",
    ),
    ("range(3)[1n..2];", "expected i32, found int"),
    ("range(3)[0..false];", "expected i32, found bool"),
    (
      "[2].first::<i32>();",
      "`first` does not take type arguments",
    ),
    ("[1].drop(0,0);", "expected 2 arguments, found 3"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn defaults_check_wrappers_arity_and_each_payload() {
  for (body, message) in [
    (
      "range(2).is_some();",
      "`is_some` requires Option, found range",
    ),
    (
      "Option::Some(1).is_ok();",
      "`is_ok` requires Result, found i32 | None",
    ),
    (
      "Result::<i32, str>::Err(\"x\").is_none();",
      "`is_none` requires Option, found Result<i32, str>",
    ),
    (
      "Option::Some(1).ok();",
      "`ok` requires Result, found i32 | None",
    ),
    (
      "Option::Some(1).err();",
      "`err` requires Result, found i32 | None",
    ),
    (
      "Result::<i32, str>::Ok(1).ok_or(3);",
      "`ok_or` requires Option, found Result<i32, str>",
    ),
    ("[1].first().unwrap_or(\"x\");", "expected i32, found str"),
    (
      "Option::Some(1).unwrap_or_else(x => x);",
      "expected 0 arguments, found 1",
    ),
    (
      "Result::<i32, str>::Ok(1).unwrap_or_else(() => 4);",
      "expected 1 argument, found 0",
    ),
    (
      "Result::<i32, str>::Err(\"e\").unwrap_or_else((e: bool) => 2);",
      "expected str, found bool",
    ),
    ("[1].first().ok_or_else(42);", "expected () => _, found i32"),
    ("unwrap_or();", "expected 2 arguments, found 0"),
    ("ok_or(1);", "expected 2 arguments, found 1"),
    (
      "Option::Some(0).is_some(false);",
      "expected 1 argument, found 2",
    ),
    (
      "Option::<i32>::None.unwrap_or_else(42);",
      "expected () => i32, found i32",
    ),
    ("Option::None.is_some(0);", "expected 1 argument, found 2"),
    (
      "let x: Result<i32, str> = Option::Some(1).ok_or(1);",
      "expected str, found i32",
    ),
    (
      "let v = Option::None.unwrap_or([]);",
      "cannot infer the element type",
    ),
    (
      "[1].first().is_some::<i32>();",
      "`is_some` does not take type arguments",
    ),
    (
      "let either: int | str = 1n; either.is_none();",
      "`is_none` requires Option, found str | int",
    ),
    (
      "zip([1], [2]).unwrap_or(3);",
      "`unwrap_or` requires Option or Result, found [(i32, i32)]",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn chains_reject_incompatible_callbacks_even_on_inactive_branches() {
  for (body, message) in [
    (
      "Option::Some(2).and_then(n => n + 1);",
      "`and_then` needs a callback returning Option<_>, found i32",
    ),
    (
      "Option::Some(2).and_then(n => Result::<i32, bool>::Ok(n));",
      "returning Option<_>, found Result<i32, bool>",
    ),
    (
      "Result::<i32, bool>::Ok(4).and_then(n => Option::Some(n));",
      "returning Result<_, bool>, found i32 | None",
    ),
    (
      "Result::<i32, bool>::Ok(4).and_then(n => Result::<i32, str>::Ok(n));",
      "returning Result<_, bool>, found Result<i32, str>",
    ),
    (
      "Result::<i32, bool>::Ok(4).or_else(e => Result::<str, i32>::Ok(\"no\"));",
      "returning Result<i32, _>, found Result<str, i32>",
    ),
    (
      "Option::Some(1).or_else(() => Option::Some(\"x\"));",
      "expected i32 | None, found str",
    ),
    (
      "Option::Some(1).filter(n => n);",
      "expected bool, found i32",
    ),
    (
      "Option::Some(1).map_err(n => n);",
      "`map_err` requires Result, found i32 | None",
    ),
    (
      "Result::<i32, str>::Ok(2).filter(n => true);",
      "`filter` requires Option, found Result<i32, str>",
    ),
    (
      "and_then([1], x => x);",
      "`and_then` requires Option or Result, found [i32]",
    ),
    (
      "Option::Some(1).or_else(e => Option::Some(1));",
      "expected 0 arguments, found 1",
    ),
    (
      "Option::Some(1).map((n: bool) => n);",
      "expected i32, found bool",
    ),
    (
      "Result::<i32, str>::Ok(1).or_else(() => Result::Ok(1));",
      "expected 1 argument, found 0",
    ),
    (
      "map_err(1, x => x);",
      "`map_err` requires Result, found i32",
    ),
    (
      "Option::Some(1).and_then();",
      "expected 2 arguments, found 1",
    ),
    (
      "Option::<i32>::None.map(1);",
      "expected (i32) => _, found i32",
    ),
    (
      "let x: Option<int> = Option::Some(true).map(n => n);",
      "expected int, found bool",
    ),
    (
      "let x: Result<i32, str> = Result::<i32, bool>::Err(false).map_err(n => n);",
      "expected str, found bool",
    ),
    ("Option::None.map(x => missing);", "unknown name `missing`"),
    (
      "Option::None.or_else(x => Option::None);",
      "expected 0 arguments",
    ),
    (
      "Result::<i32, bool>::Err(false).map_err((e: i32) => e);",
      "expected bool, found i32",
    ),
    (
      "[1].first().or_else(() => true);",
      "expected i32 | None, found bool",
    ),
    (
      "range(3).or_else(() => range(1));",
      "`or_else` requires Option or Result, found range",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn searches_require_typed_inputs_predicates_or_option_projections() {
  for (body, message) in [
    ("position();", "expected 2 arguments, found 0"),
    ("[1].find_first();", "expected 2 arguments, found 1"),
    (
      "filter_map([1], x => Option::Some(x), 0);",
      "expected 2 arguments, found 3",
    ),
    (
      "find_map(1, x => Option::Some(1));",
      "expected a sequence, found i32",
    ),
    (
      "Option::Some(1).position(n => n == 1);",
      "expected a sequence, found i32 | None",
    ),
    ("[1].find_first(n => n);", "expected bool, found i32"),
    ("[1].position(s => \"yes\");", "expected bool, found str"),
    (
      "[1].find_map(n => n > 0);",
      "`find_map` needs a callback returning Option<_>, found bool",
    ),
    (
      "[1].filter_map(n => Result::<i32, str>::Ok(n));",
      "`filter_map` needs a callback returning Option<_>, found Result<i32, str>",
    ),
    (
      "[1].find_map((x, y) => Option::Some(y));",
      "expected 1 argument, found 2",
    ),
    (
      "range(5).filter_map((x: str) => Option::Some(x));",
      "expected i32, found str",
    ),
    (
      "let x: [i32] = [1].filter_map(n => Option::Some(\"oops\"));",
      "expected i32 | None, found str",
    ),
    (
      "let x: Option<bool> = range(5).find_map(n => Option::Some(n));",
      "expected bool | None, found i32",
    ),
    (
      "let x: i32 = range(5).position(x => x == 1);",
      "expected i32, found i32 | None",
    ),
    ("range(3).find_map(4);", "expected (i32) => _, found i32"),
    (
      "find_first([], n => true);",
      "cannot infer the element type of an empty list",
    ),
    (
      "[].position(x => x == 0);",
      "cannot infer the element type of an empty list",
    ),
    (
      "[1].filter_map(x => Result::Err(x));",
      "cannot infer all type arguments of Result",
    ),
    (
      "[1].find_map::<i32>(v => Option::Some(v));",
      "`find_map` does not take type arguments",
    ),
    (
      "let xs: [bytes] = [b\"goo\"]; xs.find_first((b: bytearray) => true);",
      "expected bytes, found bytearray",
    ),
    (
      "let a: [int] = [1]; a.position((x: i32) => true);",
      "expected int, found i32",
    ),
    (
      "let xs: [i32] = []; xs.map((x: int) => x);",
      "expected i32, found int",
    ),
    (
      "\"abc\".find_first(\"a\");",
      "expected (str) => bool, found str",
    ),
    (
      "[1].find_map(v => v);",
      "`find_map` needs a callback returning Option<_>, found i32",
    ),
    (
      "let xs: [i32] = [1].map(x => true);",
      "expected i32, found bool",
    ),
    (
      "[1].find_first(n => true, false);",
      "expected 2 arguments, found 3",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn a_guard_in_a_later_written_argument_cannot_justify_an_earlier_access() {
  let pkg = Package::single(
    r#"
    fn pair(first: i32, second: i32) -> i32 { first * 10 + second }
    fn test(v: str | None) -> i32 {
      pair(second: v.len(), first: if v is None { return 9; } else { 2 })
    }
    fn main() { println(test("abc"), test(None)); }
  "#,
  );
  let err = pkg.check().unwrap_err();
  assert!(
    err
      .message
      .contains("expected a sequence, found str | None"),
    "{}",
    pkg.render(&err)
  );
  assert_eq!(
    &pkg.sources[0].text[err.span.start..err.span.end],
    "v.len()"
  );
}

#[test]
fn named_calls_report_invalid_bindings_and_overload_ties() {
  let definitions = r#"
    fn pair(a: i32, b: i32) -> i32 { a + b }
    fn discard(_: i32, v: i32) -> i32 { v }
    multi fn route(x: i32, y: str) -> str { y }
    multi fn route(y: str, x: i32) -> str { y }
    struct Wrapper { f: (i32, i32) => i32 }
  "#;
  let unsupported = "named arguments require a declared function";
  for (body, expected) in [
    ("pair(a: 1, 2);", "positional arguments must precede"),
    ("pair(a: 1, a: 2);", "duplicate named argument `a`"),
    (
      "pair(1, a: 2);",
      "argument `a` was already supplied positionally",
    ),
    ("pair(b: 2);", "missing argument `a` for `pair`"),
    ("pair(x: 1, b: 2);", "unknown argument `x` for `pair`"),
    ("pair(b: true, a: 1);", "expected i32, found bool"),
    ("1.pair(a:2);", "already supplied positionally"),
    ("main::pair(1, a: 2);", "already supplied positionally"),
    (
      "discard(_: 4, v: 3);",
      "discarded parameter is positional only",
    ),
    ("missing(a: 1);", "unknown function `missing`"),
    ("pair(a:, b: 1);", "expected an expression"),
    ("pair(a: 1 b: 2);", "expected `,`"),
    (
      "route(x: 3, y: 5);",
      "no matching overload of `route` for (i32, i32)",
    ),
    (
      "route(y: \"x\", x: 3);",
      "ambiguous call to `route` for (str, i32)",
    ),
    (
      "route(a: 3, b: 5);",
      "no overload of `route` accepts these argument names",
    ),
    ("pair(1,2,3, a:4);", "expected 2 arguments, found 4"),
    (
      "0.route(a:3, b:4);",
      "no overload of `route` takes 3 arguments",
    ),
    ("let f=pair; f(a: 1, b: 2);", unsupported),
    (
      "let pair = (a: i32, b: i32) => a + b; pair(a: 1, b: 2);",
      unsupported,
    ),
    ("len(xs: [1]);", unsupported),
    ("[1].map(f: n => n);", unsupported),
    ("Option::Some(value: 3);", unsupported),
    ("Wrapper { f: pair }.f(a: 1, b: 2);", unsupported),
    ("[1].find_first(predicate: n => true);", unsupported),
  ] {
    let pkg = Package::single(format!("{definitions}\nfn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{body}: {}",
      pkg.render(&err)
    );
  }
  let pkg = Package::single(r#"const X: i32 = len(xs: "abc");"#);
  let err = pkg.check().unwrap_err();
  assert!(err.message.contains("cannot be used in a constant"));
  assert_eq!(&pkg.sources[0].text[err.span.start..err.span.end], "xs");
}

#[test]
fn named_calls_point_to_both_assignments_to_one_parameter() {
  for (call, first) in [
    ("pair(a: 1, a: 2)", "a"),
    ("pair(10, a: 2)", "10"),
    ("11.pair(a: 2)", "11"),
    ("12.pair(a: 2)", "12"),
  ] {
    let pkg = Package::single(format!(
      "fn pair(a: i32, b: i32) {{}} fn main() {{ {call}; }}"
    ));
    let err = pkg.check().unwrap_err();
    let src = &pkg.sources[0].text;
    let old = err.previous.unwrap();
    assert!(old.start < err.span.start);
    assert_eq!(&src[old.start..old.end], first);
    assert_eq!(&src[err.span.start..err.span.end], "a");
  }
}

#[test]
fn reordered_generic_calls_limit_type_preview_and_accept_explicit_types() {
  let options = format!("{}Option::Some(1)", "Option::None, ".repeat(12000));
  let source = |types: &str| {
    format!(
      "fn apply<T, U>(input: [T], change: (T) => U) -> [U] {{ input.map(change) }}
    fn main() {{ apply{types}(change: n => n.is_some(), input: [{options}]); }}"
    )
  };
  let err = Package::single(source("")).check().unwrap_err();
  assert!(
    err.message.contains("cannot infer the type of `n`"),
    "{err}"
  );
  check(&source("::<Option<i32>, bool>"));

  let mut input = "7".to_owned();
  for _ in 0..45 {
    input = format!("keep(y: n => n + 1, x: {input})");
  }
  check(&format!(
    "fn keep<T>(x: T, y: (T) => T) -> T {{ y(x) }} fn main() {{ println({input}); }}"
  ));
}

#[test]
fn fallible_iteration_checks_signatures_even_without_rows() {
  for (body, message) in [
    ("[1].try_map();", "expected 2 arguments, found 1"),
    (
      "[1].try_map(n=>n+1);",
      "`try_map` needs a callback returning Option or Result, found i32",
    ),
    (
      "[1].try_map((n:str)=>Option::Some(n));",
      "expected str, found i32",
    ),
    ("[1].try_map(7);", "expected (i32) => _, found i32"),
    (
      "[1].try_collect();",
      "`try_collect` needs Option or Result items, found i32",
    ),
    (
      "try_collect([Option::Some(3)],4);",
      "expected 1 argument, found 2",
    ),
    ("try_collect([]);", "cannot infer the element type"),
    (
      "[Result::Err(true)].try_collect();",
      "cannot infer all type arguments",
    ),
    ("[1].try_fold(0);", "expected 3 arguments, found 2"),
    (
      "[1].try_fold(0, n=>Option::Some(n));",
      "expected 2 arguments, found 1",
    ),
    (
      "[1].try_fold(0, (a,n)=>a+n);",
      "`try_fold` needs a step returning Option<i32> or Result<i32, _>, found i32",
    ),
    (
      "[1].try_fold(0,(a,n)=>Option::Some(true));",
      "expected i32 | None, found bool",
    ),
    (
      "[1].try_fold(0,(a,n)=>Option::<bool>::Some(true));",
      "expected i32 | None, found bool | None",
    ),
    (
      "[1].try_fold(0,(a:bool,n:i32)=>Option::Some(a));",
      "expected bool, found i32",
    ),
    (
      "let v: Result<i32, str> = [1].try_fold(0,(a,b)=>Option::Some(a));",
      "expected i32, found i32 | None",
    ),
    (
      "let x: Option<str> = [1].try_map(n=>Option::Some(n));",
      "expected str | None, found [i32] | None",
    ),
    (
      "let x: Result<[i32], str> = [1].try_map(n=>Result::Err(1));",
      "expected str, found i32",
    ),
    (
      "let x: Option<[bool]> = [Result::<bool,str>::Ok(true)].try_collect();",
      "expected bool | None, found Result<bool, str>",
    ),
    (
      "let x: Result<[bool], str> = [Option::Some(false)].try_collect();",
      "expected Result<bool, str>, found bool | None",
    ),
    (
      "let x: Option<[str]> = [].try_map(n=>Option::Some(\"s\"));",
      "cannot infer the element type",
    ),
    (
      "[].try_fold(1, (a, b)=>Option::Some(a));",
      "cannot infer the element type",
    ),
    (
      "[].try_fold(1, (a, b:i32) => true);",
      "`try_fold` needs a step",
    ),
    (
      "[1].try_map(x=>false);",
      "`try_map` needs a callback returning Option or Result, found bool",
    ),
    (
      "[1].try_map(n=>Result::Ok(n));",
      "cannot infer all type arguments",
    ),
    (
      "Option::Some(3).try_map(n=>Option::Some(n));",
      "expected a sequence, found i32 | None",
    ),
    (
      "zip([1], [2]).try_collect();",
      "`try_collect` needs Option or Result items, found (i32, i32)",
    ),
    (
      "[1].try_map(convert: x=>Option::Some(x));",
      "named arguments require a declared function",
    ),
    (
      "[1].try_fold::<i32>(0,(a,n)=>Option::Some(a));",
      "`try_fold` does not take type arguments",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn only_the_two_prelude_enums_support_fallible_iteration() {
  for (body, message) in [
    (
      "[Look::Some(0), Look::None].try_collect();",
      "needs Option or Result items",
    ),
    (
      "[1].try_map(n => Look::Some(n));",
      "needs a callback returning Option or Result",
    ),
    (
      "[1].try_fold(0, (a, n) => Look::Some(a+n));",
      "needs a step returning Option<i32> or Result<i32, _>",
    ),
  ] {
    let pkg = Package::single(format!(
      "enum Look {{ Some(i32), None }} fn unused() {{ {body} }}"
    ));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn partial_callback_errors_point_at_the_offending_parameter_or_value() {
  for (body, message, token) in [
    (
      "choose(1, (n, s) => n + s.len(), missing());",
      "cannot infer the type of `s`",
      "s",
    ),
    (
      "choose(1, (n: str, s: str) => n.len() + s.len(), \"abc\");",
      "expected i32, found str",
      "n",
    ),
    (
      "choose(1, (n, s: str) => n + s.len(), 3);",
      "expected str, found i32",
      "3",
    ),
    (
      "choose(1, n => n, 3);",
      "expected 2 arguments, found 1",
      "n => n",
    ),
    (
      "choose(1, (n, n: str) => n, \"abc\");",
      "duplicate lambda parameter `n`",
      "n",
    ),
    (
      "fixed(0, n => n+1, missing());",
      "cannot infer the type of `n`",
      "n",
    ),
    (
      "fixed(0, (n: i32) => true, 1);",
      "expected i32, found bool",
      "true",
    ),
    (
      "fixed(0, (n: i32) => { return \"bad\"; }, 1);",
      "expected i32, found str",
      "\"bad\"",
    ),
  ] {
    let src = format!(
      "fn choose<A, B, C>(a: A, f: (A, B) => C, b: B) -> C {{ f(a, b) }}
      fn fixed<A, B>(val: B, f: (A) => B, a: A) -> B {{ f(a) }}
      fn missing<T>() -> T {{ loop {{}} }}
      fn main() {{ {body} }}"
    );
    let pkg = Package::single(&src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    assert_eq!(&src[err.span.start..err.span.end], token, "{body}");
  }
}

#[test]
fn partial_callback_context_stays_on_the_value_paths() {
  for (body, message) in [
    (
      "[1].map({ let f = n => n; x => x + 1 });",
      "cannot infer the type of `n`",
    ),
    (
      "[1].map(if (n => true)(1) { x => x } else { y => y });",
      "cannot infer the type of `n`",
    ),
    (
      "[1].map(match 1 { 1 if (n => true)(1) => x => x, _ => x => x });",
      "cannot infer the type of `n`",
    ),
    (
      "[1].map({ let t = { n => n }; x => x });",
      "cannot infer the type of `n`",
    ),
    (
      "[1].map({ x => y => x + y });",
      "cannot infer the type of `y`",
    ),
    (
      "[1].map(if true { x => x });",
      "cannot infer the type of `x`",
    ),
    (
      "let f = match 1 { 0 => x => x, _ => (x: i32) => x };",
      "cannot infer the type of `x`",
    ),
    ("[1].map({ x => x + 1; });", "cannot infer the type of `x`"),
    (
      "[1].map(if true { x => x } else { x => true });",
      "expected i32, found bool",
    ),
    (
      "[1].map(if true { x => x } else { (x, y) => x });",
      "expected 1 argument, found 2",
    ),
    (
      "[1].map(if true { return; } else { () => 3 });",
      "expected 1 argument, found 0",
    ),
    (
      "[1].map(match true { true => x => x, false => n => \"s\" });",
      "expected i32, found str",
    ),
    (
      "[1].map({ n => { return n; } });",
      "`return` in a lambda needs a known result type",
    ),
    (
      "[].map({ let f = (n: str) => n; y => y });",
      "cannot infer the element type",
    ),
    (
      "[].map(if true { (x: str) => x.len() } else { (x: i32) => x });",
      "expected str, found i32",
    ),
    (
      "[].map({ let f = (n: i32) => n; f });",
      "cannot infer the element type",
    ),
    (
      "[1].map(if true { x => x } else { 3 });",
      "expected (i32) => i32, found i32",
    ),
    (
      "let g = [1].map({ let bonus = 5; n => n + bonus }); println(bonus);",
      "unknown name `bonus`",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn list_operators_require_known_matching_elements_and_integer_counts() {
  for (body, message) in [
    ("[] + [];", "cannot infer the element type"),
    ("[] * 2;", "cannot infer the element type"),
    ("3n * [];", "cannot infer the element type"),
    ("[1] + 1;", "invalid operands for Add"),
    ("1 + [2];", "invalid operands for Add"),
    (
      "let a = [1]; let b = [1n]; a + b;",
      "invalid operands for Add: [i32] and [int]",
    ),
    ("[1] * false;", "invalid operands for Mul"),
    ("true * [1];", "invalid operands for Mul"),
    ("[1] * 2.5;", "invalid operands for Mul"),
    ("[1] * [2];", "invalid operands for Mul"),
    ("[1] - [2];", "invalid operands for Sub"),
    ("[1] / 2;", "invalid operands for Div"),
    ("[1] + b\"x\";", "invalid operands for Add"),
    ("[1] + range(2);", "invalid operands for Add"),
    ("[1] + (2, 3);", "invalid operands for Add"),
    ("let v: [str] = [2] * 3;", "expected str, found i32"),
    ("let v = [1]; v *= 2;", "cannot assign to immutable"),
    ("let mut v = [2n]; v += [true];", "expected int, found bool"),
    ("let mut v = [1]; v *= 1.0;", "invalid operands for Mul"),
    (
      "let v: [i32] | [int] = [] * 2;",
      "cannot infer the element type",
    ),
    (
      "[Result::Err(false)] * 3;",
      "cannot infer all type arguments",
    ),
    (
      "let a: [(i32) => i32] = []; a + [n => false];",
      "expected i32, found bool",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn directional_splitting_checks_both_operand_and_field_types() {
  for (body, message) in [
    ("\"a\".rsplit(b\",\");", "expected str, found bytes"),
    (
      "b\"a\".rsplit(\",\");",
      "expected bytes, bytearray or memoryview, found str",
    ),
    ("\"x\".rsplit(None, true);", "expected i32, found bool"),
    ("\"x\".rsplit(\", \", 1, 0);", "expects 1 to 3 arguments"),
    ("\"a\".splitlines(0);", "expected bool, found i32"),
    (
      "splitlines(\"a\", true, false);",
      "expects 1 to 2 arguments",
    ),
    ("splitlines();", "expects 1 to 2 arguments"),
    (
      "b\"a\".partition(\"=\");",
      "expected bytes, bytearray or memoryview, found str",
    ),
    ("\"a\".rpartition(None);", "expected str, found None"),
    ("1.rpartition(\"1\");", "requires text or a binary sequence"),
    ("\"x\".partition();", "expects 2 arguments"),
    ("\"x\".rpartition(\"y\", 0);", "expects 2 arguments"),
    (
      "let x: [bytearray] = memoryview(b\"\").splitlines(true);",
      "expected [bytearray], found [bytes]",
    ),
    (
      "let x: (bytes, bytes, bytes) = bytearray(b\"\").partition(b\"!\");",
      "found (bytearray, bytearray, bytearray)",
    ),
    (
      "let x: (bytes, bytearray, bytes) = b\"a\".partition(bytearray(b\"a\"));",
      "found (bytes, bytes, bytes)",
    ),
    (
      "let x: [bytes] = bytearray(b\"a\").rsplit(None,1);",
      "expected [bytes], found [bytearray]",
    ),
    (
      "\"a\".splitlines(keep: true);",
      "named arguments require a declared function",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn search_bounds_and_replacement_counts_are_typed() {
  for (body, message) in [
    ("\"x\".find(\"x\", 2n);", "expected i32 or None, found int"),
    (
      "\"x\".count(\"\", false);",
      "expected i32 or None, found bool",
    ),
    (
      "\"x\".rindex(\"x\", 1, \"last\");",
      "expected i32 or None, found str",
    ),
    (
      "b\"a\".index(\"a\");",
      "expected bytes, bytearray or memoryview",
    ),
    (
      "1.index(\"x\");",
      "requires a list, tuple, range, text or binary sequence",
    ),
    ("index();", "expects 2 to 4 arguments"),
    (
      "\"x\".rindex(\"x\", 0, None, true);",
      "expects 2 to 4 arguments",
    ),
    (
      "replace(b\"\", b\"x\", b\"y\", None);",
      "expected i32, found None",
    ),
    (
      "b\"a\".replace(b\"a\", b\"b\", true);",
      "expected i32, found bool",
    ),
    (
      "\"x\".replace(\"x\", \"y\", 1, 2);",
      "expects 3 to 4 arguments",
    ),
    ("\"x\".startswith(b\"x\", 1);", "expected str, found bytes"),
    (
      "b\"x\".endswith(b\"x\", -1, 2.0);",
      "expected i32 or None, found float",
    ),
    (
      "let i: int = \"x\".index(\"x\", None);",
      "expected int, found i32",
    ),
    (
      "let s: bytes = bytearray(b\"\").replace(b\"\", b\"x\", 2);",
      "expected bytes, found bytearray",
    ),
    (
      "\"x\".rfind(\"y\", start: 0);",
      "named arguments require a declared function",
    ),
    (
      "b\"x\".replace(\"x\", b\"y\", 0);",
      "expected bytes, bytearray or memoryview",
    ),
    (
      "let i: bool = \"x\".find(\"\", 2);",
      "expected bool, found i32",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn binary_octets_and_affix_candidates_are_statically_distinct() {
  for (body, message) in [
    ("\"a\".find(97);", "expected str, found i32"),
    ("\"a\".count(97n);", "expected str, found int"),
    (
      "b\"a\".find(true);",
      "expected bytes, bytearray or memoryview, found bool",
    ),
    (
      "b\"a\".rfind(0.0);",
      "expected bytes, bytearray or memoryview, found float",
    ),
    ("b\"a\".index((b\"a\", b\"b\"));", "found (bytes, bytes)"),
    ("memoryview(b\"a\").count(None);", "found None"),
    (
      "\"a\".startswith((\"a\", b\"b\"));",
      "`startswith` candidate 2 expected str, found bytes",
    ),
    (
      "b\"x\".endswith((b\"x\", 1n));",
      "`endswith` candidate 2 expected bytes, bytearray or memoryview, found int",
    ),
    (
      "b\"\".startswith(((b\"\",),));",
      "candidate 1 expected bytes, bytearray or memoryview",
    ),
    ("\"\".endswith([\"a\"]);", "expected str, found [str]"),
    (
      "b\"x\".startswith(120);",
      "expected bytes, bytearray or memoryview, found i32",
    ),
    (
      "bytearray(b\"\").endswith(0n);",
      "expected bytes, bytearray or memoryview, found int",
    ),
    (
      "\"\".startswith((), 1n);",
      "expected i32 or None, found int",
    ),
    (
      "\"\".endswith((\"x\",), None, false);",
      "expected i32 or None, found bool",
    ),
    ("b\"x\".replace(120, b\"z\");", "found i32"),
    ("b\"x\".split(120);", "found i32"),
    ("b\"x\".partition(0);", "found i32"),
    (
      "\"x\".removeprefix((\"x\",));",
      "expected str, found (str,)",
    ),
    ("b\"a\".find(b\"\", 1, 1, 2);", "expects 2 to 4 arguments"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn character_tests_check_receiver_types_arity_and_result() {
  for (body, message) in [
    (
      "b\"42\".isdecimal();",
      "`isdecimal` requires str, found bytes",
    ),
    (
      "bytearray(b\"42\").isnumeric();",
      "`isnumeric` requires str, found bytearray",
    ),
    (
      "memoryview(b\"42\").isprintable();",
      "`isprintable` requires str, found memoryview",
    ),
    (
      "isalpha(4);",
      "`isalpha` requires str, bytes, bytearray or memoryview, found i32",
    ),
    (
      "[1, 2].isdigit();",
      "`isdigit` requires str, bytes, bytearray or memoryview, found [i32]",
    ),
    ("isspace();", "expected 1 argument, found 0"),
    ("\"A\".isalnum(3);", "expected 1 argument, found 2"),
    ("isascii(\"ok\", \"no\");", "expected 1 argument, found 2"),
    (
      "let ok: i32 = b\"a\".isalpha();",
      "expected i32, found bool",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn case_methods_require_correct_text_or_binary_arguments() {
  for (body, message) in [
    (
      "casefold(b\"Hello\");",
      "`casefold` requires str, found bytes",
    ),
    (
      "bytearray().casefold();",
      "`casefold` requires str, found bytearray",
    ),
    (
      "memoryview(b\"Hello\").casefold();",
      "`casefold` requires str, found memoryview",
    ),
    (
      "[1,2].istitle();",
      "`istitle` requires str, bytes, bytearray or memoryview, found [i32]",
    ),
    (
      "islower(0);",
      "`islower` requires str, bytes, bytearray or memoryview, found i32",
    ),
    ("isupper();", "expected 1 argument, found 0"),
    ("\"hi\".capitalize(1);", "expected 1 argument, found 2"),
    ("\"ok\".swapcase(1);", "expected 1 argument, found 2"),
    (
      "let t: str = b\"GOO\".title();",
      "expected str, found bytes",
    ),
    (
      "let t: bytearray = memoryview(b\"x\").capitalize();",
      "expected bytearray, found bytes",
    ),
    ("title(2);", "invalid operand for Title: i32"),
    ("let x: i32 = \"a\".islower();", "expected i32, found bool"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn associated_functions_enforce_local_owners_and_member_names() {
  for (source, expected) in [
    ("impl Missing { fn make() {} }", "impl target `Missing`"),
    ("impl i32 { fn make() {} }", "impl target `i32`"),
    ("impl<T> Option<T> { fn make() {} }", "impl target `Option`"),
    (
      "struct Boxed {} type Alias = Boxed; impl Alias { fn make() {} }",
      "impl target `Alias`",
    ),
    (
      "struct Boxed<T> { v: T } impl Boxed { fn make() {} }",
      "expects 1 type parameter",
    ),
    (
      "struct Boxed<T> { v: T } impl Boxed<i32> { fn make() {} }",
      "list its type parameters in order",
    ),
    (
      "struct Pair<X, Y> {} impl<T, U> Pair<U, T> { fn make() {} }",
      "list its type parameters in order",
    ),
    (
      "struct Pair<X, Y> {} impl<T, T> Pair<T, T> { fn make() {} }",
      "duplicate type parameter `T`",
    ),
    (
      "struct Boxed<T> { v: T } impl<T> Boxed<T> { fn make<T>() {} }",
      "duplicate type parameter `T`",
    ),
    (
      "struct Boxed<T> { v: T } impl<Self> Boxed<Self> { fn make() {} }",
      "cannot shadow `Self`",
    ),
    (
      "enum Mark { Good } impl Mark { fn Good() {} }",
      "conflicts with an enum variant",
    ),
    ("struct Boxed {} impl Boxed {}", "at least one function"),
    (
      "struct Boxed {} impl Boxed { #[test] fn make() {} }",
      "declared at package scope",
    ),
    (
      "struct Boxed {} impl Boxed { const VALUE: i32 = 1; }",
      "contains function declarations",
    ),
    (
      "struct Boxed {} impl Boxed { fn make() {} } impl Boxed { fn make() {} }",
      "duplicate associated function `Boxed::make`",
    ),
    (
      "struct Boxed {} impl Boxed { fn make() -> Self<i32> {} }",
      "already includes the impl type arguments",
    ),
    (
      "struct Boxed {} impl Boxed { fn make() -> Self { missing() } }",
      "unknown function `missing`",
    ),
    (
      "struct Boxed {} impl Boxed { fn make() {} } fn main() { make(); }",
      "unknown function `make`",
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
fn qualified_calls_check_each_type_argument_group_and_self_patterns() {
  for (source, expected) in [
    (
      "struct Boxed {} fn main() { Boxed::other(); }",
      "no associated function `other`",
    ),
    (
      "enum E { Val(i32) } fn main() { E::Val::<i32>(1); }",
      "put enum type arguments before the variant",
    ),
    (
      "struct Boxed<T> {} impl<T> Boxed<T> { fn make() {} } fn main() { Boxed::make(); }",
      "cannot infer all type arguments of `Boxed`",
    ),
    (
      "struct Boxed<T> {} impl<T> Boxed<T> { fn make() {} } fn main() { Boxed::<str,int>::make(); }",
      "`Boxed` expects 1 type argument",
    ),
    (
      "struct Boxed<T> {} impl<T> Boxed<T> { fn make() {} } fn main() { Boxed::<str>::make::<int>(); }",
      "`make` expects 0 type arguments",
    ),
    (
      "struct Boxed<T> {} impl<T> Boxed<T> { fn make() {} } fn main() { let f = Boxed::make; }",
      "use a direct call",
    ),
    (
      "struct Boxed<T> { v: T } impl<T> Boxed<T> { fn unwrap(x: Boxed<i32>) -> i32 { let Self { v } = x; v } }",
      "cannot unpack Boxed<i32>",
    ),
    (
      "struct Boxed<T> { v: T } impl<T> Boxed<T> { fn make(v: T) -> Self { Self { v } } } type Table<K> = Boxed<dict<K,str>>; fn main() { let f = Table::<[i32]>::make; }",
      "[i32] is not an orderable scalar key",
    ),
    (
      "struct Boxed<T> { v: T } impl<T> Boxed<T> { fn make(v: T) -> Self { Self { v } } } type Table<K> = Boxed<dict<K,str>>; fn main() { let f = Table::<[i32]>::make({}); }",
      "[i32] is not an orderable scalar key",
    ),
    (
      "enum Slot<T> { Empty, Full(T) } impl<T> Slot<T> { fn get(v: Slot<i32>) -> i32 { match v { Self::Empty => 0, Self::Full(n) => n } } }",
      "expected Slot<i32>",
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
fn receiver_signatures_and_method_arguments_are_checked() {
  for (source, expected) in [
    (
      "struct P {} impl P { fn f() {} } fn main() { P {}.f(); }",
      "associated function `f` requires a type-qualified path",
    ),
    (
      "struct P {} impl P { fn f(self: Self) {} } fn main() { P {}.f(); }",
      "associated function `f` requires a type-qualified path",
    ),
    ("fn f(self) {}", "a receiver requires an impl block"),
    (
      "struct P {} impl P { fn f(x: i32, self) {} }",
      "the receiver must be the first parameter",
    ),
    (
      "struct P {} impl P { fn f(self = P {}) {} }",
      "a receiver cannot have a default",
    ),
    (
      "struct P {} impl P { fn f(&self) {} }",
      "write the receiver as `self`",
    ),
    (
      "struct P {} impl P { fn f(mut self) {} }",
      "write the receiver as `self`",
    ),
    (
      "struct P {} impl P { fn f(self, self: i32) {} }",
      "duplicate parameter `self`",
    ),
    (
      "struct P {} impl P { fn f(self) { self = P {}; } }",
      "cannot assign to immutable `self`",
    ),
    (
      "struct P {} impl P { multi fn f(self) {} multi fn f(n: i32) {} }",
      "overloads must agree on whether they take a receiver",
    ),
    (
      "struct P {} impl P { fn f(self) {} } fn main() { let p = P {}; p.f(self: p); }",
      "argument `self` was already supplied positionally",
    ),
    (
      "struct P {} impl P { fn f(self) {} } fn main() { P::f(); }",
      "expected 1 argument, found 0",
    ),
    (
      "struct P {} impl P { fn f(self) {} } fn main() { let p = P {}; p.f(2); }",
      "expected 0 arguments, found 1",
    ),
    (
      "struct P {} impl P { fn f(self, x: i32) {} } fn main() { P {}.f(); }",
      "expected 1 argument, found 0",
    ),
    (
      "struct P {} impl P { fn f(self, x: i32) {} } fn main() { P {}.f(z: 4); }",
      "unknown argument `z`",
    ),
    (
      "struct P {} impl P { fn f(self, x: i32) {} } fn main() { P {}.f(\"bad\"); }",
      "expected i32, found str",
    ),
    (
      "struct P {} impl P { fn f(self) {} } fn main() { P {}.f::<i32>(); }",
      "`f` expects 0 type arguments",
    ),
    (
      "enum E { Foo } impl E { fn Foo(self) {} }",
      "conflicts with an enum variant",
    ),
    (
      "struct P {} impl P { fn f(self) { 7 } }",
      "expected None, found i32",
    ),
    (
      "struct P {} impl P { fn bar(self) -> i32 { 5 } } fn bar(p: P) -> bool { true } fn f() -> bool { P {}.bar() }",
      "expected bool, found i32",
    ),
    (
      "struct S<X> { n: X } impl<U> S<U> { fn apply<V>(self, f: (U) => V) -> V { f(self.n) } } fn foo() { S { n: 1 }.apply::<str,i32>(x => str(x)); }",
      "`apply` expects 1 type argument",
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
fn receiver_argument_conflicts_point_to_the_receiving_expression() {
  let pkg = Package::single(
    "struct Item {}
    impl Item { fn touch(self) {} }
    fn main() { let original = Item {}; original.touch(self: Item {}); }",
  );
  let err = pkg.check().unwrap_err();
  let previous = err.previous.unwrap();
  let src = &pkg.sources[0].text;
  assert_eq!(&src[previous.start..previous.end], "original");
  assert_eq!(&src[err.span.start..err.span.end], "self");
}

#[test]
fn bound_methods_require_one_signature_and_all_remaining_arguments() {
  for (body, expected) in [
    ("let f = value.map;", "needs type arguments as a value"),
    ("let f = value.pick;", "ambiguous method reference `pick`"),
    (
      "let f = value.apply::<i32>;",
      "`apply` expects 0 type arguments",
    ),
    (
      "let f = value.map::<str, int>;",
      "`map` expects 1 type argument",
    ),
    ("let f = value.plain;", "requires a type-qualified path"),
    ("let f = value.apply; f();", "expected 1 argument, found 0"),
    (
      "let f = value.apply; f(x: 3);",
      "named arguments require a declared function",
    ),
    (
      "let f = value.apply; f(value, 4);",
      "expected 1 argument, found 2",
    ),
    (
      "let f = value.apply; f(\"text\");",
      "expected i32, found str",
    ),
    (
      "let f: (str) => str = value.apply;",
      "expected (str) => str, found (i32) => i32",
    ),
    ("let f = value.map::<str>; f(3);", "expected str, found i32"),
    (
      "let f = value.score; f();",
      "cannot call a value of type i32",
    ),
    ("let f = value.missing;", "no field `missing` on Score"),
    ("let f = value.map::<Missing>;", "unknown type `Missing`"),
    (
      "let f = value.pick::<int>;",
      "no overload of `pick` takes 1 type argument",
    ),
    (
      "let f = value.apply; f::<i32>(1);",
      "a local or field cannot take type arguments",
    ),
  ] {
    let source = format!(
      "
      struct Score {{ score: i32 }}
      impl Score {{
        fn apply(self, x: i32 = 2) -> i32 {{ x + self.score }}
        fn map<T>(self, x: T) -> T {{ x }}
        multi fn pick(self, x: i32) -> i32 {{ x }}
        multi fn pick(self, x: str) -> str {{ x }}
        fn plain(n: i32) -> i32 {{ n }}
      }}
      fn main() {{
        let value = Score {{ score: 3 }};
        {body}
      }}
      "
    );
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{body} should report {expected:?}\n{}",
      pkg.render(&err)
    );
  }
}

#[test]
fn bound_method_code_is_shared_across_specializations_and_pruned_when_unused() {
  let program = check(
    "
    struct Pair<T> { first: T }
    impl<T> Pair<T> {
      fn with<U>(self, second: U) -> (T, U) { (self.first, second) }
      fn get(self) -> T { self.first }
      fn unused(self) -> i32 { 10 }
    }
    fn hidden() { let never = Pair { first: 7 }.unused; }
    fn main() {
      let a = Pair { first: 2 }.with::<bool>;
      let b = Pair { first: false }.with::<i32>;
      println(a(false), b(3), Pair { first: 4 }.get());
    }
    ",
  );
  let names: Vec<_> = program.functions.iter().map(|f| f.name.as_str()).collect();
  assert_eq!(names.iter().filter(|n| n.starts_with("$bound")).count(), 1);
  assert_eq!(names.iter().filter(|n| **n == "Pair::with").count(), 1);
  assert!(names.contains(&"Pair::get"));
  assert!(!names.contains(&"Pair::unused"));
}

#[test]
fn hexadecimal_calls_check_type_arity_and_mutability() {
  for (body, message) in [
    ("hex();", "expects 1 to 3 arguments"),
    ("hex(b\"\", \".\", 2, 3);", "expects 1 to 3 arguments"),
    (
      "\"foo\".hex();",
      "requires i32, int, float, bytes, bytearray or memoryview",
    ),
    ("b\"abc\".hex(1);", "separator must be str or bytes"),
    (
      "hex(b\"\", bytearray(b\"-\"));",
      "separator must be str or bytes",
    ),
    (
      "b\"\".hex(memoryview(b\"+\"));",
      "separator must be str or bytes",
    ),
    ("b\"\".hex(\",\", 2n);", "expected i32, found int"),
    ("b\"\".hex(\"-\", true);", "expected i32, found bool"),
    ("b\"\".hex(\"-\", 2_147_483_648);", "outside the i32 range"),
    ("bytes::fromhex();", "expected 1 argument, found 0"),
    (
      "bytes::fromhex(b\"00\", \"11\");",
      "expected 1 argument, found 2",
    ),
    (
      "bytes::fromhex(5);",
      "requires str, bytes, bytearray or memoryview",
    ),
    (
      "bytearray::fromhex([65]);",
      "requires str, bytes, bytearray or memoryview",
    ),
    (
      "bytes::fromhex(input: \"31\");",
      "named arguments require a declared function",
    ),
    (
      "let unpack = bytes::fromhex;",
      "prelude function `bytes::fromhex` needs a callback type",
    ),
    (
      "bytes::fromhex::<str>(\"ff\");",
      "does not take type arguments",
    ),
    (
      "bytes::<str>::fromhex(\"11\");",
      "does not take type arguments",
    ),
    ("fromhex(\"00\");", "unknown function `fromhex`"),
    (
      "let mut raw = bytes::fromhex(\"ff\"); raw[0] = 0;",
      "indexed assignment requires a bytearray",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn hexadecimal_constants_check_skipped_types_and_live_data() {
  for (source, expected) in [
    (
      "const BAD: bytes = bytes::fromhex(\"f 0\");",
      "pairs of ASCII",
    ),
    (
      "const BAD: bytes = bytes::fromhex(\"a\");",
      "pairs of ASCII",
    ),
    (
      "const BAD: bytes = bytes::fromhex(\"０１\");",
      "pairs of ASCII",
    ),
    (
      "const BAD: bytes = bytes::fromhex(b\"\\xff\");",
      "pairs of ASCII",
    ),
    (
      "const BAD: bytes = bytes::fromhex();",
      "expects one argument",
    ),
    (
      "const BAD: bytes = bytes::fromhex(\"ff\", \"41\");",
      "expects one argument",
    ),
    (
      "const BAD: bytes = bytes::fromhex(1);",
      "requires str or bytes",
    ),
    (
      "const BAD: bool = true || bytes::fromhex(4) == b\"\";",
      "requires str or bytes",
    ),
    (
      "const BAD: bool = true || b\"a\".hex(1) == \"\";",
      "separator must be str or bytes",
    ),
    ("const BAD: str = b\"a\".hex(\"\", 0);", "single ASCII"),
    ("const BAD: str = b\"\".hex(\"ø\");", "single ASCII"),
    ("const BAD: str = b\"\".hex(b\"\\x80\");", "single ASCII"),
    (
      "const BAD: str = b\"\".hex(\"-\", 1n);",
      "group size must be i32",
    ),
    (
      "const BAD: str = bytes(5592406).hex(\"/\");",
      "resource limit",
    ),
    ("const BAD: str = bytes(8388609).hex();", "resource limit"),
    (
      "const BAD: bytes = bytearray::fromhex(\"ff\");",
      "invalid operands",
    ),
    (
      "const BAD: bytes = bytes::fromhex(BAD.hex());",
      "constant cycle",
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
fn integer_byte_methods_require_correct_arguments_and_result_types() {
  for (body, message) in [
    ("true.bit_count();", "`bit_count` requires i32 or int"),
    ("bit_length(1.5);", "`bit_length` requires i32 or int"),
    ("bit_count(b\"\");", "`bit_count` requires i32 or int"),
    ("bit_length(1, 2);", "expected 1 argument"),
    ("to_bytes();", "expects 1 to 4 arguments"),
    (
      "1.to_bytes(2, \"little\", true, false);",
      "expects 1 to 4 arguments",
    ),
    ("true.to_bytes();", "requires i32 or int"),
    ("\"1\".to_bytes();", "requires i32 or int"),
    ("1.to_bytes(1n);", "expected i32, found int"),
    ("1.to_bytes(1, b\"big\");", "expected str, found bytes"),
    ("1.to_bytes(1, \"little\", 0);", "expected bool, found i32"),
    (
      "1.to_bytes(signed: true);",
      "named arguments require a declared function",
    ),
    ("int::from_bytes();", "expects 1 to 3 arguments"),
    (
      "int::from_bytes(3);",
      "requires a byte buffer or integer sequence",
    ),
    (
      "int::from_bytes(\"12\");",
      "requires a byte buffer or integer sequence",
    ),
    (
      "int::from_bytes([true]);",
      "bytes requires integer elements",
    ),
    ("int::from_bytes(b\"\", 1);", "expected str, found i32"),
    (
      "int::from_bytes(b\"\", \"big\", 0);",
      "expected bool, found i32",
    ),
    (
      "int::from_bytes(b\"\", \"big\", false, true);",
      "expects 1 to 3 arguments",
    ),
    (
      "let read = int::from_bytes;",
      "prelude function `int::from_bytes` needs a callback type",
    ),
    (
      "int::from_bytes::<i32>(b\"f\");",
      "does not take type arguments",
    ),
    (
      "int::<i32>::from_bytes(b\"f\");",
      "does not take type arguments",
    ),
    (
      "int::from_bytes(b\"\", signed: true);",
      "named arguments require a declared function",
    ),
    ("from_bytes(b\"\");", "unknown function `from_bytes`"),
    (
      "let n: i32 = int::from_bytes(b\"\");",
      "expected i32, found int",
    ),
    (
      "let data: bytearray = 1.to_bytes();",
      "expected bytearray, found bytes",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn integer_bytes_constants_validate_representations_and_skipped_types() {
  for (source, expected) in [
    ("const BAD: bytes = 256.to_bytes();", "does not fit"),
    (
      "const BAD: bytes = to_bytes(-129, 1, \"little\", true);",
      "does not fit",
    ),
    (
      "const BAD: bytes = (-1).to_bytes(0, \"big\", true);",
      "does not fit",
    ),
    ("const BAD: bytes = 0.to_bytes(-1);", "negative byte count"),
    (
      "const BAD: bytes = 0.to_bytes(16_777_217);",
      "resource limit",
    ),
    (
      "const BAD: bytes = 1.to_bytes(1, \"BIG\");",
      "byte order must be",
    ),
    (
      "const BAD: int = int::from_bytes(b\"\", \"\");",
      "byte order must be",
    ),
    (
      "const BAD: int = int::from_bytes(\"12\");",
      "requires bytes",
    ),
    ("const BAD: bytes = to_bytes(true);", "requires i32 or int"),
    (
      "const BAD: bool = false && int::from_bytes(1) == 0;",
      "requires bytes",
    ),
    (
      "const BAD: bool = false && 0.to_bytes(3, true) == b\"\";",
      "byte order must be str",
    ),
    (
      "const BAD: bool = true || 0.to_bytes(3, \"hi\", 1) == b\"\";",
      "signed flag must be bool",
    ),
    (
      "const BAD: bool = true || 0.to_bytes(3n) == b\"\";",
      "byte count must be i32",
    ),
    (
      "const BAD: i32 = bit_count(false);",
      "`bit_count` requires i32 or int",
    ),
    (
      "const BAD: int = int::from_bytes(BAD.to_bytes());",
      "constant cycle",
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
fn integer_ratios_and_properties_check_receivers_and_exact_types() {
  for (body, message) in [
    ("is_integer();", "expected 1 argument, found 0"),
    ("1.is_integer(2);", "expected 1 argument, found 2"),
    (
      "true.is_integer();",
      "requires i32, int or float, found bool",
    ),
    (
      "is_integer(1j);",
      "requires i32, int or float, found complex",
    ),
    ("as_integer_ratio();", "expected 1 argument, found 0"),
    ("0.5.as_integer_ratio(0.1);", "expected 1 argument, found 2"),
    (
      "(2j).as_integer_ratio();",
      "requires i32, int or float, found complex",
    ),
    (
      "as_integer_ratio(\"1.0\");",
      "requires i32, int or float, found str",
    ),
    ("false.real;", "no field `real` on bool"),
    ("b\"f\".imag;", "no field `imag` on bytes"),
    ("1.real::<int>;", "specialized method needs a call"),
    ("false.conjugate();", "invalid operand for Conjugate"),
    (
      "let n: int = 1.as_integer_ratio();",
      "expected int, found (int, int)",
    ),
    (
      "let n: i32 = 1.as_integer_ratio().0;",
      "expected i32, found int",
    ),
    ("let n: float = 1.real;", "expected float, found i32"),
    ("let d: int = 0.0.imag;", "expected int, found float"),
    (
      "let a = as_integer_ratio;",
      "prelude function `as_integer_ratio` needs a callback type",
    ),
    ("1.0.numerator;", "no field `numerator` on float"),
    ("true.denominator;", "no field `denominator` on bool"),
    ("1j.denominator;", "no field `denominator` on complex"),
    ("let n: i32 = 1.numerator;", "expected i32, found int"),
    (
      "let den: float = (-3n).denominator;",
      "expected float, found int",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn float_hex_requires_text_and_forbids_binary_grouping() {
  for (body, message) in [
    ("1.0.hex(\"-\");", "takes no separator"),
    ("(-1.0).hex(\" \", 1);", "takes no separator"),
    ("hex(1.0, None);", "takes no separator"),
    ("float::fromhex();", "expected 1 argument, found 0"),
    (
      "float::fromhex(\"1\", \"2\");",
      "expected 1 argument, found 2",
    ),
    ("float::fromhex(b\"01\");", "expected str, found bytes"),
    ("float::fromhex(1);", "expected str, found i32"),
    (
      "float::fromhex(memoryview(b\"01\"));",
      "expected str, found memoryview",
    ),
    (
      "float::fromhex(s: \"0\");",
      "named arguments require a declared function",
    ),
    (
      "float::<str>::fromhex(\"1\");",
      "does not take type arguments",
    ),
    (
      "float::fromhex::<str>(\"f\");",
      "does not take type arguments",
    ),
    (
      "let f = float::fromhex;",
      "prelude function `float::fromhex` needs a callback type",
    ),
    (
      "let n: int = float::fromhex(\"ff\");",
      "expected int, found float",
    ),
    ("let b: bytes = 1.0.hex();", "expected bytes, found str"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn float_hex_constants_validate_signatures_and_live_data() {
  for (source, expected) in [
    ("const BAD: str = hex(2.0, \"\");", "takes no separator"),
    (
      "const BAD: str = true.hex();",
      "requires i32, int, float or bytes in a constant",
    ),
    (
      "const BAD: float = float::fromhex();",
      "expects one argument",
    ),
    (
      "const BAD: float = float::fromhex(\"2\", \"3\");",
      "expects one argument",
    ),
    ("const BAD: float = float::fromhex(b\"f\");", "requires str"),
    (
      "const BAD: bool = false && float::fromhex(5) == 1.0;",
      "requires str",
    ),
    (
      "const BAD: float = float::fromhex(\"1p-\");",
      "invalid hexadecimal float",
    ),
    (
      "const BAD: float = float::fromhex(\"F.0_0\");",
      "invalid hexadecimal float",
    ),
    (
      "const BAD: float = float::fromhex(\"1.fffffffffffff8p+1023\");",
      "outside the finite range",
    ),
    (
      "const BAD: float = float::fromhex(\"1p99999999999999999999999999\");",
      "outside the finite range",
    ),
    (
      "const BAD: bool = false && 0.5.hex(\"-\") == \"\";",
      "takes no separator",
    ),
    (
      "const BAD: float = float::fromhex(BAD.hex());",
      "constant cycle",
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
fn integer_bases_check_types_and_arities() {
  for (body, message) in [
    ("bin();", "expected 1 argument, found 0"),
    ("bin(1.0);", "requires i32 or int, found float"),
    ("true.oct();", "requires i32 or int, found bool"),
    ("\"a\".bin();", "requires i32 or int, found str"),
    ("1.hex(\" \");", "takes no separator"),
    ("hex(8n, \" \", 1);", "takes no separator"),
    ("hex(1j);", "found complex"),
    ("oct(1, 2);", "expected 1 argument, found 2"),
    ("bin(1n, 2n);", "expected 1 argument, found 2"),
    ("int(7, 10);", "with a base requires str"),
    ("i32(1.0, 3);", "with a base requires str"),
    ("int([1], 3);", "with a base requires str"),
    ("i32(\"ff\", 16.0);", "integer base requires i32 or int"),
    ("int(\"abc\", true);", "integer base requires i32 or int"),
    ("\"ff\".int(\"16\");", "integer base requires i32 or int"),
    ("int(b\"11\", 10, false);", "expects at most 2 arguments"),
    ("\"3\".i32(4, 5);", "expects at most 2 arguments"),
    ("let x: i32 = int(\"1\", 2);", "expected i32, found int"),
    ("let y: int = i32(\"2\", 3);", "expected int, found i32"),
    (
      "int(\"0x1\", base: 0);",
      "named arguments require a declared function",
    ),
    ("bin::<int>(2n);", "does not take type arguments"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn integer_bases_check_live_and_skipped_constants() {
  for (source, expected) in [
    (
      "const A: int = int(\"x\", 2);",
      "invalid integer for the given base",
    ),
    (
      "const A: i32 = i32(\"-80000001\", 16);",
      "outside the i32 range",
    ),
    (
      "const A: i32 = i32(\"80000000\", 16);",
      "outside the i32 range",
    ),
    (
      "const A: int = int(\"010\", 0);",
      "invalid integer for the given base",
    ),
    (
      "const A: int = int(\"0X\", 16);",
      "invalid integer for the given base",
    ),
    (
      "const A: int = int(\"0b_2\", 2);",
      "invalid integer for the given base",
    ),
    (
      "const A: int = int(b\"\\xff\", 36);",
      "invalid integer for the given base",
    ),
    (
      "const A: int = int(\"1\", 1);",
      "base must be 0 or between 2 and 36",
    ),
    (
      "const A: int = int(\"0\", 37);",
      "base must be 0 or between 2 and 36",
    ),
    (
      "const A: int = int(\"1\", 1n << 500);",
      "base must be 0 or between 2 and 36",
    ),
    (
      "const A: bool = false && int(\"\", \"2\") == 0n;",
      "integer base requires i32 or int",
    ),
    (
      "const A: bool = true || i32(9, 10) == 1;",
      "with a base requires str or bytes",
    ),
    ("const A: str = true.bin();", "requires i32 or int"),
    ("const A: str = \"1\".oct();", "requires i32 or int"),
    ("const A: str = 1n.hex(\" \");", "takes no separator"),
    ("const A: int = int(A.hex(), 0);", "constant cycle"),
    ("const A: str = bin(1n << 16777214);", "resource limit"),
    ("const A: str = oct(-(1n << 50331639));", "resource limit"),
    ("const A: str = hex(1n << 67108856);", "resource limit"),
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

// Exercise the normal compiler thread stack near the syntax limit.
// Oversized input must also reach the diagnostic without an overflow.
#[test]
fn deeply_nested_expressions_stay_within_the_syntax_budget() {
  for (prefix, leaf, suffix, depth) in [
    ("pow(1, ", "3n", ")", 62),
    ("pow(2, ", "1n", ", 3)", 62),
    ("2.pow(", "1n", ", 3)", 62),
    ("int(", "1", ")", 62),
    ("::int(", "1", ")", 62),
    ("std::num::int(", "1", ")", 62),
    ("#try(", "1", ")", 62),
    ("append(", "[1]", ", 4)", 61),
    ("extend(", "[1]", ", [1])", 61),
    ("[].extend(", "[1]", ")", 61),
    ("replace(\"a\", \"a\", ", "\"x\"", ")", 62),
    ("match 3 { _ => ", "1", " }", 62),
    ("match 2 { v if let 1 = ", "1", " => v, _ => 0 }", 62),
    ("match 2 { v if let [1] = ", "[1]", " => [v], _ => [] }", 61),
    ("[1 for i in ", "[1]", "]", 61),
    ("[1 for i in [1] if let [v] = ", "[1]", "]", 61),
    ("[1 for i in [1] if ", "true", "].len() == 1", 15),
    ("loop { break match 3 { _ => ", "1", " }; }", 20),
    ("loop { break ", "42", "; }", 31),
  ] {
    let program = |n| {
      format!(
        "fn f() {{ let x = {}{leaf}{}; }}",
        prefix.repeat(n),
        suffix.repeat(n)
      )
    };
    check(&program(depth));
    let err = Package::single(program(100)).check().unwrap_err();
    assert!(err.message.contains("nesting limit"), "{err:?}");
  }
}

#[test]
fn deep_expressions_reach_innermost_overloads_and_pattern_errors() {
  // Each empty receiver needs evidence from the inner argument.
  let prefix = "list().extend(".repeat(61);
  let suffix = ")".repeat(61);
  check(&format!(
    r#"
    fn f() {{ let values = {prefix}load(1){suffix}; }}
    multi fn load(n: i32) -> [i32] {{ [n] }}
    multi fn load(s: str) -> [str] {{ [s] }}
    "#
  ));
  let tests = "[1 for i in [1] if let true = ".repeat(61);
  let close = "]".repeat(61);
  assert_body_error(
    &format!("let values = {tests}true{close};"),
    "incompatible pattern for [i32]",
  );
}

#[test]
fn break_values_target_only_a_local_loop_expression() {
  for (body, message) in [
    ("break 5;", "loop control outside a loop"),
    (
      "loop { let f = (x: i32) => { break x; }; }",
      "loop control outside a loop",
    ),
    (
      "loop { let f = (x: i32) => { continue; }; }",
      "loop control outside a loop",
    ),
    (
      "while true { break 3; }",
      "a break value requires a `loop` expression",
    ),
    (
      "for i in 0..2 { break i; }",
      "a break value requires a `loop` expression",
    ),
    (
      "loop { while true { break 2; } }",
      "a break value requires a `loop` expression",
    ),
    (
      "loop { for i in 0..2 { break i; } }",
      "a break value requires a `loop` expression",
    ),
    (
      "let a = [ { break 2; } for i in 0..3 ];",
      "a break value requires a `loop` expression",
    ),
    (
      "loop { let a = [ { break 2; } for i in 0..3 ]; break; }",
      "a break value requires a `loop` expression",
    ),
    ("loop { break 1 break 2; }", "expected `;`"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn loop_results_have_one_type_and_do_not_export_locals() {
  for (body, message) in [
    ("loop { 3 }", "expected None, found i32"),
    (
      "let a = loop { if true { break; } break 1; };",
      "expected None, found i32",
    ),
    (
      "loop { loop { break 42; } } println(42);",
      "expected None, found i32",
    ),
    ("let a: i32 = loop { break; };", "expected i32, found None"),
    (
      "let a = loop { if true { break 42; } break; };",
      "expected i32, found None",
    ),
    (
      "let a = loop { if true { break 1; } break false; };",
      "expected i32, found bool",
    ),
    (
      "let a = loop { break { if true { break 1; } false }; };",
      "expected i32, found bool",
    ),
    (
      "let ok: bool = loop { break 42; };",
      "expected bool, found i32",
    ),
    (
      "let x = loop { let n = 42; break n; }; println(n);",
      "unknown name `n`",
    ),
    (
      "let a = loop { break []; };",
      "cannot infer the element type",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn only_a_reachable_break_value_allows_execution_to_resume() {
  for (body, message) in [
    (
      "loop { if true { return; } } println(42);",
      "unreachable statement",
    ),
    (
      "loop { loop { break; } } println(42);",
      "unreachable statement",
    ),
    (
      "loop { break { return; }; } println(1);",
      "unreachable statement",
    ),
    (
      "let x = loop { break loop { continue; }; }; println(x);",
      "unreachable statement",
    ),
    ("loop { break; 3 }", "unreachable expression"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn named_exits_require_a_visible_loop_in_the_same_function() {
  for (body, message) in [
    ("break 'missing;", "unknown loop label"),
    ("continue 'outside;", "unknown loop label"),
    ("loop { break 'other 1; }", "unknown loop label"),
    ("'a: loop { break 'a; } break 'a;", "unknown loop label"),
    (
      "'outer: loop { let f = () => { break 'outer; }; }",
      "unknown loop label",
    ),
    (
      "'outer: loop { let f = () => { continue 'outer; }; }",
      "unknown loop label",
    ),
    (
      "'outer: loop { let f = () => loop { break 'outer 1; }; }",
      "unknown loop label",
    ),
    (
      "'scan: for i in { if false {break 'scan;} 1 }..4 { break; }",
      "unknown loop label",
    ),
    (
      "'a: loop { let n = 2; break; } continue 'a;",
      "unknown loop label",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn loop_labels_require_a_name_and_a_loop() {
  for (body, message) in [
    ("'test: if true {}", "a label must introduce"),
    ("'test: let x = 1;", "a label must introduce"),
    ("'tag: { break 'tag; }", "a label must introduce"),
    (
      "let x = 'scan: for i in 0..1 { break 'scan; };",
      "a label must introduce",
    ),
    ("'for: loop { break; }", "expected a loop label"),
    ("'_: loop { break; }", "expected a loop label"),
    ("' name: loop { break; }", "expected a loop label"),
    ("'missing loop { break; }", "expected `:`"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn a_labeled_exit_uses_the_type_and_reachability_of_its_target() {
  for (body, message) in [
    (
      "'scan: for i in 1..3 { loop { break 'scan i; } }",
      "a break value requires a `loop` expression",
    ),
    (
      "'scan: while true { for i in 1..2 { break 'scan i; } }",
      "a break value requires a `loop` expression",
    ),
    (
      "'line: loop { 'line: while true { break 'line 7; } }",
      "a break value requires a `loop` expression",
    ),
    (
      "'outer: for i in 0..4 { break 'outer: loop { break 1; }; }",
      "a break value requires a `loop` expression",
    ),
    (
      "'scan: loop { continue 'scan 3; }",
      "continue cannot carry a value",
    ),
    (
      "'scan: loop { continue 3; }",
      "continue cannot carry a value",
    ),
    (
      "'scan: loop { if false { break false; } loop { break 'scan 2; } };",
      "expected bool, found i32",
    ),
    (
      "let x: str = 'a: loop { loop { break 'a; } };",
      "expected str, found None",
    ),
    (
      "'outer: loop { loop { break 'outer { if true { break 'outer 1; } false }; } };",
      "expected i32, found bool",
    ),
    (
      "'scan: loop { loop { break 'scan 2; } println(7); };",
      "unreachable statement",
    ),
    (
      "'a: loop { 'a: loop { break 'a; } } println(7);",
      "unreachable statement",
    ),
    (
      "'scan: loop { for i in 0..2 { continue 'scan; } } println(3);",
      "unreachable statement",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn divmod_requires_two_real_arguments_and_promotes_both_tuple_fields() {
  for (body, message) in [
    ("divmod();", "expected 2 arguments, found 0"),
    ("divmod(1);", "expected 2 arguments, found 1"),
    ("divmod(2, 3, 4);", "expected 2 arguments, found 3"),
    ("1.divmod();", "expected 2 arguments, found 1"),
    ("1.divmod(2, 3);", "expected 2 arguments, found 3"),
    ("divmod(true, 2);", "found bool and i32"),
    ("divmod(2, false);", "found i32 and bool"),
    ("divmod(1j, 2);", "found complex and i32"),
    ("1.divmod(2.0 + 1j);", "found i32 and complex"),
    ("[1].divmod(3);", "found [i32] and i32"),
    ("divmod(b\"3\", 4);", "found bytes and i32"),
    ("divmod(None, 2);", "found None and i32"),
    ("divmod(2, \"2\");", "found i32 and str"),
    (
      "divmod(a: 1, b: 2);",
      "named arguments require a declared function",
    ),
    ("divmod::<int>(1, 2);", "does not take type arguments"),
    (
      "let x: (i32, i32) = divmod(7, 2);",
      "expected (i32, i32), found (int, int)",
    ),
    (
      "let x: (int, int) = divmod(2.0, 3);",
      "expected (int, int), found (float, float)",
    ),
    (
      "let x: (float, float) = divmod(9, 3);",
      "expected (float, float), found (int, int)",
    ),
    ("let x = divmod(4, 2).2;", "no field `2` on (int, int)"),
    (
      "let (q, r, extra) = divmod(8, 3);",
      "tuple has 2 fields, pattern has 3",
    ),
    ("divmod(\"x\", { return; });", "requires two real numbers"),
    ("divmod({ return; }, false);", "requires two real numbers"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn divmod_is_a_runtime_tuple() {
  for (source, expected) in [
    (
      "const PAIR: (int, int) = divmod(9, 4);",
      "expected a scalar constant expression",
    ),
    (
      "const DAY: int = divmod(123, 24).0;",
      "invalid operands in constant expression",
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
fn a_power_with_a_modulus_requires_three_integer_inputs() {
  for (body, message) in [
    ("pow();", "expects 2 or 3 arguments, got 0"),
    ("pow(5);", "expects 2 or 3 arguments, got 1"),
    ("pow(1, 2, 3, 4);", "expects 2 or 3 arguments, got 4"),
    ("1.pow(2, 3, 4);", "expects 2 or 3 arguments, got 4"),
    ("2.pow();", "expects 2 or 3 arguments, got 1"),
    ("pow(1.0, 2, 3);", "found float, i32 and i32"),
    ("pow(1, 2.0, 3);", "found i32, float and i32"),
    ("pow(1, 2, 3.0);", "found i32, i32 and float"),
    ("pow(1, false, 3);", "found i32, bool and i32"),
    ("pow(false, 1, 3);", "found bool, i32 and i32"),
    ("pow(1, 2, true);", "found i32, i32 and bool"),
    ("pow(1, 2, 3j);", "found i32, i32 and complex"),
    ("[1, 2].pow(3, 4);", "found [i32], i32 and i32"),
    ("pow(1, b\"7\", 4);", "found i32, bytes and i32"),
    ("pow(1, 2, None);", "found i32, i32 and None"),
    (
      "pow(a: 1, b: 2, m: 3);",
      "named arguments require a declared function",
    ),
    ("pow::<int>(1, 2, 3);", "does not take type arguments"),
    ("let x: i32 = pow(7, 2, 3);", "expected i32, found int"),
    ("let f: float = 3.pow(2, 3);", "expected float, found int"),
    ("pow(1, { return; }, false);", "requires three integers"),
    ("pow({ return; }, \"x\", 23);", "requires three integers"),
    ("pow(\"bad\", 1, { return; });", "requires three integers"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn modular_constants_check_all_operands_and_evaluate_only_live_calls() {
  for (source, expected) in [
    ("const VALUE: int = pow(2, 3, 0);", "modulus cannot be zero"),
    (
      "const VALUE: int = pow(0, -1, 3);",
      "base is not invertible",
    ),
    (
      "const VALUE: int = pow(-6, -1, -9);",
      "base is not invertible",
    ),
    ("const VALUE: int = 2.pow(-1, 4);", "base is not invertible"),
    (
      "const VALUE: int = pow(2, -1);",
      "negative integer exponent",
    ),
    (
      "const VALUE: int = pow(2, 3, 4.0);",
      "requires three integers",
    ),
    (
      "const VALUE: bool = true || pow(false, 1, 1) == 0;",
      "requires three integers",
    ),
    (
      "const VALUE: bool = false && pow(1, 2, \"1\") == 0;",
      "requires three integers",
    ),
    (
      "const VALUE: int = pow(1, 2, 3, 4);",
      "expects 2 or 3 arguments, got 4",
    ),
    (
      "const VALUE: int = 2.pow();",
      "expects 2 or 3 arguments, got 1",
    ),
    (
      "const VALUE: int = pow(1, 2, 3); fn pow(a: i32, b: i32, c: i32) -> int { 1 }",
      "expected a scalar constant expression",
    ),
    (
      "const VALUE: i32 = pow(2, 4, 5);",
      "expected i32, found int",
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
fn padding_checks_receiver_width_fill_and_result_types() {
  for (body, message) in [
    ("center();", "expects 2 to 3 arguments"),
    ("\"x\".center();", "expects 2 to 3 arguments"),
    ("\"x\".ljust(3, \"A\", \"B\");", "expects 2 to 3 arguments"),
    ("\"x\".zfill(3, \".\");", "expects 2 arguments"),
    ("rjust(42, 3);", "requires text or a binary sequence"),
    ("[1].ljust(3);", "requires text or a binary sequence"),
    ("\"x\".ljust(3n);", "expected i32, found int"),
    ("\"x\".rjust(3.5);", "expected i32, found float"),
    ("b\"x\".center(None);", "expected i32, found None"),
    ("\"x\".zfill(false);", "expected i32, found bool"),
    ("\"x\".ljust(\"4\");", "expected i32, found str"),
    ("\"x\".center(4, b\"x\");", "expected str as fill"),
    ("b\"a\".center(4, \"x\");", "as fill, found str"),
    ("b\"\".ljust(4, 46);", "as fill, found i32"),
    ("memoryview(b\"\").rjust(4, None);", "as fill, found None"),
    (
      "b\"\".zfill(width: 3);",
      "named arguments require a declared function",
    ),
    ("ljust::<bytes>(b\"\", 3);", "does not take type arguments"),
    (
      "let raw = b\"a\"; let x: bytearray = raw.rjust(3);",
      "expected bytearray, found bytes",
    ),
    (
      "let b: bytes = bytearray(b\"a\").center(4);",
      "expected bytes, found bytearray",
    ),
    (
      "let b: memoryview = memoryview(b\"a\").zfill(3);",
      "expected memoryview, found bytes",
    ),
    (
      "let b: bytes = \"x\".rjust(4);",
      "expected bytes, found str",
    ),
    ("\"x\".ljust({ return; }, b\" \");", "expected str as fill"),
    ("ljust({ return; }, 1, false);", "as fill, found bool"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn constant_padding_checks_types_sizes_and_cycles() {
  for (source, expected) in [
    (
      "const Q: str = \"x\".ljust(1, \"\");",
      "fill must be one Unicode scalar",
    ),
    (
      "const Q: str = \"x\".center(-1, \"é\");",
      "fill must be one Unicode scalar",
    ),
    (
      "const Q: bytes = b\"foo\".rjust(6, b\"xy\");",
      "fill must be one byte",
    ),
    (
      "const Q: bool = false && \"a\".rjust(2, b\"_\") == \"ok\";",
      "same type as the padded constant",
    ),
    (
      "const Q: bytes = center(b\"x\", 1, \"y\");",
      "same type as the padded constant",
    ),
    (
      "const Q: str = \"x\".zfill(3n);",
      "`zfill` width must be i32",
    ),
    (
      "const Q: str = 9.ljust(2);",
      "`ljust` requires str or bytes",
    ),
    (
      "const Q: bytes = b\"0\".zfill(2147483647);",
      "resource limit",
    ),
    ("const Q: str = \"π\".rjust(16777216);", "resource limit"),
    (
      "const Q: str = \"x\".ljust(4194305, \"🧵\");",
      "resource limit",
    ),
    (
      "const Q: str = \"x\".center(3, \"a\", \"b\");",
      "expects 2 to 3 arguments",
    ),
    (
      "const Q: str = \"x\".zfill(20); fn zfill(n: str, width:i32) -> str { n }",
      "expected a scalar constant expression",
    ),
    ("const Q: str = \"x\".rjust(4, Q);", "constant cycle"),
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
fn expandtabs_checks_receivers_sizes_and_results() {
  for (body, message) in [
    ("expandtabs();", "expects 1 to 2 arguments"),
    ("\"x\".expandtabs(1, 2);", "expects 1 to 2 arguments"),
    ("expandtabs(7);", "requires text or a binary sequence"),
    ("[1].expandtabs();", "requires text or a binary sequence"),
    ("b\"A\".expandtabs(false);", "expected i32, found bool"),
    ("\"abc\".expandtabs(1.5);", "expected i32, found float"),
    ("\"x\".expandtabs(7n);", "expected i32, found int"),
    (
      "\"x\".expandtabs(2147483648);",
      "integer outside the i32 range",
    ),
    ("\"x\".expandtabs(missing);", "unknown name `missing`"),
    (
      "let out: str = b\"abc\".expandtabs();",
      "expected str, found bytes",
    ),
    (
      "let out: bytearray = memoryview(b\"abc\").expandtabs(4);",
      "expected bytearray, found bytes",
    ),
    (
      "let out: bytes = bytearray().expandtabs(4);",
      "expected bytes, found bytearray",
    ),
    (
      "let v = expandtabs;",
      "prelude function `expandtabs` needs a callback type",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn constant_expandtabs_checks_skipped_types_and_live_limits() {
  for (source, expected) in [
    ("const A: str = expandtabs();", "expects 1 to 2 arguments"),
    (
      "const A: str = \"x\".expandtabs(1, 2);",
      "expects 1 to 2 arguments",
    ),
    (
      "const A: bytes = expandtabs(true);",
      "`expandtabs` requires str or bytes",
    ),
    (
      "const A: str = \"x\".expandtabs(2n);",
      "`expandtabs` width must be i32",
    ),
    (
      "const A: str = \"x\".expandtabs(false);",
      "`expandtabs` width must be i32",
    ),
    (
      "const A: bool = false && \"a\".expandtabs(true) == \"\";",
      "`expandtabs` width must be i32",
    ),
    (
      "const A: str = \"\\t\".expandtabs(2147483647);",
      "scalar value exceeds the resource limit",
    ),
    (
      "const A: str = \"🍵\\t\".expandtabs(16777214);",
      "scalar value exceeds the resource limit",
    ),
    (
      "const A: bytes = b\"a\\tb\\t\".expandtabs(8388609);",
      "scalar value exceeds the resource limit",
    ),
    (
      "const A: str = \"x\".expandtabs(A.len());",
      "constant cycle",
    ),
    (
      "const A: bytearray = bytearray(b\"abc\").expandtabs(4);",
      "expected a scalar constant expression",
    ),
    (
      "const A: str = \"x\".expandtabs(8); fn expandtabs(v: str, n: i32) -> str { v }",
      "expected a scalar constant expression",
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
fn condition_chains_validate_each_pattern_and_keep_names_local() {
  for (body, message) in [
    (
      "if true && let n = 2 { println(n); }",
      "this pattern always matches",
    ),
    (
      "if let [n] = [1] && let _ = n {}",
      "this pattern always matches",
    ),
    ("if false && let [a] = [bad] {}", "unknown name `bad`"),
    (
      "if true && let [x] = [1] && x {}",
      "expected bool, found i32",
    ),
    (
      "if let [x] = [1] && 3 && x > 0 {}",
      "expected bool, found i32",
    ),
    (
      "if let [x] = [1] && x > 0 { } else { println(x); }",
      "unknown name `x`",
    ),
    (
      "if let [x] = [1] && x > 0 {} println(x);",
      "unknown name `x`",
    ),
    ("if x > 0 && let [x] = [1] {}", "unknown name `x`"),
    ("if let [x] = [1] && let [y] = [y] {}", "unknown name `y`"),
    (
      "if let [x] = [1] && let [n, n] = [x, x] {}",
      "duplicate pattern binding `n`",
    ),
    (
      "while let [x] = [1] && x > 0 { break; } println(x);",
      "unknown name `x`",
    ),
    (
      "let ns = [n for row in [[1]] if let [n] = row && n > 0]; println(n);",
      "unknown name `n`",
    ),
    (
      "if let [x] = [1] && { x += 1; true } {}",
      "cannot assign to immutable `x`",
    ),
    (
      "if true && let [s] = \"abc\" {}",
      "expected a list, found str",
    ),
    (
      "if let [x] = [1] || x > 1 {}",
      "conditional bindings join tests with `&&`",
    ),
    (
      "if true || let [x] = [1] {}",
      "a conditional binding must start a test or follow `&&`",
    ),
    (
      "if true || false && let [x] = [1] {}",
      "a conditional binding must start a test or follow `&&`",
    ),
    (
      "if (let [x] = [1]) && x > 0 {}",
      "a conditional binding must start a test or follow `&&`",
    ),
    (
      "let b = true && let [x] = [1];",
      "a conditional binding must start a test or follow `&&`",
    ),
    (
      "if let [x] = [1] && let [y] = [x] || y > 0 {}",
      "conditional bindings join tests with `&&`",
    ),
    (
      "if true && let [x] = [1] || true {}",
      "conditional bindings join tests with `&&`",
    ),
    ("if true && let [x] [1] {}", "expected `=`"),
    ("if true && let [x] = [1] { x }", "expected None, found i32"),
    (
      "if let [x] = [1] && true { \"a\" } else { x }",
      "expected None, found str",
    ),
    (
      "if let [x] = [1] && x is str {}",
      "the left operand of `is` must be a union",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn match_guards_check_coverage_and_each_binding_in_order() {
  for (body, message) in [
    (
      "match [2] { row if let [x] = row => x };",
      "non-exhaustive match, missing `[]`",
    ),
    (
      "match true { true if let [n] = [2] => (), false => () };",
      "non-exhaustive match, missing `true`",
    ),
    (
      "match 2 { _ => 0, x if let [y] = [x] => y };",
      "unreachable match arm",
    ),
    (
      "match 2 { x if let n = x => n, _ => 0 };",
      "this pattern always matches",
    ),
    (
      "match [2] { x if let [_] = x && 7 => 1, _ => 0 };",
      "expected bool, found i32",
    ),
    (
      "match (2, 2) { (x, 0) | (x, 0) if let [n] = [x] => n, _ => 0 };",
      "unreachable pattern alternative",
    ),
    (
      "match [2] { row if let [x] = row => x, _ => x };",
      "unknown name `x`",
    ),
    (
      "match [2] { row if let [x] = row => x, _ => 0 }; println(x);",
      "unknown name `x`",
    ),
    (
      "match [2] { row if let [x] = row => x, _ if x > 0 => 1, _ => 0 };",
      "unknown name `x`",
    ),
    (
      "match [2] { row if false && let [x] = missing => x, _ => 0 };",
      "unknown name `missing`",
    ),
    (
      "match true { _ if let [x] = [x] => x, _ => 0 };",
      "unknown name `x`",
    ),
    (
      "match [2] { row if let [x] = row || true => x, _ => 0 };",
      "conditional bindings join tests with `&&`",
    ),
    (
      "match [2] { row if let [x] = row && { x = 3; true } => x, _ => 0 };",
      "cannot assign to immutable `x`",
    ),
    (
      "match [2] { row if let [n] row => n, _ => 0 };",
      "expected `=`",
    ),
    (
      "match 1 { x if let [n] = x => n, _ => 0 };",
      "expected a list, found i32",
    ),
    (
      "match [1] { x if let [n] = x => n, _ => false };",
      "expected i32, found bool",
    ),
    (
      "match [1] { x if let [n, n] = x => n, _ => 0 };",
      "duplicate pattern binding `n`",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn whole_bindings_require_a_name_and_preserve_pattern_and_scope_rules() {
  for (body, message) in [
    ("let _ @ (x, y) = (1, 2);", "expected a name before `@`"),
    ("let mut _ @ v = 1;", "expected a name before `@`"),
    ("let 7 @ x = 7;", "expected a binding name before `@`"),
    (
      "if let [v] @ x = [1] {}",
      "expected a binding name before `@`",
    ),
    ("let n @ = 1;", "expected a pattern after `@`"),
    (
      "match 1 { x @ => (), _ => () };",
      "expected a pattern after `@`",
    ),
    ("if let n @ @ 1 = 1 {}", "expected a pattern after `@`"),
    ("let x @ (x, _) = (1, 2);", "duplicate pattern binding `x`"),
    ("let x @ x = 1;", "duplicate pattern binding `x`"),
    ("let n @ 1 = 1;", "this pattern can fail"),
    ("let row @ [x] = [1];", "this pattern can fail"),
    ("for row @ [a, b] in [[1, 2]] {}", "this pattern can fail"),
    ("if let v @ _ = 1 {}", "this pattern always matches"),
    (
      "while let v @ (a, b) = (1, 2) {}",
      "this pattern always matches",
    ),
    (
      "match 7 { n @ 7 | 8 => n, _ => 0 };",
      "alternative does not bind `n`",
    ),
    (
      "match 7 { n @ 7 | mut n @ 8 => n, _ => 0 };",
      "same mutability",
    ),
    (
      "match (1, \"s\") { (x @ 1, _) | (_, x @ \"s\") => (), _ => () };",
      "expected i32 in every alternative",
    ),
    ("match true { yes @ true => yes };", "missing `false`"),
    (
      "match false { b @ _ => b, true => true };",
      "unreachable match arm",
    ),
    (
      "match 1 { n @ 1 => n, v @ 1 => v, _ => 0 };",
      "unreachable match arm",
    ),
    (
      "if let x @ (1 | 1) = 1 {}",
      "unreachable pattern alternative",
    ),
    (
      "match 7 { n @ \"wrong\" => (), _ => () };",
      "incompatible pattern for i32",
    ),
    (
      "let item @ (a, b) = (1, 3); item = (2, 4);",
      "immutable `item`",
    ),
    ("let mut item @ (a, b) = (1, 3); a = 0;", "immutable `a`"),
    (
      "let f = (mut whole @ (x, y): (i32, i32)) => x + y;",
      "lambda parameters are immutable",
    ),
    (
      "let f = (all @ (mut x, y): (i32, i32)) => x + y;",
      "lambda parameters are immutable",
    ),
    (
      "let f = (whole @ (whole, y): (i32, i32)) => y;",
      "duplicate lambda parameter `whole`",
    ),
    (
      "let f = (whole @ (x, y): (i32, i32), whole: str) => y;",
      "duplicate lambda parameter `whole`",
    ),
    ("let f = (v @ [x]: [i32]) => x;", "this pattern can fail"),
    ("let f = (v @ (x,y)) => v;", "cannot infer the input type"),
    (
      "if let row @ [n] = [2] {} else { println(row); }",
      "unknown name `row`",
    ),
    ("if let t @ [a] = t {}", "unknown name `t`"),
    ("let r = 1 @ 2;", "expected `;`"),
    ("let v = f\"{1 @ 2}\";", "expected `}`"),
    ("let a @ b: str = 1;", "expected str, found i32"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn range_patterns_require_nonempty_integer_intervals_and_valid_bindings() {
  for (body, message) in [
    (
      "match 1 { 1..1 => (), _ => () };",
      "empty integer range pattern",
    ),
    (
      "match 1 { 2..1 => (), _ => () };",
      "empty integer range pattern",
    ),
    (
      "match 1 { 2..=1 => (), _ => () };",
      "empty integer range pattern",
    ),
    ("if let ..-2147483648 = 2 {}", "empty integer range pattern"),
    ("if let ..=2147483647 = 2 {}", "this pattern always matches"),
    (
      "while let -2147483648.. = 10 {}",
      "this pattern always matches",
    ),
    ("if let ..-1 | -1.. = 1 {}", "this pattern always matches"),
    ("if let ..=0 | 1.. = 1n {}", "this pattern always matches"),
    (
      "if let -2147483649..1 = 0 {}",
      "integer outside the i32 range",
    ),
    (
      "if let 0..2147483648 = 1 {}",
      "integer outside the i32 range",
    ),
    (
      "match 1 { 0n..=1 => (), _ => () };",
      "expected an i32 range bound",
    ),
    (
      "match true { 0..1 => (), _ => () };",
      "integer range pattern requires i32 or int, found bool",
    ),
    (
      "if let 0..=1 = 1.0 {}",
      "integer range pattern requires i32 or int, found float",
    ),
    (
      "if let 0..1 = [3] {}",
      "integer range pattern requires i32 or int, found [i32]",
    ),
    (
      "if let 0.0..=1.0 = 1.0 {}",
      "range pattern bounds must be integer literals",
    ),
    (
      "if let 1..=2.0 = 1 {}",
      "range pattern bounds must be integer literals",
    ),
    ("match 1 { .. => () };", "expected an integer range bound"),
    (
      "match 1 { 0..= => (), _ => () };",
      "expected an integer range bound",
    ),
    ("match 1 { ..= => () };", "expected an integer range bound"),
    (
      "match 1 { 1..3..5 => (), _ => () };",
      "a range pattern has at most two bounds",
    ),
    (
      "match 1 { 0..X => (), _ => () };",
      "expected an integer range bound",
    ),
    (
      "match 1 { y..7 => (), _ => () };",
      "range pattern bounds must be integer literals",
    ),
    ("match 1 { 1..=2+1 => (), _ => () };", "expected `=>`"),
    ("let n @ 1..4 = 1;", "this pattern can fail to match"),
    ("for v @ 1..=6 in [1] {}", "this pattern can fail to match"),
    (
      "let f = (v @ 2..=3: i32) => v;",
      "this pattern can fail to match",
    ),
    (
      "let x: i32 | str = 2; match x { 2.. => (), _ => () };",
      "integer range pattern requires i32 or int, found i32 | str",
    ),
    (
      "if let value @ 3..=7 = 2 {} else { println(value); }",
      "unknown name `value`",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn range_coverage_reports_missing_and_unreachable_values() {
  for (body, message) in [
    ("match 1 { ..0 => (), 1.. => () };", "missing `0`"),
    ("match 1n { ..-3n => (), -2n.. => () };", "missing `-3`"),
    (
      "match 1 { ..=0 => (), 0..=6 => (), 1..5 => (), _ => () };",
      "unreachable match arm",
    ),
    (
      "match 1 { ..=0 => (), 1.. => (), _ => () };",
      "unreachable match arm",
    ),
    (
      "match 1 { ..4 => (), 3 => (), _ => () };",
      "unreachable match arm",
    ),
    (
      "match 1 { 2 => (), 2..=2 => (), _ => () };",
      "unreachable match arm",
    ),
    (
      "match 1 { 1..=6 | 2..4 => (), _ => () };",
      "unreachable pattern alternative",
    ),
    (
      "match 1 { 1..3 | 3..6 | 2..5 => (), _ => () };",
      "unreachable pattern alternative",
    ),
    (
      "match 1 { 1..3 | n @ 3..6 => (), _ => () };",
      "first pattern alternative does not bind `n`",
    ),
    (
      "if let x @ 1..4 | mut x @ 5..6 = 1 {}",
      "same mutability in every alternative",
    ),
    (
      "match (1,true) { (..=4, _) => (), (5.., true) => () };",
      "missing `(5, false)`",
    ),
    (
      "match (1n,true) { (..0, _) => (), (1.., _) => (), (0, false) => () };",
      "missing `(0, true)`",
    ),
    (
      "match [1] { [] => (), [(..0), ..] => (), [1.., ..] => () };",
      "missing `[0]`",
    ),
    (
      "match 1 { 1..=5 if true => (), ..1 => (), 6.. => () };",
      "missing `1`",
    ),
    (
      "if let ..1 | 1..=3 | 2..4 = 4 {}",
      "unreachable pattern alternative",
    ),
    (
      "match 2 { ..0 => (), 0..=0 => (), 1..=2147483646 => () };",
      "missing `2147483647`",
    ),
    ("match 2 { -2147483647.. => () };", "missing `-2147483648`"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn round_checks_arity_operands_and_precision_result_type() {
  for (body, message) in [
    ("round();", "`round` expects 1 or 2 arguments, got 0"),
    ("round(1, 2, 3);", "`round` expects 1 or 2 arguments, got 3"),
    (
      "3.5.round(1, 2);",
      "`round` expects 1 or 2 arguments, got 3",
    ),
    ("round(\"4\");", "`round` requires i32, int or float"),
    ("round(4j);", "`round` requires i32, int or float"),
    ("round(true);", "`round` requires i32, int or float"),
    ("round([1]);", "`round` requires i32, int or float"),
    ("round(None);", "`round` requires i32, int or float"),
    (
      "round(2.5, 2.0);",
      "rounding precision requires i32, int or None",
    ),
    (
      "round(1, false);",
      "rounding precision requires i32, int or None",
    ),
    (
      "round(3, \"2\");",
      "rounding precision requires i32, int or None",
    ),
    (
      "let n: int | None = 3n; round(1.5, n);",
      "rounding precision requires i32, int or None",
    ),
    (
      "let x: int | float = 3n; round(x);",
      "`round` requires i32, int or float",
    ),
    ("let a: i32 = round(23);", "expected i32, found int"),
    ("let b: int = round(12.75, 0);", "expected int, found float"),
    (
      "let x: float = round(12.75, None);",
      "expected float, found int",
    ),
    ("let y: float = round(12, -1);", "expected float, found int"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn round_constants_reject_invalid_types_even_on_a_skipped_path() {
  for (source, expected) in [
    (
      "const X: int = round(float(\"inf\"));",
      "cannot round a nonfinite float to int",
    ),
    (
      "const X: int = round(float(\"nan\"), None);",
      "cannot round a nonfinite float to int",
    ),
    (
      "const X: float = round(1.7976931348623157e308, -308);",
      "rounded value outside the float range",
    ),
    (
      "const X: int = round();",
      "`round` expects 1 or 2 arguments, got 0",
    ),
    (
      "const X: int = round(1, 2, 3);",
      "`round` expects 1 or 2 arguments, got 3",
    ),
    (
      "const X: int = round(\"x\");",
      "`round` requires i32, int or float",
    ),
    (
      "const X: int = round(1, \"1\");",
      "rounding precision requires i32, int or None",
    ),
    (
      "const X: bool = true || round(1, false) == 3;",
      "rounding precision requires i32, int or None",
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
fn identifier_spelling_requires_a_single_string() {
  for (body, message) in [
    ("b\"foo\".isidentifier();", "requires str, found bytes"),
    (
      "let v: bytearray = b\"foo\"; isidentifier(v);",
      "requires str, found bytearray",
    ),
    (
      "memoryview(b\"ok\").isidentifier();",
      "requires str, found memoryview",
    ),
    ("isidentifier(1);", "requires str, found i32"),
    ("isidentifier();", "expected 1 argument, found 0"),
    ("\"x\".isidentifier(\"z\");", "expected 1 argument, found 2"),
    (
      "let x: i32 = \"a\".isidentifier();",
      "expected i32, found bool",
    ),
    (
      "let v: str | None = \"name\"; v.isidentifier();",
      "requires str, found str | None",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn sampling_requires_an_iterable_and_one_i32_stride() {
  for (body, message) in [
    ("step_by();", "expected 2 arguments, found 0"),
    ("step_by([1], 3, 4);", "expected 2 arguments, found 3"),
    ("[1].step_by();", "expected 2 arguments, found 1"),
    ("[1].step_by();", "expected 2 arguments, found 1"),
    ("42.step_by(1);", "expected a sequence, found i32"),
    ("[1].step_by(2n);", "expected i32, found int"),
    ("\"x\".step_by(false);", "expected i32, found bool"),
    (
      "let a: str = \"a\".step_by(1);",
      "expected str, found [str]",
    ),
    (
      "let a: range = range(3).step_by(1);",
      "expected range, found [i32]",
    ),
    (
      "let a = [].step_by(1);",
      "cannot infer the element type of an empty list",
    ),
    ("[1].step_by(1).step_by(2.0);", "expected i32, found float"),
    (
      "let b: bytearray = b\"abc\".step_by(2);",
      "expected bytearray, found [i32]",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn invalid_format_options_fail_during_checking() {
  for (body, message) in [
    ("f\"{2:+c}\";", "character format does not support a sign"),
    ("f\"{1:,X}\";", "comma grouping requires decimal digits"),
    ("f\"{3:>s}\";", "integer format cannot use `s`"),
    ("f\"{2!r:x}\";", "text requires the `s` format"),
    ("f\"{\"hi\":^8d}\";", "text requires the `s` format"),
    ("f\"{\"hi\":+5}\";", "text does not support a sign"),
    ("f\"{1:{2}d}\";", "nested format fields are unsupported"),
    ("f\"{1:16777217}\";", "format width or precision exceeds"),
    (
      "f\"{\"abc\":.9999999999999999999999999999s}\";",
      "format width or precision exceeds",
    ),
    ("f\"{1:０１d}\";", "invalid format specification"),
    ("f\"{1:.d}\";", "format precision requires decimal digits"),
    ("f\"{1:##x}\";", "invalid format specification"),
    ("f\"{1:2\";", "unterminated format specification"),
    ("f\"{[1]:>5}\";", "use `!s` for display"),
    ("f\"{\"a\":=5s}\";", "text does not support a sign"),
    (
      "f\"{:d}\";",
      "expected an expression in an interpolation field",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn format_constants_validate_skipped_fields_and_bound_output() {
  for (source, expected) in [
    (
      "const S: str = f\"{-1:c}\";",
      "chr requires a Unicode scalar",
    ),
    (
      "const S: str = f\"{0xd800:c}\";",
      "chr requires a Unicode scalar",
    ),
    (
      "const S: str = f\"{1114112n:c}\";",
      "chr requires a Unicode scalar",
    ),
    (
      "const S: str = f\"{\"\":🌙^4194305}\";",
      "exceeds the resource limit",
    ),
    (
      "const S: str = f\"{1:016777216,d}\";",
      "exceeds the resource limit",
    ),
    (
      "const SKIP: bool = true || f\"{1:+c}\" == \"\";",
      "character format does not support a sign",
    ),
    (
      "const SKIP: bool = false && f\"{1:03s}\" == \"\";",
      "integer format cannot use `s`",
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
fn real_presentations_require_compatible_values_and_literal_options() {
  for (body, message) in [
    ("f\"{2.5:x}\";", "float requires a real number format"),
    ("f\"{2.5!r:.2f}\";", "text requires the `s` format"),
    ("f\"{2.5!s:%}\";", "text requires the `s` format"),
    ("f\"{1:z}\";", "`z` requires a real number"),
    ("f\"{1n:z#x}\";", "`z` requires a real number"),
    ("f\"{\"x\":z}\";", "`z` requires a real number"),
    ("f\"{1:.4}\";", "integer format does not allow a precision"),
    ("f\"{1.0:zz.2f}\";", "invalid format specification"),
    ("f\"{1.0:#z.2f}\";", "invalid format specification"),
    (
      "f\"{1.0:.16777217g}\";",
      "format width or precision exceeds",
    ),
    ("f\"{1.0:\\0}\";", "unknown format presentation"),
    ("f\"{false:.2f}\";", "use `!s` for display"),
    ("f\"{1.0:05.2%f}\";", "invalid format specification"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn constant_real_formats_bound_actual_output_and_check_skipped_syntax() {
  for (source, expected) in [
    (
      "const S: str = f\"{(1n << 1024):.3e}\";",
      "integer too large for float",
    ),
    (
      "const S: str = f\"{0.0:.16777215f}\";",
      "exceeds the resource limit",
    ),
    (
      "const S: str = f\"{-1.0:.16777214F}\";",
      "exceeds the resource limit",
    ),
    (
      "const S: str = f\"{1.0:.16777211e}\";",
      "exceeds the resource limit",
    ),
    (
      "const S: str = f\"{1.0:#.16777216g}\";",
      "exceeds the resource limit",
    ),
    (
      "const S: str = f\"{1.0:🌙^4194308.0%}\";",
      "exceeds the resource limit",
    ),
    (
      "const B: bool = true || f\"{42.0:z0x}\" == \"\";",
      "`z` requires a real number",
    ),
    (
      "const B: bool = false && f\"{1:z}\" == \"\";",
      "`z` requires a real number",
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
fn complex_numbers_reject_component_padding_and_incompatible_presentations() {
  for (body, message) in [
    ("f\"{1j:%}\";", "complex numbers require"),
    (
      "f\"{1j:05.2e}\";",
      "complex numbers do not support zero fill",
    ),
    (
      "f\"{1j:0<12.3}\";",
      "complex numbers do not support zero fill",
    ),
    (
      "f\"{1j:=12.2G}\";",
      "complex numbers do not support zero fill",
    ),
    ("f\"{1j:X}\";", "complex numbers require"),
    ("f\"{1j:s}\";", "complex numbers require"),
    ("f\"{1j!s:.2g}\";", "text requires the `s` format"),
    (
      "f\"{1j:🌙=14.4}\";",
      "complex numbers do not support zero fill",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn complex_constants_check_the_combined_field_size_and_skipped_options() {
  for (source, expected) in [
    (
      "const Z: str = f\"{2j:.8388606f}\";",
      "exceeds the resource limit",
    ),
    (
      "const Z: str = f\"{complex(-0.0, 1.0):.8388605f}\";",
      "exceeds the resource limit",
    ),
    (
      "const Z: str = f\"{1j:#.16777215}\";",
      "exceeds the resource limit",
    ),
    (
      "const Z: str = f\"{complex(1e101, 2):.8388601e}\";",
      "exceeds the resource limit",
    ),
    (
      "const Z: str = f\"{complex(-0.0, 1.0):z#.16777214}\";",
      "exceeds the resource limit",
    ),
    (
      "const Z: str = f\"{1j:🌙^4194308.0F}\";",
      "exceeds the resource limit",
    ),
    (
      "const SKIP: bool = true || f\"{2j:.2%}\" == \"\";",
      "complex numbers require",
    ),
    (
      "const SKIP: bool = false && f\"{1j:0^8}\" == \"\";",
      "complex numbers do not support zero fill",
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
fn indexed_writes_require_a_mutable_local_and_compatible_key_and_value() {
  for (body, message) in [
    ("let xs = [1]; xs[0] += 1;", "cannot assign to immutable"),
    ("let mut xs = [1]; xs[-1n] = 0;", "expected i32, found int"),
    ("let mut xs = [1]; xs[0] += 1n;", "expected i32, found int"),
    (
      "let mut xs = [1n]; xs[0] /= 1;",
      "expected int, found float",
    ),
    (
      "let mut xs = [1]; xs[0] += \"1\";",
      "invalid operands for Add",
    ),
    (
      "let mut xs = [[1]]; xs[0][0] = 2;",
      "indexed assignment requires a variable",
    ),
    (
      "let mut xs = [[1]]; xs[..][0] = [1];",
      "indexed assignment requires a variable",
    ),
    (
      "let mut xs = [1]; let read = () => { xs[0] += 3; };",
      "cannot assign to immutable",
    ),
    (
      "let mut d = {\"a\": 2}; d[true] = 1;",
      "expected str, found bool",
    ),
    (
      "let mut d = {\"a\": 2}; d[\"a\"] += 2.5;",
      "expected i32, found float",
    ),
    (
      "let mut d = {\"a\": 2}; d[\"a\"] = b\"x\";",
      "expected i32, found bytes",
    ),
    (
      "let d = {\"a\": 1}; d[\"a\"] = 2;",
      "cannot assign to immutable",
    ),
    (
      "let mut a = b\"foo\"; a[0] ^= 32;",
      "indexed assignment requires a bytearray",
    ),
    (
      "let mut a: bytearray = b\"a\"; a[0] += 2n;",
      "expected i32, found int",
    ),
    (
      "let mut v = memoryview(b\"foo\"); v[0] += 1;",
      "found memoryview",
    ),
    ("let mut text = \"hello\"; text[0] = \"A\";", "found str"),
    ("let mut a = range(3); a[0] = 3;", "found range"),
    ("[1, 2][1] = 0;", "indexed assignment requires a variable"),
    ("missing[0] = 3;", "unknown local"),
    ("[1].with_byte(0, 1);", "with_byte requires a bytearray"),
    ("let mut a = [1]; a[{ return; }] = missing;", "unknown name"),
    (
      "let mut a = [1]; a[{ return; }] = 3; println(2);",
      "unreachable statement",
    ),
    (
      "let mut d = {\"a\": 2}; d[\"a\"] += { return; }; println(2);",
      "unreachable statement",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn shift_and_power_assignments_reject_bad_operands_and_targets() {
  for (body, message) in [
    (
      "let mut d = {1: 4}; d[1] >>= 2n;",
      "expected i32, found int",
    ),
    (
      "let mut d = {1: 4n}; d[1n] >>= 2;",
      "expected i32, found int",
    ),
    ("let mut i = 3n; i **= 3.0;", "invalid operands for Pow"),
    ("let mut i = 3.0; i **= 3;", "invalid operands for Pow"),
    ("let mut i = true; i <<= 3;", "invalid operands for Shl"),
    ("let mut i = 1n; i >>= false;", "invalid operands for Shr"),
    (
      "let mut xs = [b\"a\"]; xs[0] <<= 2;",
      "invalid operands for Shl",
    ),
    (
      "let mut b = b\"x\"; b[0] <<= 2;",
      "indexed assignment requires a bytearray",
    ),
    ("let x = 1; x >>= 3;", "cannot assign to immutable"),
    ("let a = [2n]; a[0] **= 4;", "cannot assign to immutable"),
    ("missing **= 2;", "unknown local"),
    ("let mut x = 4; x << = 2;", "expected an expression"),
    ("let mut x = 4; x >> = 1;", "expected an expression"),
    ("let mut x = 4n; x ** = 3;", "expected an expression"),
    ("let mut x = 4; x >>\n= 1;", "expected an expression"),
    ("let mut x = 4; x >>= 1", "expected `;`"),
    ("let mut x = 4; println(x <<= 1);", "expected `,`"),
    ("let mut x = 4; let z = x >>= 1;", "expected `;`"),
    ("let mut x = 4; x >>= x <<= 2;", "expected `;`"),
    (
      "let mut x = 4; x + 1 <<= 2;",
      "assignment requires a variable",
    ),
    (
      "let mut x = [[1n]]; x[0][0] **= 2;",
      "indexed assignment requires a variable",
    ),
    ("let mut x = 4n; x **= ;", "expected an expression"),
    ("let mut x = 1; x<<==1;", "expected an expression"),
    ("let mut x = 1; x>>=>2;", "expected an expression"),
    (
      "let mut x = 4; x <<= { return; }; println(x);",
      "unreachable statement",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn shift_and_power_assignments_explain_wide_results() {
  for (body, hint) in [
    ("let mut small = 2; small **= 3;", "power always produces"),
    ("let mut small = 1; small <<= 2n;", "shift count"),
    ("let mut xs = [2]; xs[0] **= 0;", "power always produces"),
    (
      "let mut buf: bytearray = b\"x\"; buf[0] **= 1;",
      "power always produces",
    ),
    (
      "let mut buf: bytearray = b\"x\"; buf[0] >>= 1n;",
      "shift count",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, "expected i32, found int");
    assert!(err.help.is_some_and(|help| help.contains(hint)), "{body}");
  }
}

#[test]
fn a_deep_call_chain_uses_each_generic_argument_once_per_preview() {
  // Exhausting the preview budget would lose the type of the empty
  // list. This also exercises a real receiver at the end of the chain.
  let mut direct = "[7]".to_owned();
  for _ in 0..54 {
    direct = format!("keep({direct})");
  }
  let dots = ".keep()".repeat(26);
  // A repeated visit to a wide leaf exhausts the budget even if the
  // checker only makes one extra pass per call in the chain.
  let wide = "7,".repeat(400);
  // No overload below returns a possible owner of select. Revisiting
  // each ambiguous input would quickly lose the context for [1].
  let nested = format!("{}n{}", "measure(".repeat(40), ")".repeat(40));
  check(&format!(
    "
    struct Boxed {{ value: [i32] }}
    impl Boxed {{
      fn keep(self) -> [i32] {{ self.value }}
      fn measure(self) {{}}
      fn select(self) {{}}
      fn get(self) {{}}
    }}
    multi fn measure(n: i32) -> i32 {{ n }}
    multi fn measure(text: str) -> str {{ text }}
    fn select<T, U>(x: T, y: U) -> U {{ y }}
    fn keep<T>(v: T) -> T {{ v }}
    fn main() {{
      let a = [[], {direct}];
      let b = [[], Boxed {{ value: [8] }}{dots}];
      let c = [[], [({wide})]{dots}];
      let n = 3;
      let d: Option<int> = select({nested}, [1]).get(0);
      println(a, b, c.len(), d);
    }}
    "
  ));
}

#[test]
fn pipe_migration_points_to_the_operator() {
  for call in [
    "items |> sum",
    "items |> map(f) |> sum",
    "(items |> helper(2))",
  ] {
    let source = format!("fn main() {{ let items = [1, 2]; {call}; }}");
    let pkg = Package::single(&source);
    let err = pkg.check().unwrap_err();
    assert_eq!(&source[err.span.start..err.span.end], "|>");
    let rendered = pkg.render(&err);
    assert!(
      rendered.contains("value.f(args)") && rendered.contains("f(value, args)"),
      "{rendered}"
    );
  }
}

#[test]
fn a_method_on_another_type_keeps_context_for_a_generic_result() {
  check(
    r#"
    struct Other {}
    impl Other { fn read(self) -> str { "unused" } }

    fn read(n: int) -> int { n }
    fn empty<T>() -> T { loop {} }
    fn identity<T>(v: T) -> T { v }

    fn typed() -> int {
      read(empty()) + empty().read()
        + read(identity(empty())) + identity(empty()).read()
        + read(Option::None.unwrap_or_else(() => empty()))
    }
    "#,
  );
}

#[test]
fn prelude_constructors_keep_the_same_input_context_in_both_spellings() {
  for extra in [
    "",
    "struct Other {}
    impl Other {
      fn range(self) {}
      fn min(self) {}
      fn max(self) {}
      fn bytes(self) {}
      fn bytearray(self) {}
    }",
    "struct Fields { range: () => i32, bytes: () => i32, bytearray: () => i32 }",
  ] {
    let source = r#"
      fn unknown<T>() -> T { loop {} }
      fn test(flag: bool) {
        let a: range = range(unknown());
        let b: range = unknown().range();
        let c: range = range(unknown(), 2);
        let d: range = { unknown() }.range(2);
        let e: [bytes] = [bytes([]), [].bytes()];
        let f: [bytearray] = [bytearray([]), [].bytearray()];
        let g: range = range(if flag { unknown() } else { unknown() });
        let h: int = min(loop { break unknown(); }, 2);
        let i: int = (match flag { true => unknown(), false => unknown() }).max(3);
      }
    "#;
    check(&format!("{extra}\n{source}"));
  }
}

#[test]
fn slice_assignment_rejects_invalid_destinations_bounds_and_replacements() {
  for (body, message) in [
    ("let xs = [1]; xs[..] = [];", "cannot assign to immutable"),
    (
      "let mut raw = b\"x\"; raw[..] = b\"\";",
      "slice assignment requires a bytearray",
    ),
    ("let mut s = \"abc\"; s[..] = \"a\";", "found str"),
    (
      "let mut m = memoryview(b\"abc\"); m[..] = b\"a\";",
      "found memoryview",
    ),
    ("let mut r = range(3); r[..] = [1];", "found range"),
    ("let mut d = {1: 2}; d[..] = {};", "found dict"),
    (
      "let mut xs = [[1]]; xs[0][..] = [];",
      "slice assignment requires a variable",
    ),
    (
      "let mut xs = [1]; xs[..][..] = [];",
      "slice assignment requires a variable",
    ),
    ("[1][..] = [2];", "slice assignment requires a variable"),
    ("missing[1..2] = [];", "unknown local"),
    (
      "let mut xs = [1]; xs[..] += [1];",
      "slice assignment only supports",
    ),
    (
      "let mut xs = [1]; xs[0..1] **= 2;",
      "slice assignment only supports",
    ),
    (
      "let mut xs = [1]; xs[0n..] = [1];",
      "expected i32, found int",
    ),
    (
      "let mut xs = [1]; xs[..false] = [1];",
      "expected i32, found bool",
    ),
    (
      "let mut xs = [1]; xs[..] = [1n];",
      "expected i32, found int",
    ),
    ("let mut xs = [1]; xs[..] = 3;", "expected [i32], found i32"),
    (
      "let mut xs = [1]; xs[..] = b\"a\";",
      "expected [i32], found bytes",
    ),
    (
      "let mut a: bytearray = b\"\"; a[..] = [1];",
      "bytes, bytearray or memoryview",
    ),
    (
      "let mut a: bytearray = b\"\"; a[..] = \"x\";",
      "bytes, bytearray or memoryview",
    ),
    (
      "let mut xs = [1]; let f = () => { xs[..] = []; };",
      "cannot assign to immutable",
    ),
    (
      "let mut xs = [1]; xs[{ return; }..] = missing;",
      "unknown name",
    ),
    (
      "let mut xs = [1]; xs[..{ return; }] = []; println(1);",
      "unreachable statement",
    ),
    (
      "let mut xs = [1]; xs[..] = { return; }; println(1);",
      "unreachable statement",
    ),
    ("let mut xs = [1]; xs[..] = [1]", "expected `;`"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn slice_assignment_suggests_only_compatible_conversions() {
  for (expr, hint) in [
    ("[1]", Some("bytearray(values)")),
    ("[1n]", Some("bytearray(values)")),
    ("{1, 2}", Some("bytearray(values)")),
    ("range(3)", Some("bytearray(values)")),
    (r#""tea""#, Some("text.encode()")),
    ("false", None),
    ("[true]", None),
  ] {
    let source = format!(r#"fn main() {{ let mut a: bytearray = b""; a[..] = {expr}; }}"#);
    let err = Package::single(&source).check().unwrap_err();
    assert_eq!(&source[err.span.start..err.span.end], expr);
    match hint {
      Some(text) => assert!(err.help.unwrap().contains(text), "{expr}"),
      None => assert!(err.help.is_none(), "{expr}"),
    }
  }
}

#[test]
fn an_unrelated_method_preserves_only_the_needed_type_parameters() {
  let source = r#"
    fn fill(parts: [bytearray]) {}
    fn apply<T>(f: (T) => T) -> T { loop {} }
    fn second<T, U>(a: T, b: U) -> U { b }
    fn unknown<T>() -> T { loop {} }
    multi fn choose(n: i32) -> i32 { n }
    multi fn choose(s: str) -> str { s }
    fn use_context(flag: bool) {
      fill(apply(x => x));
      apply(x => []).fill();
      fill(apply(if flag { x => x } else { x => x }));
      second(choose(1), []).fill();
      fill(second(choose(1), unknown()));
      second([b"a" for _ in range(1)], unknown()).fill();
    }
  "#;
  for extra in ["", "struct Other {} impl Other { fn fill(self) {} }"] {
    check(&format!("{source}\n{extra}"));
    let bad = source.replace("fill(apply(x => x))", "fill(second(choose(1), [1]))");
    let err = Package::single(format!("{bad}\n{extra}"))
      .check()
      .unwrap_err();
    assert!(
      err.message.contains("expected bytearray, found i32"),
      "{err:?}"
    );
  }
}

#[test]
fn value_search_requires_comparable_elements_and_positional_bounds() {
  for (body, message) in [
    ("[1].count();", "expects 2 to 4 arguments"),
    ("[].index();", "expects 2 to 4 arguments"),
    ("count([1], 1, 0, 1, 2);", "expects 2 to 4 arguments"),
    (
      "[3].index(3, start: 0);",
      "named arguments require a declared function",
    ),
    (
      "range(3).count(1, false);",
      "expected i32 or None, found bool",
    ),
    ("[1].count(1, None, 9n);", "expected i32 or None, found int"),
    (r#"["bay"].count(4);"#, "str and i32"),
    ("range(4).index(true);", "cannot compare i32 and bool"),
    (
      "let v: str | bool = true; range(2).count(v);",
      "cannot compare i32 and",
    ),
    (
      "let xs: [[i32]] = []; xs.index([false]);",
      "expected i32, found bool",
    ),
    (
      "let f = (x: i32) => x; [f].count(f);",
      "invalid operands for Eq",
    ),
    (
      "let xs: [() => i32] = []; xs.index(() => 1);",
      "invalid operands for Eq",
    ),
    ("[].count([]);", "cannot infer the element type"),
    ("zip([], [true]).count((3, 4));", "expected bool, found i32"),
    ("let n: bool = [3].count(3);", "expected bool, found i32"),
    ("let n: int = range(3).index(0);", "expected int, found i32"),
    (
      "{1: 2}.count(1);",
      "requires a list, tuple, range, text or binary sequence",
    ),
    (
      "{1,}.index(1);",
      "requires a list, tuple, range, text or binary sequence",
    ),
    (
      "let count = 1; [1].count(1);",
      "cannot call a value of type i32",
    ),
    (
      "let index = 1; index(range(4), 2);",
      "cannot call a value of type i32",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn translation_checks_dictionary_types_binary_arguments_and_constants() {
  for (body, message) in [
    (
      r#"str::maketrans();"#,
      "expects a dictionary or two strings",
    ),
    (
      r#"str::maketrans("ab");"#,
      "expected dict<str, str>, found str",
    ),
    (
      r#"str::maketrans("", "").translate(None);"#,
      "requires text or a binary sequence",
    ),
    (r#"str::maketrans({"x": 1});"#, "expected str, found i32"),
    (r#"str::maketrans("a", b"b");"#, "expected str, found bytes"),
    (
      r#"str::maketrans("a", "b", b"x");"#,
      "expected str, found bytes",
    ),
    (
      r#"str::maketrans("a", "b", "", "");"#,
      "expects a dictionary or two strings",
    ),
    (r#"bytes::maketrans(b"x");"#, "expects two binary sequences"),
    (
      r#"bytearray::maketrans("a", "b");"#,
      "expected a binary sequence, found str",
    ),
    (
      r#"bytes::maketrans(b"x", None);"#,
      "expected a binary sequence, found None",
    ),
    (
      r#""a".maketrans("x", "y");"#,
      "no method or function in scope",
    ),
    (r#""a".translate({"x": "y"});"#, "expected i32, found str"),
    (r#""a".translate({97: 98});"#, "expected str, found i32"),
    (
      r#""ab".translate(None);"#,
      "expected dict<i32, str>, found None",
    ),
    (
      r#""abc".translate({97:"x"}, "c");"#,
      "expects one dictionary of type dict<i32, str>",
    ),
    (r#"b"".translate();"#, "expects 2 to 3 arguments"),
    (
      r#"b"".translate({97:"a"});"#,
      "expected a binary table or None",
    ),
    (
      r#"b"".translate("abc");"#,
      "expected a binary table or None, found str",
    ),
    (
      r#"b"".translate(None, None);"#,
      "expected a binary sequence, found None",
    ),
    (
      r#"b"x".translate(None, "");"#,
      "expected a binary sequence, found str",
    ),
    (
      r#"b"x".translate(None, b"a", b"z");"#,
      "expects 2 to 3 arguments",
    ),
    (
      r#"b"x".translate(table: None);"#,
      "named arguments require a declared function",
    ),
    (
      r#"bytes::maketrans(a: b"1", b: b"2");"#,
      "named arguments require a declared function",
    ),
    (
      r#"let n: bytearray = bytearray::maketrans(b"", b"");"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let n: bytes = bytearray().translate(None);"#,
      "expected bytes, found bytearray",
    ),
    (
      r#"let translate = 42; b"x".translate(None);"#,
      "cannot call a value of type i32",
    ),
    (
      r#"translate(1, None);"#,
      "requires text or a binary sequence, found i32",
    ),
  ] {
    assert_body_error(body, message);
  }
  for (source, message) in [
    (
      r#"const BAD: bytes = b"".translate(b"short");"#,
      "exactly 256 bytes in constant",
    ),
    (
      r#"const BAD: bytes = bytes::maketrans(b"", b"x");"#,
      "equal length in constant",
    ),
    (
      r#"const BAD: bytes = translate(b"x", 0);"#,
      "expected bytes or None",
    ),
    (
      r#"const BAD: bool = true || b"".translate(None, "x") == b"";"#,
      "expected bytes in constant, found str",
    ),
    (
      r#"const BAD: bytes = b"".translate(None); fn translate(v: bytes, n: NoneType) -> bytes {v}"#,
      "expected a scalar constant expression",
    ),
  ] {
    let err = Package::single(source).check().unwrap_err();
    assert!(err.message.contains(message), "{source}: {err:?}");
  }
}

#[test]
fn get_default_checks_stored_types_keys_indices_and_arity() {
  for (body, message) in [
    (r#"get();"#, "get expects 2 or 3 arguments"),
    (r#"get([1]);"#, "get expects 2 or 3 arguments"),
    (r#"[1].get();"#, "get expects 2 or 3 arguments"),
    (r#"[1].get(0, 2, 3);"#, "get expects 2 or 3 arguments"),
    (
      r#"get({"x": 1}, "y", 2, 3);"#,
      "get expects 2 or 3 arguments",
    ),
    (r#"{"x": 1}.get(0, 2);"#, "expected str, found i32"),
    (r#"{"x": 1}.get("x", "0");"#, "expected i32, found str"),
    (r#"{"a": true}.get("b", 1);"#, "expected bool, found i32"),
    (r#"{"ab": "c"}.get("a", None);"#, "expected str, found None"),
    (r#"[1].get(true, 2);"#, "expected i32, found bool"),
    (r#"[1].get(1, false);"#, "expected i32, found bool"),
    (r#"range(3).get(1, 2n);"#, "expected i32, found int"),
    (r#"b"goo".get(1, b"x");"#, "expected i32, found bytes"),
    (r#""abc".get(1, b"x");"#, "expected str, found bytes"),
    (
      r#"get([1], 1, fallback: 3);"#,
      "named arguments require a declared function",
    ),
    (r#"get::<i32>([1], 1, 2);"#, "does not take type arguments"),
    (
      r#"let get = 7; [1].get(0, 2);"#,
      "cannot call a value of type i32",
    ),
    (
      r#"let default: Option<bool> = [1].get(0, 2);"#,
      "expected bool | None, found i32",
    ),
    (
      r#"let d: dict<i32, i32> = {}; let v: Option<bool> = d.get(1, 2);"#,
      "expected bool | None, found i32",
    ),
    (
      r#"let x: i32 = {"x": 1}.get("x");"#,
      "expected i32, found i32 | None",
    ),
    (r#"dict().get([1], "x");"#, "not an orderable scalar key"),
    (
      r#"[].get(0, []);"#,
      "cannot infer the element type of an empty list",
    ),
    (
      r#"zip([1], [true]).get(0, (2, 1));"#,
      "expected bool, found i32",
    ),
    (r#"1.get(2, 3);"#, "expected a sequence, found i32"),
    (
      r#"let values: [i32] = [1]; let u: i32 | str = values.get(0, "x");"#,
      "expected i32, found str",
    ),
    (r#"{1, 2}.get(3, true);"#, "expected i32, found bool"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn from_keys_checks_owners_inputs_and_defaults() {
  for (body, message) in [
    ("dict::fromkeys();", "expects keys and an optional value"),
    (
      "dict::fromkeys(\"y\", 3, 4);",
      "expects keys and an optional value",
    ),
    (
      "dict::<str>::fromkeys([\"a\"]);",
      "`dict` expects 2 type arguments",
    ),
    (
      "dict::fromkeys::<str,i32>([\"a\"], 2);",
      "`fromkeys` does not take type arguments",
    ),
    (
      "dict::fromkeys;",
      "prelude function `dict::fromkeys` needs a callback type",
    ),
    ("fromkeys([1]);", "unknown function `fromkeys`"),
    (
      "{\"i\":3}.fromkeys([\"x\"]);",
      "no method or function in scope",
    ),
    (
      "dict::fromkeys(\"ab\", value: 3);",
      "named arguments require a declared function",
    ),
    (
      "dict::fromkeys([1j]);",
      "complex is not an orderable scalar key",
    ),
    (
      "dict::fromkeys([(1,2)]);",
      "(i32, i32) is not an orderable scalar key",
    ),
    (
      "dict::fromkeys(zip([1],[2]));",
      "(i32, i32) is not an orderable scalar key",
    ),
    ("dict::fromkeys(4);", "expected a sequence, found i32"),
    (
      "dict::<str,int>::fromkeys(range(2), 0);",
      "expected keys of type str, found i32",
    ),
    (
      "dict::<str,i32>::fromkeys(\"xs\");",
      "expected i32, found None",
    ),
    (
      "dict::<int,str>::fromkeys([0], 2);",
      "expected str, found i32",
    ),
    (
      "dict::<[i32],int>::fromkeys([], 0);",
      "[i32] is not an orderable scalar key",
    ),
    ("dict::fromkeys([], 4);", "cannot infer the element type"),
    (
      "let data = b\"ab\"; dict::<i32, bytearray>::fromkeys([0], data);",
      "expected bytearray, found bytes",
    ),
    (
      "let keys = [1]; dict::<int, int>::fromkeys(keys, 0);",
      "expected [int], found [i32]",
    ),
    (
      "let d: dict<str, str> = dict::fromkeys(\"x\");",
      "expected str, found None",
    ),
    (
      "let d: dict<int, int> = dict::fromkeys(\"x\", 0);",
      "expected keys of type int, found str",
    ),
  ] {
    assert_body_error(body, message);
  }
  for (source, message) in [
    (
      "type Mirror<K> = dict<K, K>; fn f() { Mirror::fromkeys([1], \"x\"); }",
      "expected i32, found str",
    ),
    (
      "type Index<V> = dict<str, V>; fn f() { Index::<i32, str>::fromkeys(\"e\", 1); }",
      "expects 1 type argument",
    ),
    (
      "fn make<T>(xs: [T]) { dict::fromkeys(xs); } fn g() { make([[1]]); }",
      "is not an orderable scalar key",
    ),
    (
      "const SIZE: i32 = dict::fromkeys([1], 2);",
      "constant expression",
    ),
  ] {
    let pkg = Package::single(source);
    let error = pkg.check().unwrap_err();
    assert!(error.message.contains(message), "{}", pkg.render(&error));
  }
}

#[test]
fn dictionary_projections_require_unambiguous_compatible_types() {
  for (body, message) in [
    (
      "let xs: [i32] = dict().values();",
      "cannot infer the type of empty dict()",
    ),
    (
      "let xs: [str] = keys(dict());",
      "cannot infer the type of empty dict()",
    ),
    (
      "let xs: [(str, i32)] | [(int, i32)] = dict().items();",
      "cannot infer the type of empty dict()",
    ),
    (
      "let xs: [int] = {\"a\": 2}.values();",
      "expected [int], found [i32]",
    ),
    (
      "let xs: [bytearray] = {1: b\"ok\"}.values();",
      "expected [bytearray], found [bytes]",
    ),
    (
      "let d: dict<int, str> = {1: \"ok\"}; let xs: [(i32, str)] = d.items();",
      "expected [(i32, str)], found [(int, str)]",
    ),
    (
      "let xs: [str] = dict::fromkeys([], []).keys();",
      "cannot infer the element type of an empty list",
    ),
    (
      "let xs: [([int], i32)] = dict().items();",
      "[int] is not an orderable scalar key",
    ),
    (
      "let xs: [bytearray] = dict::fromkeys([], 0).keys();",
      "bytearray is not an orderable scalar key",
    ),
    (
      "dict().items(s: 1);",
      "named arguments require a declared function",
    ),
    (
      "dict().items::<i32>();",
      "`items` does not take type arguments",
    ),
    ("keys();", "expected 1 argument, found 0"),
    ("{1: 2}.values(3);", "expected 1 argument, found 2"),
    ("[1].keys();", "cannot call `keys` on [i32]"),
    ("items((1, 2));", "cannot call `items` on (i32, i32)"),
    (
      "let keys = 4; {1: 2}.keys();",
      "cannot call a value of type i32",
    ),
    (
      "let values = (n: i32) => n * 2; {\"a\": 1}.values();",
      "expected i32, found dict<str, i32>",
    ),
    (
      "let xs: [(int, int)] = dict::<i32, i32>().items();",
      "expected [(int, int)], found [(i32, i32)]",
    ),
    (
      "let item: int = {\"a\": 1}.values()[0];",
      "expected int, found i32",
    ),
    (
      "let xs: [(str, i32, bool)] = dict().items();",
      "cannot infer the type of empty dict()",
    ),
  ] {
    assert_body_error(body, message);
  }
  // The list key rules eliminate one union member.
  check("fn f() -> [(str, i32)] | [([int], i32)] { dict().items() }");
}

#[test]
fn dictionary_projections_materialize_only_the_requested_lists() {
  use goolang::ir::{Inst, Op};

  fn inspect(code: &[Inst], snapshots: &mut usize, lists: &mut usize) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::Entries(..)) => *snapshots += 1,
        Inst::Set(_, Op::ListWithCapacity(_)) => *lists += 1,
        Inst::If(_, yes, no) => {
          inspect(yes, snapshots, lists);
          inspect(no, snapshots, lists);
        }
        Inst::Loop(body) => inspect(body, snapshots, lists),
        _ => (),
      }
    }
  }

  let program = check(include_str!("fixtures/dictionary_projections.goo"));
  for (name, entries, columns) in [
    ("entry_length", 0, 0),
    ("key_length", 0, 0),
    ("value_length", 0, 0),
    ("slice_length", 0, 0),
    ("first_two", 1, 0),
    ("key_at", 1, 0),
    ("sample", 1, 0),
    ("retain", 1, 0),
    ("total", 1, 0),
    ("scan", 1, 0),
    ("tagged", 1, 0),
    ("recorded", 1, 0),
    ("together", 1, 0),
    ("select", 1, 1),
    ("pair", 2, 1),
    ("save", 2, 2),
  ] {
    let f = program.functions.iter().find(|f| f.name == name).unwrap();
    let (mut snapshots, mut lists) = (0, 0);
    inspect(&f.body, &mut snapshots, &mut lists);
    assert_eq!((snapshots, lists), (entries, columns), "{name}");
  }
}

#[test]
fn set_relations_check_one_iterable_with_the_same_key_type() {
  for (body, message) in [
    (
      "[1].issubset([2]);",
      "`issubset` requires a set or frozenset, found [i32]",
    ),
    (
      "isdisjoint(\"x\", \"x\");",
      "`isdisjoint` requires a set or frozenset, found str",
    ),
    (
      "{1: true}.issuperset([1]);",
      "`issuperset` requires a set or frozenset, found dict",
    ),
    (
      "set().issubset([[1]]);",
      "[i32] is not an orderable scalar key",
    ),
    (
      "set().issubset(zip(\"a\", [2]));",
      "(str, i32) is not an orderable scalar key",
    ),
    (
      "set().issuperset([1j]);",
      "complex is not an orderable scalar key",
    ),
    (
      "set().issubset(set());",
      "cannot infer the type of empty set()",
    ),
    (
      "set::<str>().isdisjoint(range(2));",
      "`isdisjoint` expected elements of type str, found i32",
    ),
    ("issubset();", "expected 2 arguments, found 0"),
    ("set().issuperset();", "expected 2 arguments, found 1"),
    (
      "isdisjoint({1,}, [1], [2]);",
      "expected 2 arguments, found 3",
    ),
    ("{1,}.issubset(4);", "expected an iterable, found i32"),
    (
      "{1,}.isdisjoint::<i32>([1]);",
      "`isdisjoint` does not take type arguments",
    ),
    (
      "{1,}.issubset(items: [1]);",
      "named arguments require a declared function",
    ),
    ("{1,}.issuperset([\"1\"]);", "expected i32, found str"),
    (
      "{1,}.isdisjoint(\"1\");",
      "`isdisjoint` expected elements of type i32, found str",
    ),
    ("{1,} <= [1];", "invalid operands for Le"),
    (
      "{1,}.isdisjoint(dict::<str, i32>());",
      "expected dict<i32, i32>, found dict<str, i32>",
    ),
    (
      "{1n,}.issubset(b\"12\");",
      "`issubset` expected elements of type int, found i32",
    ),
    (
      "set().issuperset([]);",
      "cannot infer the element type of an empty list",
    ),
    ("{1,}.issuperset([1n]);", "expected i32, found int"),
    (
      "{1n,}.issubset(list::<i32>());",
      "`issubset` expected elements of type int, found i32",
    ),
    (
      "let isdisjoint = 1; set::<str>().isdisjoint([]);",
      "cannot call a value of type i32",
    ),
    (
      "let xs = [1]; set::<int>().issubset(xs);",
      "expected [int], found [i32]",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn set_relations_query_distinct_inputs_without_collecting_them() {
  use goolang::ir::{Inst, Op};

  fn direct(code: &[Inst]) -> bool {
    code.iter().all(|inst| match inst {
      Inst::Set(_, Op::ListWithCapacity(_) | Op::GrowList(..)) | Inst::Push(..) => false,
      Inst::Set(_, Op::Keyed(_, goo_runtime::Access::Collect, ..)) => false,
      Inst::If(_, yes, no) => direct(yes) && direct(no),
      Inst::Loop(body) => direct(body),
      _ => true,
    })
  }

  let program = check(include_str!("fixtures/set_relations.goo"));
  for name in ["sets", "mapping", "wide", "sample"] {
    let f = program.functions.iter().find(|f| f.name == name).unwrap();
    assert!(direct(&f.body), "{name}");
  }
}

#[test]
fn keyed_operators_require_compatible_keys_values_and_unambiguous_context() {
  for (body, expected) in [
    (
      r#"let x = set() | set();"#,
      "cannot infer the type of empty set()",
    ),
    (
      r#"let x: set<int> | set<str> = set() ^ frozenset();"#,
      "cannot infer the type of empty set()",
    ),
    (
      r#"let x = {} | dict();"#,
      "cannot infer the type of empty dict()",
    ),
    (
      r#"let x: dict<int,str> | dict<str,int> = dict() | {};"#,
      "cannot infer the type of empty dict()",
    ),
    (
      r#"let x: dict<str,int> = {} | {1: 2};"#,
      "expected str, found i32",
    ),
    (
      r#"let x: set<int> = {1,} | {"str",};"#,
      "invalid operands for BitOr: set<int> and set<str>",
    ),
    (
      r#"let s: set<int> = {1,}; let a = {2,}; let b = s | a;"#,
      "invalid operands for BitOr: set<int> and set<i32>",
    ),
    (
      r#"let mut s: set<int> = {1,}; let a = frozenset([2]); s &= a;"#,
      "invalid operands for BitAnd: set<int> and frozenset<i32>",
    ),
    (
      r#"let mut d: dict<str,bytearray> = {}; let v = {"x": b"goo"}; d |= v;"#,
      "expected dict<str, bytearray>, found dict<str, bytes>",
    ),
    (
      r#"let ds:dict<int,[str]>={}; let d = {1:["x"]}; let x = d == ds;"#,
      "invalid operands for Eq: dict<i32, [str]> and dict<int, [str]>",
    ),
    (r#"let a = {true,} - {1,};"#, "invalid operands"),
    (r#"let x = {1: 2} <= {1: 2};"#, "invalid operands"),
    (r#"let x = {1: 2} | set([1]);"#, "invalid operands"),
    (r#"let x: set<int> = {} | {1,};"#, "invalid operands"),
    (
      r#"let ids: frozenset<int> = {1,}; let t = {2,} | ids; let u: frozenset<int> = t;"#,
      "expected frozenset<int>, found set<int>",
    ),
    (
      r#"let x: frozenset<int> = set([1]) | frozenset([2]);"#,
      "expected frozenset<int>, found set",
    ),
    (
      r#"let ds: dict<str,(i32)=>int> = {}; let x = {"a": n => "a"} | ds;"#,
      "expected int, found str",
    ),
    (
      r#"let d:set<int> = set(); let a = d == set::<i32>();"#,
      "invalid operands for Eq: set<int> and set<i32>",
    ),
    (
      r#"let d:set<int> = set(); let e = {2,}; let a = d < e;"#,
      "invalid operands",
    ),
    (r#"let x = {[1],} | set();"#, "orderable scalar key"),
  ] {
    assert_body_error(body, expected);
  }
}

#[test]
fn unrelated_methods_do_not_change_errors_in_a_collection_argument() {
  let mut pkg = Package::single(
    r#"
    fn accept(xs: set<str>) {}
    fn main() {
      accept({ set([1]) | {"x",} });
    }
    "#,
  );
  let error = pkg.check().unwrap_err();
  assert!(error.message.contains("expected str, found i32"));
  pkg.sources.push(Source {
    path: "unrelated.goo".into(),
    text: "struct Test {} impl Test { fn accept(self) {} fn set(self) {} }".into(),
  });
  let other = pkg.check().unwrap_err();
  assert_eq!(error.message, other.message);
  assert_eq!(error.span, other.span);
}

#[test]
fn binary_operators_require_a_buffer_prefix_and_preserve_stored_kinds() {
  for (body, message) in [
    (
      r#"let mut x = b"a" + b"b"; x[0] = 65;"#,
      "indexed assignment requires a bytearray, found bytes",
    ),
    (
      r#"let mut x = b"a"; x += b"b".memoryview(); x[0] = 65;"#,
      "indexed assignment requires a bytearray, found bytes",
    ),
    (
      r#"let x = b"a".memoryview() + b"b";"#,
      "invalid operands for Add: memoryview and bytes",
    ),
    (
      r#"let v = b"a".memoryview(); let x = v + v;"#,
      "invalid operands for Add: memoryview and memoryview",
    ),
    (
      r#"let mut v = b"".memoryview(); v += b"b";"#,
      "invalid operands for Add: memoryview and bytes",
    ),
    (
      r#"let x = "a" + memoryview(b"b");"#,
      "invalid operands for Add: str and memoryview",
    ),
    (
      r#"let x: bytearray = b"z" + [0];"#,
      "invalid operands for Add: bytearray and [i32]",
    ),
    (
      r#"let s: bytearray = b"x"; let x: bytes = s + b"b";"#,
      "expected bytes, found bytearray",
    ),
    (
      r#"let s = b"x"; let x: bytearray = s + b"b";"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let s = b"x"; let x: bytearray = s + s.memoryview();"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let s = b"x"; let x: bytearray = 3 * s;"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let s = b"x"; let x: bytearray = s * 3n;"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: bytearray = 3 * b"-".memoryview();"#,
      "expected bytearray, found bytes",
    ),
    (r#"let x: bytearray = true * b"!";"#, "invalid operands"),
    (
      r#"let mut x: bytearray = b"a"; x += "b";"#,
      "invalid operands",
    ),
    (
      r#"let mut a: [bytes] = []; a[0] += [3];"#,
      "invalid operands",
    ),
  ] {
    assert_body_error(body, message);
  }
  let pkg = Package::single(r#"fn main() { let x = memoryview(b"a") + b"b"; }"#);
  let error = pkg.render(&pkg.check().unwrap_err());
  assert!(error.contains("view.tobytes()") && error.contains("bytearray(view)"));
}

#[test]
fn binary_operators_keep_diagnostics_when_a_sibling_adds_a_method() {
  let mut pkg = Package::single(
    r#"
    fn read(buf: bytearray) {}
    fn main() { ({ b"tag" + [1] }).read(); }
    "#,
  );
  let error = pkg.check().unwrap_err();
  assert!(error.message.contains("bytearray and [i32]"));
  pkg.sources.push(Source {
    path: "hidden.goo".into(),
    text: "struct Other {} impl Other { fn read(self) {} }".into(),
  });
  let other = pkg.check().unwrap_err();
  assert_eq!(other.message, error.message);
  assert_eq!(other.span, error.span);
}

#[test]
fn nominal_union_tags_do_not_make_namesakes_interchangeable() {
  for (decl, expr, expected) in [
    (
      "struct Alpha { n: i32 }",
      "other::Alpha { n: 1 }",
      "other::Alpha",
    ),
    (
      "enum Alpha { Id(i32) }",
      "other::Alpha::Id(1)",
      "other::Alpha",
    ),
  ] {
    let mut pkg = Package::single(format!(
      r#"
      {decl}
      struct Beta {{ n: i32 }}
      fn main() {{ let value: Alpha | Beta = {expr}; }}
      "#
    ));
    pkg.sources.push(Source {
      path: "other.goo".into(),
      text: decl.into(),
    });
    for _ in 0..2 {
      let error = pkg.check().unwrap_err();
      assert!(error.message.contains("main::Alpha"), "{error:?}");
      assert!(error.message.contains(expected), "{error:?}");
      pkg.sources.reverse();
    }
  }
}

#[test]
fn append_context_preserves_stored_values_arity_and_type_errors() {
  for (body, expected) in [
    ("append();", "expected 2 arguments, found 0"),
    ("[1].append(2, 3);", "expected 2 arguments, found 3"),
    (r#"with_byte(b"x", 0);"#, "expected 3 arguments, found 2"),
    (
      "1.append(1);",
      "append requires a list or bytearray, found i32",
    ),
    (
      r#"let raw = b"g"; raw.append(33);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let raw = b"g"; with_byte(raw, 0, 71);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x = b"x"; (x + b"y").append(1);"#,
      "expected bytearray, found bytes",
    ),
    (r#"b"x".memoryview().append(2);"#, "found memoryview"),
    (
      r#"b"g".append(false);"#,
      "expected i32 or int for a byte, found bool",
    ),
    (r#"b"g".with_byte("a", 127);"#, "expected i32, found str"),
    ("[1].append(false);", "expected i32, found bool"),
    (
      "let xs = [1]; let ys: [int] = xs.append(2);",
      "expected [int], found [i32]",
    ),
    ("[].append([]);", "cannot infer the element type"),
    ("[].append(1).append(2n);", "expected i32, found int"),
    ("let x: [int] | [str] = [].append(1);", "found [i32]"),
    ("append::<i32>([], 2);", "does not take type arguments"),
    (
      "[].append(value: 1);",
      "named arguments require a declared function",
    ),
    (
      r#"let append = false; b"x".append(1);"#,
      "cannot call a value of type bool",
    ),
    (
      "append({ return; }, 2); println(3);",
      "unreachable statement",
    ),
  ] {
    assert_body_error(body, expected);
  }
}

#[test]
fn extend_checks_receiver_item_type_arity_and_lexical_bindings() {
  for (body, expected) in [
    ("extend();", "expected 2 arguments, found 0"),
    ("[1].extend();", "expected 2 arguments, found 1"),
    ("[].extend([1], [2]);", "expected 2 arguments, found 3"),
    (
      "1.extend([1]);",
      "extend requires a list or bytearray, found i32",
    ),
    (
      r#"let x = b"go"; x.extend([111]);"#,
      "expected bytearray, found bytes",
    ),
    (r#"memoryview(b"go").extend(b"o");"#, "found memoryview"),
    ("[1].extend(3);", "expected an iterable, found i32"),
    (
      "let src = (1, true); [1].extend(src);",
      "tuple fields must have the same type",
    ),
    (
      "let ns: [int] = [1]; ns.extend(range(2));",
      "extend expects elements of type int, found i32",
    ),
    ("[].extend([]);", "cannot infer the element type"),
    (
      r#"b"a".extend("text");"#,
      "requires i32 or int elements, found str",
    ),
    (
      r#"b"a".extend([false]);"#,
      "requires i32 or int elements, found bool",
    ),
    (r#"b"x".extend([b"y".memoryview()]);"#, "found memoryview"),
    (r#"[1].extend({"name": 3});"#, "expected i32, found str"),
    ("[[1]].extend([1]);", "expected [i32], found i32"),
    (
      "let xs = [1, 2]; let ys: [int] = [].extend(xs);",
      "expected [int], found [i32]",
    ),
    ("extend::<int>([], [1]);", "does not take type arguments"),
    (
      "[].extend(values: [1]);",
      "named arguments require a declared function",
    ),
    (
      "let extend = false; [1].extend([2]);",
      "cannot call a value of type bool",
    ),
    (
      "[1].extend({ return; }); println(2);",
      "unreachable statement",
    ),
    ("extend({ return; }, missing);", "unknown name"),
  ] {
    assert_body_error(body, expected);
  }
}

fn assert_sequence_ops(source: &str, expected: &[(&str, &[&'static str])]) {
  use goolang::ir::{Inst, Op};

  fn inspect(code: &[Inst], ops: &mut Vec<&'static str>) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::ListWithCapacity(_)) => ops.push("list"),
        Inst::Set(_, Op::TupleIndex(..)) => ops.push("tuple field"),
        Inst::Set(_, Op::ListWithPrefix(..)) => ops.push("copy list"),
        Inst::Set(_, Op::ArrayWithPrefix(..)) => ops.push("copy array"),
        Inst::Set(_, Op::ConcatView(..)) => ops.push("view"),
        Inst::Set(_, Op::GrowList(..)) => ops.push("grow"),
        Inst::Set(_, Op::BytesFromList(_)) => ops.push("bytes from list"),
        Inst::Set(_, Op::ArrayFromList(_)) => ops.push("array from list"),
        Inst::Set(_, Op::FinishBytes(_)) => ops.push("finish"),
        Inst::Set(_, Op::FinishText(_)) => ops.push("finish text"),
        Inst::Set(_, Op::JoinScalars { .. }) => ops.push("characters"),
        Inst::PushBuffer(..) => ops.push("chunk"),
        Inst::Trap("range contains values outside the byte range") => ops.push("limit"),
        Inst::PushByte(..) => ops.push("byte"),
        Inst::Push(..) => ops.push("item"),
        Inst::If(_, yes, no) => {
          inspect(yes, ops);
          inspect(no, ops);
        }
        Inst::Loop(body) => {
          ops.push("loop");
          inspect(body, ops);
        }
        _ => (),
      }
    }
  }

  let program = check(source);
  for &(name, expected) in expected {
    let f = program.functions.iter().find(|f| f.name == name).unwrap();
    let mut ops = Vec::new();
    inspect(&f.body, &mut ops);
    assert_eq!(ops, expected, "{name}");
  }
}

#[test]
fn extend_allocates_the_result_once_and_uses_direct_row_inputs() {
  assert_sequence_ops(
    include_str!("fixtures/extend.goo"),
    &[
      ("steps", &["copy list", "loop", "item"]),
      ("letters", &["copy list", "loop", "item"]),
      ("points", &["copy list", "loop", "item"]),
      ("take_both", &["list", "loop", "item", "loop", "item"]),
      ("bytes_in", &["copy array", "loop", "byte"]),
      ("wide_in", &["copy array", "loop", "byte"]),
      ("view_in", &["view"]),
      ("byte_out", &["copy list", "loop", "item"]),
      ("add_item", &["copy list", "item"]),
      ("add_byte", &["copy array", "byte"]),
    ],
  );
}

#[test]
fn checked_octets_accept_both_widths_only_at_byte_values() {
  for (body, message) in [
    (
      r#"b"a".with_byte(0, "b");"#,
      "expected i32 or int for a byte",
    ),
    (
      r#"let mut data: bytearray = b"a"; data[0] = 3.5;"#,
      "found float",
    ),
    (
      r#"let n: int | i32 = 2; b"a".append(n);"#,
      "found i32 | int",
    ),
    (r#"b"a".with_byte(0n, 66n);"#, "expected i32, found int"),
    (
      r#"let mut a: bytearray = b"a"; a[0] += 1n;"#,
      "expected i32, found int",
    ),
    ("[1].append(2n);", "expected i32, found int"),
    (
      r#"let x = b"g"; x.append(1n);"#,
      "expected bytearray, found bytes",
    ),
    ("dict().bytes();", "cannot infer the type of empty dict()"),
    ("bytes(range(3).enumerate());", "found (i32, i32)"),
    (
      "bytearray({1: false}.values());",
      "bytearray requires integer elements, found bool",
    ),
    (
      "int::from_bytes({true: 1});",
      "int::from_bytes requires integer elements, found bool",
    ),
    ("bytes(1, 2);", "bytes takes zero or one argument"),
    (
      "bytes(data: []);",
      "named arguments require a declared function",
    ),
    (
      "let bytes = (xs: [bool]) => xs.len(); [1n].bytes();",
      "expected bool, found int",
    ),
  ] {
    assert_body_error(body, message);
  }

  for (expr, hint) in [
    (r#"bytearray("abc")"#, "text.encode()"),
    (r#"bytes({"n": 65})"#, "data.values()"),
    (r#"int::from_bytes({"n": 65})"#, "data.values()"),
  ] {
    let pkg = Package::single(format!("fn main() {{ {expr}; }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.help.as_deref().is_some_and(|s| s.contains(hint)),
      "{err:?}"
    );
  }
}

#[test]
fn checked_octets_reject_impossible_ranges_before_collecting_rows() {
  assert_sequence_ops(
    include_str!("fixtures/checked_octets.goo"),
    &[
      ("pack", &["bytes from list"]),
      ("edit", &["array from list"]),
      ("wide", &["copy array", "loop", "byte", "finish"]),
      ("swap", &["copy array", "loop", "byte"]),
      (
        "compact",
        &["limit", "copy array", "loop", "byte", "finish"],
      ),
      ("end", &["limit", "copy array", "loop", "byte"]),
      ("window", &["copy array", "loop", "byte"]),
      ("labels", &["copy array", "loop", "byte", "finish"]),
      ("signs", &["copy array", "loop", "byte"]),
      ("row", &["copy array", "loop", "byte"]),
    ],
  );
}

#[test]
fn argument_context_requires_evidence_for_one_signature_and_respects_existing_types() {
  let functions = r#"
    fn merge<T>(left: [T], right: [T]) -> [T] { left + right }
    fn choose<T>(a: Option<T>, b: T) -> T { a.unwrap_or(b) }
    fn blank<T>() -> T { loop {} }
    fn pair<T>(x: T, y: T) -> (T, T) { (x, y) }
    fn skipped<T>(x: Option<T>, items: [T] = []) -> [T] { items }
    fn invoke<T, U>(f: (T) => U, x: T) -> U { f(x) }
    fn prefer<T>(f: (T) => T, x: T) -> T { f(x) }
    multi fn pick(x: i32) -> int { int(x) }
    multi fn pick(x: bool) -> str { "ok" }
    multi fn join(x: [i32], y: [i32]) -> [i32] { x + y }
    multi fn join(x: [str], y: [str]) -> [str] { x + y }
  "#;
  for (body, message) in [
    ("merge([], []);", "cannot infer the element type"),
    ("[].join([1]);", "cannot infer the element type"),
    (
      "choose(Option::None, blank());",
      "cannot infer all type arguments of `blank`",
    ),
    ("choose(Option::None, pick(1.0));", "no matching overload"),
    (
      "skipped(Option::None);",
      "cannot infer the type of omitted argument `items` for `skipped`",
    ),
    ("pair(1, 2n);", "expected i32, found int"),
    ("pair((1, []), (2n, [5]));", "expected i32, found int"),
    (
      r#"let b: bytearray = b"go"; pair(b"goo", b);"#,
      "expected bytes, found bytearray",
    ),
    ("merge::<str>([], [4]);", "expected str, found i32"),
    (
      "merge(left: [], r: [1]);",
      "unknown argument `r` for `merge`",
    ),
    ("prefer(x => 4, blank());", "cannot infer the type of `x`"),
    (
      "let f = x => x + 1; invoke(f, 3);",
      "cannot infer the type of `x`",
    ),
    ("invoke((x: str) => x.len(), 4);", "expected str, found i32"),
    ("invoke(x => x + 1, true);", "invalid operands for Add"),
    (
      "let v: i32 | str = 1; invoke(n => v + 1, { if v is str { return; } v });",
      "invalid operands for Add: i32 | str and i32",
    ),
  ] {
    let pkg = Package::single(format!("{functions} fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}\n{}",
      pkg.render(&err)
    );
  }
  check(&format!(
    "{functions} fn main() {{
      let x: [int] = merge([], []);
      let s: Option<int> = Option::None;
      choose(s, pick(1));
      let v = pick(1);
      choose(Option::None, v);
      merge::<str>([], []);
    }}"
  ));
}

#[test]
fn argument_context_stops_at_the_preview_limit_and_accepts_explicit_types() {
  let options = format!("{}Option::Some(3)", "Option::None, ".repeat(12000));
  let source = |types: &str| {
    format!(
      "fn join<T>(a: [T], b: [T]) -> [T] {{ a + b }}
      fn main() {{ let xs = [].join{types}([{options}]); }}"
    )
  };
  let pkg = Package::single(source(""));
  let err = pkg.check().unwrap_err();
  assert!(
    err.message.contains("cannot infer the element type"),
    "{err}"
  );
  check(&source("::<Option<i32>>"));
  let mut expression = "1".to_owned();
  for _ in 0..42 {
    expression = format!("apply(n => n + 1, {expression})");
  }
  check(&format!(
    "fn apply<T, U>(f: (T) => U, x: T) -> U {{ f(x) }}
    fn main() {{ let answer = {expression}; }}"
  ));
}

#[test]
fn join_supplies_a_list_only_to_inputs_that_can_take_the_context() {
  check(
    r#"
    fn value<T>() -> T { loop {} }
    fn fallback<T>(x: T = value::<T>()) -> T { x }
    fn same<T>(x: T) -> T { x }
    fn produce<T>(f: () => T) -> T { f() }
    multi fn read(code: i32) -> str { "ok" }
    multi fn read(code: bool) -> dict<str, i32> { {"tea": 1} }
    multi fn part(code: i32) -> bytes { b"a" }
    multi fn part(code: bool) -> bytearray { b"b" }
    fn main() {
      let sep = ":";
      sep.join(value());
      join(sep, fallback());
      sep.join(same(value()));
      sep.join(produce(() => value()));
      sep.join({ let n = 1; value() });
      sep.join(if true { value() } else { value() });
      sep.join(Option::None.unwrap_or(value()));
      sep.join(same(read(2)));
      sep.join(same(read(true)));

      let first: bytearray = b"a";
      b"".join([first, same(if true { value() } else { part(true) })]);
      b"".join([first, produce(() => if true { b"x" } else { part(true) })]);
      b"".join([first, match false { true => b"x", false => first, }]);
      b"".join([first, loop { if true { break b"x"; } break part(true); }]);
      b"".join([first, { let x = b"b"; x }, part(5), same(part(false))]);
    }
    "#,
  );
}

#[test]
fn join_checks_rows_empty_windows_and_stored_separator_types() {
  for (body, message) in [
    (r#"join()"#, "expects 2 arguments"),
    (r#"join("x");"#, "expects 2 arguments"),
    (r#""x".join("a", "b");"#, "expects 2 arguments"),
    (
      r#""".join(("a", 2));"#,
      "tuple fields must have the same type",
    ),
    (r#""".join({1: "x"});"#, "expects str items, found i32"),
    (
      r#""".join({"x": 1}.values().take(0));"#,
      "expects str items, found i32",
    ),
    (r#"b"".join(range(0));"#, "memoryview items, found i32"),
    (r#"join(b"", b"hi");"#, "memoryview items, found i32"),
    (
      r#"let a: [bytes | str | memoryview] = []; b"".join(a);"#,
      "memoryview items, found str | bytes | memoryview",
    ),
    (
      r#"let sep = b""; let b: bytearray = join(sep, []);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let b: bytearray = b"".memoryview().join([]);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let a = bytearray(b"a"); let parts = [b"b", a];"#,
      "expected bytes, found bytearray",
    ),
    (
      r#"let join = 42; "".join("a");"#,
      "cannot call a value of type i32",
    ),
    (
      r#"let join = 42; join("", "a");"#,
      "cannot call a value of type i32",
    ),
    (
      r#""a".join({ return; }); println(1);"#,
      "unreachable statement",
    ),
    (
      r#"join({ return; }, ["a", "b"]); println(1);"#,
      "unreachable statement",
    ),
    (
      r#""x".join(["a", { return; }, "z"]); println(1);"#,
      "unreachable statement",
    ),
    (
      r#"b"x".join([{ return; }]); println(1);"#,
      "unreachable statement",
    ),
    (r#""x".join([{ return; }, missing]);"#, "unknown name"),
    ("join({ return; }, missing);", "unknown name"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn join_uses_saved_rows_and_private_buffers_for_chunks_and_windows() {
  let text = &[
    "loop",
    "copy array",
    "loop",
    "chunk",
    "chunk",
    "finish text",
  ];
  let union = &["loop", "copy array", "loop", "chunk", "chunk", "chunk"];
  assert_sequence_ops(
    include_str!("fixtures/join.goo"),
    &[
      ("chars", &["characters"]),
      ("plain", &["loop"]),
      ("stripe", text),
      ("from_keys", text),
      ("from_values", text),
      ("mixed", union),
      (
        "window",
        &[
          "loop",
          "copy array",
          "loop",
          "chunk",
          "chunk",
          "chunk",
          "finish",
        ],
      ),
      (
        "views",
        &["loop", "copy array", "loop", "chunk", "chunk", "finish"],
      ),
    ],
  );
}

#[test]
fn binary_context_preserves_stored_inputs_and_other_result_types() {
  for body in [
    r#"let raw = b"goo"; let tag: bytearray = raw.upper();"#,
    r#"let raw = b"goo"; let tag: bytearray = raw[..];"#,
    r#"let raw = b"id=7"; let f: bytearray = raw.partition(b"=").2;"#,
    r#"let raw = b"id=7"; let f: bytearray = raw.split(b"=")[1];"#,
    r#"let fields = b"go!".split(); let tag: bytearray = fields[0];"#,
    r#"let tag: bytearray = ({ let saved = b"abc"; saved }).strip();"#,
    r#"let t: bytearray = b"abc".memoryview().upper();"#,
    r#"let t: bytearray = b"abc".memoryview().partition(b"b").0;"#,
    r#"let t: bytearray = bytes(b"abc").lower();"#,
    r#"let t: bytearray = "abc".encode().strip();"#,
  ] {
    assert_body_error(body, "expected bytearray, found bytes");
  }
  for (body, diagnostic) in [
    (
      r#"let mut tag = b"abc".lower(); tag[0] = 88;"#,
      "indexed assignment requires a bytearray, found bytes",
    ),
    (
      r#"let tag: (bytearray, bytes, bytes) = b"hi".partition(b"i");"#,
      "expected (bytearray, bytes, bytes), found (bytes, bytes, bytes)",
    ),
    (
      r#"let parts: [bytearray | bytes] = b"x".rsplit();"#,
      "expected [bytes | bytearray], found [bytes]",
    ),
    (
      r#"let view = b"abc".memoryview(); let s: bytearray = view[1..];"#,
      "expected bytearray, found memoryview",
    ),
    (
      r#"let t: bytearray = b"abc".casefold();"#,
      "requires str, found bytes",
    ),
    (
      r#"let t: bytearray = b"abc".endswith(b"c");"#,
      "expected bytearray, found bool",
    ),
    (
      r#"let t: bytearray = b"abc".find(b"c");"#,
      "expected bytearray, found i32",
    ),
    (
      r#"let t: bytearray = "abc".upper();"#,
      "expected bytearray, found str",
    ),
  ] {
    assert_body_error(body, diagnostic);
  }
}

#[test]
fn binary_context_only_projects_the_result_of_a_selected_builtin() {
  let source = |call: &str| {
    format!(
      r#"
      fn split<T>(input: T) -> [T] {{ [input] }}
      fn partition<T>(input: T) -> (T, T, T) {{ (input, input, input) }}
      struct Record {{}}
      impl Record {{
        fn split<T>(self, v: T) -> [T] {{ [v] }}
        fn partition<T>(self, x: T) -> (T, T, T) {{ (x, x, x) }}
      }}
      fn main() {{ let n: bytearray = {call}; }}
      "#
    )
  };
  for call in [
    r#"b"ab".split()[0]"#,
    r#"split(b"ab")[0]"#,
    r#"b"ab".partition().1"#,
    r#"partition(b"ab").0"#,
    r#"Record{}.split(b"ab")[0]"#,
    r#"partition(Record{}, b"ab").2"#,
  ] {
    let err = Package::single(source(call)).check().unwrap_err();
    assert_eq!(err.message, "expected bytearray, found bytes", "{call}");
  }
  check(&source(r#"split::<bytearray>(b"ab")[0]"#));
  check(&source(r#"b"ab".partition::<bytearray>().1"#));
}

#[test]
fn shared_parameters_require_a_fixed_type_in_every_candidate() {
  let empty = "cannot infer the element type of an empty list";
  let callback = "cannot infer the type of `n`";
  for (declarations, call, message) in [
    (
      "multi fn f(k: i32, x: [int]) {} multi fn f(k: bool, x: [str]) {}",
      "f(1, []);",
      empty,
    ),
    (
      "multi fn f<T>(k: T, x: [T]) {} multi fn f<T>(k: (T, T), x: [T]) {}",
      "1.f([]);",
      empty,
    ),
    (
      "multi fn f(k: i32, x: [int]) {} multi fn f<T>(k: T, x: [T]) {}",
      "f(1, []);",
      empty,
    ),
    (
      "multi fn f<T>(x: [T], y: T, k: bool) {} multi fn f<T>(x: [T], y: T, k: str) {}",
      "f([], 1, true);",
      empty,
    ),
    (
      "multi fn f<T>(k: i32, x: [T]) -> T { x[0] } multi fn f<T>(k: bool, x: [T]) -> T { x[0] }",
      "let n: int = f(1, []);",
      empty,
    ),
    (
      "multi fn f(k: i32, x: (int) => int) {} multi fn f(k: bool, x: (i32) => int) {}",
      "f(1, n => 1n);",
      callback,
    ),
    (
      "multi fn f(k: i32, x: (int) => int) {} multi fn f(k: bool, x: (int) => str) {}",
      "1.f(n => 1n);",
      callback,
    ),
    (
      "multi fn f(k: i32, x: [int] | [str]) {} multi fn f(k: bool, x: [int] | [str]) {}",
      "f(1, []);",
      empty,
    ),
    (
      "struct A {} struct B {}
      multi fn f(k: i32, x: [A]) {} multi fn f(k: bool, x: [B]) {}",
      "f(x: [], k: 1);",
      empty,
    ),
    (
      "struct Node {} impl Node {
        multi fn f(self, k: i32, x: [int]) {} multi fn f(self, k: bool, x: [str]) {}
      }
      fn f(n: Node, k: i32, x: [int]) {}",
      "f(Node {}, 1, []);",
      empty,
    ),
    (
      "multi fn f(k: i32, x: [int]) {} multi fn f(x: [int], k: i32) {}",
      "f(x: [], k: 1);",
      "ambiguous call to `f` for ([int], i32)",
    ),
    (
      "multi fn f(k: i32 | str, x: [int]) {} multi fn f(k: bool | i32, x: [int]) {}",
      "f(1, []);",
      "ambiguous call to `f` for (i32, [int])",
    ),
    (
      "multi fn f(k: i32, x: [int]) {} multi fn f(k: bool, x: [int]) {}",
      r#"f("key", []);"#,
      "no matching overload of `f` for (str, [int])",
    ),
    (
      "multi fn f(k: i32, x: bytearray) {} multi fn f(k: bool, x: bytearray) {}",
      r#"let raw = b"x"; f(1, raw);"#,
      "no matching overload of `f` for (i32, bytes)",
    ),
    (
      "multi fn f(k: i32, x: int) {} multi fn f(k: bool, x: int) {}",
      "let n = 1; f(1, n);",
      "no matching overload of `f` for (i32, i32)",
    ),
    (
      "multi fn f(k: i32, x: (int) => int) {} multi fn f(k: bool, x: (int) => int) {}",
      "f(1, n => true);",
      "expected int, found bool",
    ),
  ] {
    let pkg = Package::single(format!("{declarations} fn main() {{ {call} }}"));
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, message, "{call}\n{}", pkg.render(&err));
  }
}

#[test]
fn shared_parameters_bound_type_evidence_across_all_arguments() {
  let body = "let _ = 1; ".repeat(10000);
  let arg = format!("{{ {body} 1 }}");
  let source = |args: &str| {
    format!(
      "multi fn debit(tag: bool, a: i32, b: i32, entries: [int]) {{}}
      multi fn debit(tag: str, a: i32, b: i32, entries: [int]) {{}}
      fn main() {{ debit({args}); }}"
    )
  };
  let pkg = Package::single(source(&format!("true, {arg}, {arg}, []")));
  let err = pkg.check().unwrap_err();
  assert!(
    err.message.contains("cannot infer the element type"),
    "{err}"
  );
  check(&source(&format!("true, {arg}, {arg}, list::<int>()")));
  check(&source(&format!("true, entries: [], a: {arg}, b: {arg}")));
}

#[test]
fn literal_selection_preserves_the_unselected_values_and_key_constraints() {
  for (body, message) in [
    (
      r#"let data = [b"go"]; let x: bytearray = data[0];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let raw = b"go"; let x: bytearray = [raw][0];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: bytearray = list([b"go"])[0];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: bytearray = [b"go"][0..1][0];"#,
      "expected bytearray, found bytes",
    ),
    (
      "let xs = {1, 2}; let y: frozenset<i32> = [xs][0];",
      "expected frozenset<i32>, found set<i32>",
    ),
    (
      "let x: [int] = ([], []).0;",
      "cannot infer the element type",
    ),
    (
      "let x: [int] | [str] = [[]][0];",
      "cannot infer the element type",
    ),
    (
      "let x: [int] = [[], [true]][0];",
      "expected int, found bool",
    ),
    (
      "let x: int = {false: 1, false: true}[false];",
      "expected int, found bool",
    ),
    (
      r#"let x: [int] = {i: [] for i in range(0)}["first"];"#,
      "expected i32, found str",
    ),
    (
      r#"let x: int = {"a": 1, false: 2}["a"];"#,
      "expected str, found bool",
    ),
    (
      "let x: [int] = [missing for i in range(0)][0];",
      "unknown name `missing`",
    ),
    ("let x: int = {1, 2}[0];", "cannot index set<i32>"),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn literal_selection_does_not_search_siblings_or_skip_overloads() {
  for (body, message) in [
    ("let f: (i32) => str = [label][0];", "unknown name `label`"),
    (
      "use names::label; let f: (i32) => str = (label, label).1;",
      "use a direct call",
    ),
    (
      "use names::label; let f: (str) => str = [label][0];",
      "no matching reference",
    ),
    (
      "let label = false; let f: (i32) => str = [label][0];",
      "expected (i32) => str, found bool",
    ),
    (
      "let f: (i32) => str = [names::label][unknown];",
      "unknown name `unknown`",
    ),
  ] {
    assert_label_error_in_both_file_orders(body, message);
  }
}

#[test]
fn dictionary_lookup_preserves_fixed_entries_and_checks_missing_types() {
  for (body, message) in [
    (
      r#"let x: bytearray = dict::fromkeys("a", b"raw").get("a", 1);"#,
      "expected bytearray, found i32",
    ),
    (
      r#"let raw = b"raw"; let x: bytearray = dict::fromkeys("a", raw)["a"];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let saved = {"a": b"raw"}; let x: Option<bytearray> = get(saved, "a");"#,
      "expected bytearray | None, found bytes | None",
    ),
    (
      r#"let saved = {"a": b"raw"}; let x: bytearray = saved.get("a", b"none");"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let d = {"a": b"old"}; let x: bytearray = dict(dict(d))["a"];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: bytearray = dict::<str, bytes>::fromkeys("a", b"raw")["a"];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: [int] = dict::fromkeys([false], [true])[false];"#,
      "expected [int], found [bool]",
    ),
    (
      r#"let value: int = dict::fromkeys("a", 1)[true];"#,
      "expected str, found bool",
    ),
    (
      r#"let v: int = dict::fromkeys([], 1)[[4]];"#,
      "[i32] is not an orderable scalar key",
    ),
    (
      r#"let v: [int] = dict()[1j];"#,
      "complex is not an orderable scalar key",
    ),
    (
      r#"let v: int = {}[bytearray()];"#,
      "bytearray is not an orderable scalar key",
    ),
    (
      r#"let x = dict()["a"];"#,
      "cannot infer the type of empty dict()",
    ),
    (
      r#"let x = {}["a"];"#,
      "cannot infer the value type of an empty dictionary",
    ),
    (
      r#"let x: [int] = dict::fromkeys("a", [])[unknown];"#,
      "unknown name `unknown`",
    ),
    (
      r#"let x: bytearray = dict(dict::<str, bytes>::fromkeys("a", b"raw"))["a"];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let x: int = dict([(1, 2), (true, 3)])[true];"#,
      "expected i32, found bool",
    ),
    (
      r#"let x: int = dict::fromkeys("a", 1).get(0, 1);"#,
      "expected str, found i32",
    ),
    (
      r#"let x: Option<[int]> | Option<[str]> = dict::fromkeys("a", []).get("a");"#,
      "cannot infer the element type of an empty list",
    ),
    (
      r#"let x: int = dict::<str, i32>::fromkeys("a", 3)["a"];"#,
      "expected int, found i32",
    ),
    (
      r#"let x: i32 | str = {"a": 1}.get("a", "other");"#,
      "expected i32, found str",
    ),
    (
      r#"let x: int = dict([("a", 1, 2)])["a"];"#,
      "dict entries must have exactly two elements",
    ),
    (
      r#"let x: int = dict([1])["a"];"#,
      "dict requires an iterable of key-value pairs",
    ),
    (
      r#"let dict = (rows: [(str, bytes)]) => { "a": rows[0].1 }; let x: bytearray = dict([("a", b"raw")])["a"];"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let get = (d: dict<str, bytes>, k: str) => d[k]; let x: bytearray = {"a": b"raw"}.get("a");"#,
      "expected bytearray, found bytes",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn dictionary_lookup_uses_only_the_visible_callback_group() {
  for (body, message) in [
    (
      r#"let f: (i32) => str = dict::fromkeys("a", label)["a"];"#,
      "unknown name `label`",
    ),
    (
      r#"let f: (i32) => str = dict().get("a", label);"#,
      "unknown name `label`",
    ),
    (
      r#"use names::label; let f: (str) => str = dict().get("a", label);"#,
      "no matching reference",
    ),
    (
      r#"use names::label; let f: (i32) => str = {"a": label}.get("a", false);"#,
      "expected (i32) => str, found bool",
    ),
    (
      r#"let label = false; let f: (i32) => str = dict([("a", label)])["a"];"#,
      "expected (i32) => str, found bool",
    ),
  ] {
    assert_label_error_in_both_file_orders(body, message);
  }
}

fn assert_label_error_in_both_file_orders(body: &str, message: &str) {
  let mut pkg = Package::single(format!("fn main() {{ {body} }}"));
  pkg.sources.push(Source {
    path: "names.goo".into(),
    text: r#"multi fn label(x: i32) -> str { str(x) }
      multi fn label(b: bool) -> str { "flag" }"#
      .into(),
  });
  for _ in 0..2 {
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}\n{}",
      pkg.render(&err)
    );
    pkg.sources.reverse();
  }
}

#[test]
fn ascii_checks_call_shapes_and_limits_before_precision() {
  for (source, expected) in [
    ("fn main() { ascii(); }", "expected 1 argument, found 0"),
    (
      r#"fn main() { "x".ascii(2); }"#,
      "expected 1 argument, found 2",
    ),
    ("fn main() { ascii((x: i32) => x); }", "cannot display"),
    (
      "fn main() { println(ascii({ return; }), (x: i32) => x); }",
      "cannot display",
    ),
    (
      r#"fn main() { let ascii = 0; "x".ascii(); }"#,
      "cannot call a value of type i32",
    ),
    (
      r#"const A: str = f"{B!a}"; const B: str = A.ascii();"#,
      "constant cycle",
    ),
    (
      r#"const A: str = "x".ascii(); fn ascii(x: str) -> str { x }"#,
      "expected a scalar constant expression",
    ),
    (
      r#"const A: bool = true || ascii("x", 1) == "";"#,
      "invalid operands in constant",
    ),
    (
      r#"const A: bool = true || f"{1!a:04d}" == "";"#,
      "text requires the `s` format",
    ),
    (
      r#"const A: str = ascii("🌙" * 1677722);"#,
      "scalar value exceeds the resource limit in constant",
    ),
    (
      r#"const B: str = "🌙" * 1677722; const A: str = f"{B!a:.1s}";"#,
      "scalar value exceeds the resource limit in constant",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{source}: {}",
      pkg.render(&err)
    );
  }
  check(r#"const OK: bool = true || ascii("🌙" * 1677722) == "";"#);
}

#[test]
fn interpolation_labels_check_dependencies_skipped_formats_and_utf8_budgets() {
  for (source, expected) in [
    (
      r#"const A: str = f"{B=}"; const B: str = f"{A=!s}";"#,
      "constant cycle",
    ),
    (
      r#"const BAD: bool = true || f"{1=!s:d}" == "";"#,
      "text requires",
    ),
    (
      r#"const BAD: str = f"{"🌙" * 4194303}{"a"=!s}";"#,
      "interpolated constant exceeds 16 MiB",
    ),
  ] {
    let package = Package::single(source);
    let err = package.check().unwrap_err();
    assert!(err.message.contains(expected), "{}", package.render(&err));
  }
  check(r#"const OK: str = f"{"🌙" * 4194303}{""=!s}x";"#);
  let nested = format!(
    "fn f() {{ {}42{} }}",
    "f\"{".repeat(1000),
    "=!s}\"".repeat(1000)
  );
  let err = Package::single(nested).check().unwrap_err();
  assert!(err.message.contains("nesting"), "{}", err.message);
}

#[test]
fn inclusive_slices_require_i32_positions_and_a_valid_assignment_target() {
  for (body, message, fragment) in [
    ("let x = [1, 2][..=];", "expected a last index", "]"),
    (
      "let mut xs = [1]; xs[0..=] = [];",
      "expected a last index",
      "]",
    ),
    (
      "let x = [1, 2][true..=1];",
      "expected i32, found bool",
      "true",
    ),
    ("let x = [1, 2][0..=1n];", "expected i32, found int", "1n"),
    (
      "let mut xs = [1]; xs[..=false] = [];",
      "expected i32, found bool",
      "false",
    ),
    ("let x = [1][..=missing];", "unknown name", "missing"),
    ("let x = [1][..=0..=1];", "expected `]`", "..="),
  ] {
    let source = format!("fn main() {{ {body} }}");
    let err = Package::single(&source).check().unwrap_err();
    assert!(err.message.contains(message), "{body}: {}", err.message);
    assert_eq!(&source[err.span.start..err.span.end], fragment);
  }
  for (body, error) in [
    ("let x = 1[..=0];", "cannot slice i32"),
    (
      r#"let mut b = b"foo"; b[..=0] = b"c";"#,
      "slice assignment requires a bytearray",
    ),
    (
      "let mut xs = [[1, 2]]; xs[0][..=0] = [];",
      "slice assignment requires a variable",
    ),
    (
      "let mut xs = [1]; xs[..=0] += [2];",
      "slice assignment only supports `=`",
    ),
    (
      r#"let mut b: bytearray = b"abc"; b[..=1] = "z";"#,
      "bytearray slice assignment requires bytes",
    ),
  ] {
    assert_body_error(body, error);
  }
}

#[test]
fn bounded_range_errors_identify_the_bound_or_delimiter() {
  for (body, message, token) in [
    ("let r = ..5;", "expected a lower bound", ".."),
    ("let r = ..=5;", "expected a lower bound", "..="),
    ("let r = 1..;", "expected an upper bound", ";"),
    ("let r = 3..=;", "expected an upper bound", ";"),
    ("let r = 1..2..3;", "only two bounds", ".."),
    ("let r = 1..2..=3;", "only two bounds", "..="),
    ("let r = (1..2)..3;", "expected i32, found range", "1..2"),
    ("let r = 1..(2..4);", "expected i32, found range", "2..4"),
    ("let r = false..1;", "expected i32, found bool", "false"),
    ("let r = 1..=false;", "expected i32, found bool", "false"),
    ("let r = 0..2n;", "expected i32, found int", "2n"),
    ("let r = 2n..=7;", "expected i32, found int", "2n"),
    (
      "let r = 1..2147483648;",
      "integer outside the i32 range",
      "2147483648",
    ),
    ("let r = 1..=missing;", "unknown name", "missing"),
    (
      "let r: [i32] = 1..4;",
      "expected [i32], found range",
      "1..4",
    ),
    (
      "let x = [1, 2][(0..2)];",
      "expected i32, found range",
      "0..2",
    ),
    (
      "let r = { return; }..false;",
      "expected i32, found bool",
      "false",
    ),
    (
      "let mut xs = [1]; xs[..] = 0..3;",
      "expected [i32], found range",
      "0..3",
    ),
  ] {
    let src = format!("fn main() {{ {body} }}");
    let pkg = Package::single(&src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{body}: {}",
      pkg.render(&err)
    );
    assert_eq!(&src[err.span.start..err.span.end], token, "{body}");
  }
  let err = Package::single("const HOURS: range = 8..18;")
    .check()
    .unwrap_err();
  assert!(err.message.contains("expected a scalar constant"));
}

#[test]
fn tuple_queries_require_one_item_type_even_for_a_constant_index() {
  for operation in [
    "data[0];",
    "data.get(0);",
    "data.first();",
    "data[..];",
    "data.take(0);",
    "data.sum();",
    "data.count(2);",
    "2 in data;",
    "data.map(str);",
    "list(data);",
    "for x in data {}",
  ] {
    let source = format!(r#"fn main() {{ let data = ("x",2); {operation} }}"#);
    let pkg = Package::single(source);
    let error = pkg.check().unwrap_err();
    assert!(
      error
        .message
        .contains("tuple fields must have the same type"),
      "{}",
      pkg.render(&error)
    );
    assert!(error.help.as_deref().unwrap().contains("unpack"));
  }
  let error = Package::single("fn first<A,B>(pair: (A, B)) -> A { pair[0] }")
    .check()
    .unwrap_err();
  assert!(
    error
      .message
      .contains("tuple fields must have the same type")
  );
}

#[test]
fn tuple_reads_keep_element_widths_and_do_not_allow_updates() {
  for (body, error) in [
    ("(1,2)[true];", "expected i32, found bool"),
    ("(1,2).get(3n);", "expected i32, found int"),
    (r#"(1,2)[0..="last"];"#, "expected i32, found str"),
    (r#"(1,2).get(2,"last");"#, "expected i32, found str"),
    (r#"(1,2).count("two");"#, "invalid operands for Eq"),
    (
      "let pair = (1,2n); pair.sum();",
      "tuple fields must have the same type",
    ),
    (
      "let pair = (1,2); let n: int = pair[1];",
      "expected int, found i32",
    ),
    (
      r#"let pair = (b"a",b"b"); let e: bytearray = pair[0];"#,
      "expected bytearray, found bytes",
    ),
    (
      "let pair: (i32,i32) = (1,2)[..];",
      "expected (i32, i32), found [i32]",
    ),
    (
      "let pair: [i32] = (1,2);",
      "expected [i32], found (i32, i32)",
    ),
    (
      "let mut p = (1,2); p[0] = 4;",
      "indexed assignment requires",
    ),
    (
      "let mut p = (1,2); p[..] = [4];",
      "slice assignment requires",
    ),
    ("(1,2).append(3);", "append requires a list or bytearray"),
    ("(1,2).extend([3]);", "extend requires a list or bytearray"),
    (r#"("a","b").sum();"#, "sum requires numeric elements"),
    (r#"bytes(("a","b"));"#, "bytes requires integer elements"),
    ("(0,1).map((a,b) => a+b);", "expected 1 argument, found 2"),
    ("[(0,1)].any(p => p.0);", "expected bool, found i32"),
    ("().len();", "expected a sequence, found None"),
    ("let value = (1,{return;},missing);", "unknown name"),
  ] {
    assert_body_error(body, error);
  }
}

#[test]
fn tuple_reads_and_direct_queries_do_not_copy_the_fields_into_a_list() {
  assert_sequence_ops(
    include_str!("fixtures/tuple_sequences.goo"),
    &[
      ("at", &["tuple field"]),
      ("safe", &["tuple field"]),
      ("size", &[]),
      ("sum_tail", &["loop", "tuple field"]),
      ("cut", &["list", "loop", "tuple field", "item"]),
      ("backwards", &["list", "loop", "tuple field", "item"]),
      ("select", &["tuple field"]),
    ],
  );
}

#[test]
fn format_calls_resolve_the_specification_at_the_argument() {
  for (value, spec, expected) in [
    ("3", r#""s""#, "use `str(value)`"),
    ("3", r#"".2d""#, "does not allow a precision"),
    ("3", r##""#c""##, "character format does not support"),
    ("3.0", r#""x""#, "float requires a real number format"),
    ("2j", r#""08f""#, "complex numbers do not support zero fill"),
    (r#""abc""#, r#""04d""#, "text requires"),
    ("true", r#"">4""#, "found bool"),
    ("[1]", r#"">4""#, "found [i32]"),
    (r#"b"ab""#, r#""x""#, "found bytes"),
    ("1", r#""16777217d""#, "exceeds 16777216"),
    ("1", r#"".""#, "requires decimal digits"),
    ("1", r#""q""#, "unknown format presentation"),
    ("{ return; }", r#""q""#, "unknown format presentation"),
    ("1", "WIDTH", "expected a `str` format constant, found int"),
    ("1", "UNKNOWN", "unknown constant `UNKNOWN`"),
    ("1", "STYLE", "string literal or a `str` constant"),
    ("1", "42", "string literal or a `str` constant"),
    ("1", r#""0" + "2d""#, "string literal or a `str` constant"),
    ("1", r#"f"0{2}d""#, "string literal or a `str` constant"),
  ] {
    for call in [
      format!("format({value}, {spec})"),
      format!("({value}).format({spec})"),
    ] {
      let source = format!(
        r#"fn main() {{ let STYLE = "x"; {call}; }}
        const STYLE: str = "04d";
        const WIDTH: int = 4;"#
      );
      let package = Package::single(&source);
      let error = package.check().unwrap_err();
      assert!(
        error.message.contains(expected),
        "{}",
        package.render(&error)
      );
      assert_eq!(&source[error.span.start..error.span.end], spec);
    }
  }
}

#[test]
fn format_calls_check_constants_arity_and_callback_types() {
  for (body, error) in [
    ("format();", "expects 1 or 2 arguments, got 0"),
    (r#"format(1, "x", "y");"#, "expects 1 or 2 arguments, got 3"),
    (r#"1.format("x", "y");"#, "expects 1 or 2 arguments, got 3"),
    ("let f = format;", "needs a callback type"),
    ("let f: (int) => int = format;", "expected int, found str"),
    (
      "let f: (i32, str) => str = format;",
      "string literal or a `str` constant",
    ),
    (
      "let format = 1; 2.format();",
      "cannot call a value of type i32",
    ),
    (
      r#"if false { format(3.0, "x"); }"#,
      "float requires a real number format",
    ),
  ] {
    assert_body_error(body, error);
  }

  for (declaration, expected) in [
    (r#"const S: str = format(3, S);"#, "cycle"),
    (r#"const S: str = format(-1, "c");"#, "in constant"),
    (
      r#"const S: str = format("a", "🌙<4194306s");"#,
      "in constant",
    ),
    (
      r#"const S: bool = true || format(3, ".2d") == "";"#,
      "does not allow a precision",
    ),
    (
      r#"const S: str = format(1, OTHER);"#,
      "unknown constant `OTHER`",
    ),
    (
      r#"fn f(s: str) -> str { 3.format(s) }"#,
      "string literal or a `str` constant",
    ),
  ] {
    let package = Package::single(declaration);
    let error = package.check().unwrap_err();
    assert!(
      error.message.contains(expected),
      "{}",
      package.render(&error)
    );
  }
}

#[test]
fn format_calls_recheck_each_use_of_a_large_constant() {
  let source = format!(
    r#"const PAD: str = "0" * 65536 + "4d";
    const FIRST: str = format(1, PAD);
    fn main() {{ {} "oops".format(PAD); }}"#,
    "format(2n, PAD);".repeat(64)
  );
  let package = Package::single(&source);
  let error = package.check().unwrap_err();
  assert!(
    error.message.contains("text requires"),
    "{}",
    package.render(&error)
  );
  assert_eq!(error.span.start, source.rfind("PAD").unwrap());
}

#[test]
fn format_calls_lower_to_the_checked_field_without_building_an_interpolation() {
  use goolang::ir::{Inst, Op};
  let program = check(
    r##"
    pub fn named(n: int) -> str { n.format(STYLE) }
    pub fn direct(n: int) -> str { format(n, "#06X") }
    pub fn plain(s: str) -> str { format(s, "") }
    const STYLE: str = "#06X";
    "##,
  );
  let mut seen = 0;
  for f in &program.functions {
    match f.name.as_str() {
      "named" | "direct" => {
        let [
          Inst::Set(result, Op::Format(options, _)),
          Inst::Return(output),
        ] = f.body.as_slice()
        else {
          panic!("unexpected format call for {}: {:?}", f.name, f.body)
        };
        assert_eq!(result, output);
        assert_eq!(options.width, 6);
        assert_eq!(options.style, 'X');
        seen += 1;
      }
      "plain" => {
        assert!(matches!(f.body.as_slice(), [Inst::Return(_)]));
        seen += 1;
      }
      _ => {}
    }
  }
  assert_eq!(seen, 3);
}

#[test]
fn sequence_insert_requires_a_position_and_a_typed_item() {
  for (body, expected) in [
    ("insert();", "expected 3 arguments, found 0"),
    ("[1].insert(0);", "expected 3 arguments, found 2"),
    ("insert([1], 0, 1, 2);", "expected 3 arguments, found 4"),
    ("[1].insert(1n, 2);", "expected i32, found int"),
    (r#"insert([1], 1, "bad");"#, "expected i32, found str"),
    (
      r#"[2n].insert({ return; }, "x");"#,
      "expected int, found str",
    ),
    (
      r#"b"a".insert(0, 1.0);"#,
      "expected i32 or int for a byte, found float",
    ),
    (
      r#"let b = b""; b.insert(0, 1);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"b"".memoryview().insert(0, 1);"#,
      "cannot call `insert` on memoryview",
    ),
    ("(1, 2).insert(1, 7);", "cannot call `insert` on (i32, i32)"),
    ("range(3).insert(1, 7);", "cannot call `insert` on range"),
    (
      "[].insert(0, []);",
      "cannot infer the element type of an empty list",
    ),
    (r#"{"x": 1}.insert(0, 2);"#, "expected str, found i32"),
    (
      "let f: ([i32], int, i32) => [i32] = insert;",
      "expected i32, found int",
    ),
    (
      "[1].insert(i: 0, item: 2);",
      "named arguments require a declared function",
    ),
  ] {
    assert_body_error(body, expected);
  }
}

#[test]
fn sequence_insert_reserves_one_list_for_the_entire_traversal() {
  assert_sequence_ops(
    r#"
    pub fn edit(end: i32, pos: i32, item: i32) -> [i32] {
      range(end).reversed().insert(pos, item)
    }
    pub fn labels(text: str, pos: i32) -> [(i32, str)] {
      insert(text.enumerate(), pos, (0, "x"))
    }
    "#,
    &[
      ("edit", &["list", "item", "loop", "item", "item"]),
      ("labels", &["list", "item", "loop", "item", "item"]),
    ],
  );
}

#[test]
fn sequence_insert_and_append_check_the_list_before_the_item() {
  for call in ["append(3n)", "insert(0, 3n)"] {
    for receiver in ["range(3).reversed()", "saved"] {
      let source = format!(
        "fn accept(xs: [int]) {{}} fn main() {{ let saved = range(3).reversed(); accept({receiver}.{call}); }}"
      );
      let package = Package::single(&source);
      let error = package.check().unwrap_err();
      assert_eq!(error.message, "expected [int], found [i32]");
      assert_eq!(&source[error.span.start..error.span.end], receiver);
    }
  }
}

#[test]
fn tuple_addition_rejects_non_tuples_and_changes_in_assignment_width() {
  for (body, message, advice) in [
    (
      "() + (1,);",
      "invalid operands for Add: None and (i32,)",
      "unit",
    ),
    (
      "(1,) + ();",
      "invalid operands for Add: (i32,) and None",
      "unit",
    ),
    ("(1, 2) + [3];", "invalid operands for Add", "list(pair)"),
    ("[3] + (1, 2);", "invalid operands for Add", "list(pair)"),
    ("(1, 2) + 3;", "invalid operands for Add", "(item,)"),
    ("3 + (1,);", "invalid operands for Add", "(item,)"),
    (
      "let mut a = (1, 2); a += (3,);",
      "expected (i32, i32), found (i32, i32, i32)",
      "new variable",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains(message), "{}", pkg.render(&err));
    assert!(
      err.help.as_ref().unwrap().contains(advice),
      "{}",
      pkg.render(&err)
    );
  }
}

#[test]
fn tuple_addition_checks_fields_shape_and_context() {
  for (body, message) in [
    (
      "let xs: (i32,) = (1,) + (2,);",
      "expected (i32,), found (i32, i32)",
    ),
    (
      "let xs: (i32, str) = (1,) + (2,);",
      "expected str, found i32",
    ),
    ("let xs = ([],) + ([1],);", "cannot infer the element type"),
    (
      r#"let x: ([i32], str) | ([int], str) = ([],) + ("",);"#,
      "cannot infer the element type",
    ),
    (
      r#"let b = b"x"; let x: (i32, bytearray) = (1,) + (b,);"#,
      "expected bytearray, found bytes",
    ),
    (
      "let p = (2,); let x: (int, int) = p + (1,);",
      "expected (int,), found (i32,)",
    ),
    (
      "let p = (1,); let xs: [int] = list(p + (2,));",
      "expected [int], found [i32]",
    ),
    (
      r#"((1, "a") + (3,))[0];"#,
      "tuple fields must have the same type",
    ),
    ("((1,) + (2,)).2;", "no field `2` on (i32, i32)"),
    (
      "let x: (int, int) = (1n,) + {return;}; missing;",
      "unreachable",
    ),
  ] {
    assert_body_error(body, message);
  }
  let source = r#"fn main() { "a".startswith(("a",) + (2,) + ("c",)); }"#;
  let err = Package::single(source).check().unwrap_err();
  assert!(err.message.contains("candidate 2 expected str"));
  assert_eq!(&source[err.span.start..err.span.end], "2");
}

#[test]
fn a_tuple_result_does_not_retype_the_other_side_of_an_early_exit() {
  for body in ["(1,) + { return; }", "{ return; } + (1,)"] {
    let source = format!("fn main() {{ let pair: (int, int) = {body}; }}");
    // Both operands are checked even though code after return has no
    // reachable block and a discarded constant can be eliminated.
    let (_, hir) = Package::single(&source).check_with_hir().unwrap();
    let add = &hir.functions[0].body.children[0].children[0];
    let tuple = add
      .children
      .iter()
      .find(|node| node.kind == "Tuple")
      .unwrap();
    assert_eq!(tuple.ty.as_deref(), Some("(i32,)"));
    assert_eq!(tuple.children[0].ty.as_deref(), Some("i32"));
  }
  check("fn main() { let pair: (i32, i32) = (1n,) + {return;}; }");
}

#[test]
fn tuple_addition_checks_the_expanded_type_before_allocating_the_result() {
  use std::fmt::Write;
  for (item, levels) in [("1", 14), ("[1]", 13)] {
    let mut prefix = format!("fn main() {{ let t0 = ({item},);");
    let mut sum = "t0".to_owned();
    for i in 1..levels {
      let last = i - 1;
      write!(prefix, "let t{i} = t{last} + t{last};").unwrap();
      write!(sum, " + t{i}").unwrap();
    }
    check(&format!("{prefix} let all = {sum}; }}"));
    let too_many = "all + t0";
    let source = format!("{prefix} let all = {sum}; {too_many}; }}");
    let err = Package::single(&source).check().unwrap_err();
    assert_eq!(err.message, "expanded type is too large");
    assert_eq!(&source[err.span.start..err.span.end], too_many);
  }
}

#[test]
fn tuple_joins_pack_fresh_literals_and_copy_saved_blocks_without_projections() {
  use goolang::ir::{Inst, Op};
  let program = check(
    r#"
    pub fn fresh() -> (i32, i32, i32) { (1,) + ((2,) + (3,)) }
    pub fn saved(left: (int, str), right: (bool,)) -> (int, str, bool) { left + right }
    "#,
  );
  let body = |name| {
    &program
      .functions
      .iter()
      .find(|f| f.name == name)
      .unwrap()
      .body
  };
  assert!(matches!(
    body("fresh").as_slice(),
    [
      Inst::Set(_, Op::Int(1)),
      Inst::Set(_, Op::Int(2)),
      Inst::Set(_, Op::Int(3)),
      Inst::Set(_, Op::Pack(fields)),
      Inst::Return(_),
    ] if fields.len() == 3
  ));
  assert!(matches!(
    body("saved").as_slice(),
    [
      Inst::Set(out, Op::TupleConcat { left: 1, right: 2, left_width: 2, right_width: 1 }),
      Inst::Return(result),
    ] if out == result
  ));
}

#[test]
fn updates_require_compatible_keys_and_values() {
  for (body, message) in [
    (
      r#"let d = dict().insert("x", []);"#,
      "cannot infer the element type",
    ),
    (
      r#"let d = dict().insert("x", x => x);"#,
      "cannot infer the type of `x`",
    ),
    (
      r#"let d = dict().insert((1, 2), "x");"#,
      "is not an orderable scalar key",
    ),
    (
      "let s = set().add([1]);",
      "[i32] is not an orderable scalar key",
    ),
    (
      r#"let s = frozenset().add(bytearray(b"a"));"#,
      "bytearray is not an orderable scalar key",
    ),
    (
      r#"let d = {"x": []}.insert(1, [2]);"#,
      "expected str, found i32",
    ),
    (
      r#"let d: dict<str, int> = dict().insert("x", true);"#,
      "expected int, found bool",
    ),
    (
      "let k = 1; let d: dict<int, int> = dict().insert(k, 3);",
      "expected int, found i32",
    ),
    (
      r#"let v = b"go"; let d: dict<int, bytearray> = dict().insert(1, v);"#,
      "expected bytearray, found bytes",
    ),
    (
      "let d = {1: 2}; let r: dict<int, int> = d.insert(3, 4);",
      "expected dict<int, int>, found dict<i32, i32>",
    ),
    (
      "let s = {1,}; let r: frozenset<i32> = s.add(2);",
      "expected frozenset<i32>, found set<i32>",
    ),
    (
      "let s: frozenset<int> = set().add(3);",
      "expected frozenset<int>, found set<i32>",
    ),
    (
      "let s: set<int> = frozenset().remove(3);",
      "expected set<int>, found frozenset<i32>",
    ),
    (
      "let u = {}; let d = u.insert(1, 2);",
      "cannot call `insert` on None",
    ),
    ("let s = {}.add(5);", "cannot call `add` on None"),
    (
      r#"let d: dict<str, [int]> | dict<str, [i32]> = dict().insert("a", []);"#,
      "cannot infer the element type",
    ),
    (
      r#"let d: dict<str, [i32]> | dict<str, [int]> = dict().insert("a", []);"#,
      "cannot infer the element type",
    ),
  ] {
    assert_body_error(body, message);
  }
}

#[test]
fn removal_alone_cannot_supply_an_empty_dictionary_value_type() {
  for empty in ["dict()", "{}"] {
    let source = format!("fn main() {{ let d = {empty}.remove(2); }}");
    let err = Package::single(&source).check().unwrap_err();
    assert_eq!(&source[err.span.start..err.span.end], empty);
    assert!(err.message.contains("cannot infer the value type"));
    assert!(err.help.as_deref().unwrap().contains("dict::<K, V>()"));
  }
}

#[test]
fn sequence_removal_requires_comparable_list_items_or_integer_bytes() {
  for (body, expected) in [
    ("let xs = [].remove([]);", "cannot infer the element type"),
    ("let xs = [[]].remove([]);", "cannot infer the element type"),
    (
      r#"let xs = [1, 2].remove("x");"#,
      "invalid operands for Eq: i32 and str",
    ),
    (
      "let xs = [(n: i32) => n].remove((n: i32) => n);",
      "invalid operands for Eq",
    ),
    (
      "let xs = [1, 2]; let out: [int] = xs.remove(1);",
      "expected [int], found [i32]",
    ),
    (
      "let xs: bytearray = [1].remove(2);",
      "expected bytearray, found [i32]",
    ),
    (
      r#"let raw = b"go"; let xs = raw.remove(111);"#,
      "expected bytearray, found bytes",
    ),
    (
      r#"let xs: bytes = b"go".remove(111);"#,
      "expected bytes, found bytearray",
    ),
    (
      r#"let xs = b"go".remove(b"o");"#,
      "expected i32 or int for a byte, found bytes",
    ),
    (
      "let xs = bytearray().remove(1.0);",
      "expected i32 or int for a byte, found float",
    ),
    (
      r#"b"go".memoryview().remove(111);"#,
      "cannot call `remove` on memoryview",
    ),
    ("(1, 2).remove(1);", "cannot call `remove` on (i32, i32)"),
    ("range(5).remove(3);", "cannot call `remove` on range"),
    (r#""tea".remove("e");"#, "cannot call `remove` on str"),
    ("[1].remove();", "expected 2 arguments, found 1"),
    ("remove([1], 2, 3);", "expected 2 arguments, found 3"),
  ] {
    assert_body_error(body, expected);
  }
}

#[test]
fn sequence_removal_checks_the_probe_at_its_own_span() {
  for (receiver, probe) in [
    ("[1]", "false"),
    ("range(3).reversed()", r#""one""#),
    (r#"b"go""#, "2.0"),
  ] {
    for call in [
      format!("{receiver}.remove({probe})"),
      format!("remove({receiver}, {probe})"),
    ] {
      let src = format!("fn main() {{ let result = {call}; }}");
      let err = Package::single(&src).check().unwrap_err();
      assert_eq!(&src[err.span.start..err.span.end], probe, "{src}");
    }
  }
}

#[test]
fn sequence_removal_collects_direct_inputs_in_one_loop_and_one_list() {
  assert_sequence_ops(
    r#"
    pub fn shorten(end: i32, item: i32) -> [i32] {
      range(end).reversed().remove(item)
    }
    pub fn labels(text: str, item: str) -> [(i32, str)] {
      remove(text.enumerate(), (0, item))
    }
    "#,
    &[
      ("shorten", &["list", "loop", "item"]),
      ("labels", &["list", "loop", "item"]),
    ],
  );
}

#[test]
fn tuple_repeat_points_to_invalid_counts_and_suggests_a_list() {
  for (count, message, advice) in [
    ("0", "positive count", "list"),
    ("-3n", "positive count", "list"),
    ("ZERO", "positive count", "list"),
    (
      "copies",
      "integer literal or a named constant",
      "list(pair)",
    ),
    ("n()", "integer literal or a named constant", "list(pair)"),
    ("(1 + 1)", "integer literal or a named constant", "[pair]"),
  ] {
    for expr in [format!("{count} * pair"), format!("pair * {count}")] {
      let source = format!(
        "fn n() -> i32 {{ 2 }} const ZERO: int = 2n - 2;\n\
        fn main() {{ let copies = 3; let pair = (1, 2); {expr}; }}"
      );
      let pkg = Package::single(&source);
      let err = pkg.check().unwrap_err();
      assert!(err.message.contains(message), "{}", pkg.render(&err));
      assert!(err.help.as_ref().unwrap().contains(advice));
      let bad = &source[err.span.start..err.span.end];
      let expected = count
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'))
        .unwrap_or(count);
      assert_eq!(bad, expected);
    }
  }
}

#[test]
fn tuple_repeat_checks_types_and_assignment_width() {
  for (body, message) in [
    ("() * 3;", "invalid operands for Mul"),
    ("2 * ();", "invalid operands for Mul"),
    ("(1,) * 2.0;", "invalid operands for Mul"),
    ("[1] * (2,);", "invalid operands for Mul"),
    ("let p: (int, i32) = (1,) * 2;", "expected (int, i32)"),
    (
      "let a = (1,); let p: (int, int) = 2 * a;",
      "expected (int,), found (i32,)",
    ),
    (
      "let p: ([int], [int]) | ([str], [str]) = ([],) * 2;",
      "cannot infer the element type",
    ),
    (
      "let p = ([],) * 2 + ([3],);",
      "cannot infer the element type",
    ),
    (
      "let p = (1, true) * 2; p[1];",
      "tuple fields must have the same type",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains(message), "{}", pkg.render(&err));
  }
  for target in ["let mut p = (1,); p", "let mut xs = [(1,)]; xs[0]"] {
    let pkg = Package::single(format!("fn main() {{ {target} *= 2; }}"));
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains("expected (i32,), found (i32, i32)"));
    assert!(err.help.unwrap().contains("new variable"));
  }
}

#[test]
fn tuple_repeat_bounds_the_expanded_type_before_copying_fields() {
  for (part, limit) in [("(1,)", 16383), ("([1],)", 8191), ("((1, 2),)", 5461)] {
    check(&format!("fn main() {{ let row = {part} * {limit}; }}"));
    for count in [
      format!("{}", limit + 1),
      "4294967298".into(),
      "999999999999999999999999999999999999999n".into(),
    ] {
      let source = format!("fn main() {{ let row = {count} * {part}; }}");
      let err = Package::single(&source).check().unwrap_err();
      assert_eq!(err.message, "expanded type is too large");
      assert_eq!(&source[err.span.start..err.span.end], count);
    }
  }
}

#[test]
fn tuple_repeat_keeps_one_source_and_an_immediate_count_in_the_ir() {
  use goolang::ir::{Inst, Op};
  let program = check(
    r#"
    pub fn twice(p: (int, str)) -> (int, str, int, str) { N * p }
    pub fn once(p: (int, str)) -> (int, str) { p * 1n }
    pub fn field(p: (int, str)) -> str { (p * 3n).5 }
    const N: int = 2n;
    "#,
  );
  let body = |name| {
    &program
      .functions
      .iter()
      .find(|f| f.name == name)
      .unwrap()
      .body
  };
  assert!(matches!(
    body("twice").as_slice(),
    [
      Inst::Set(out, Op::TupleRepeat { source: 1, width: 2, count: 2 }),
      Inst::Return(result),
    ] if out == result
  ));
  assert!(matches!(body("once").as_slice(), [Inst::Return(1)]));
  assert!(matches!(
    body("field").as_slice(),
    [
      Inst::Set(out, Op::TupleRepeat { source: 1, width: 2, count: 3 }),
      Inst::Set(field, Op::Field(row, 5)),
      Inst::Return(result),
    ] if out == row && field == result
  ));
}

#[test]
fn tuple_rest_rejects_incompatible_shapes_bindings_and_coverage() {
  for (body, expected) in [
    (
      "let (a, ..x, b) = (1,);",
      "tuple has 1 field, pattern needs at least 2",
    ),
    (
      "let (a, ..) = ();",
      "tuple has 0 fields, pattern needs at least 1",
    ),
    ("let (..xs) = [1];", "expected a tuple, found [i32]"),
    ("let (..x) = 1;", "expected a tuple, found i32"),
    (
      "let (a, ..r) = (1, 2); let b: i32 = r;",
      "expected i32, found (i32,)",
    ),
    (
      "let (a, ..r) = (1,); let b: (i32,) = r;",
      "expected (i32,), found None",
    ),
    (
      "let (..r, b) = (1, 2); r = (4,);",
      "cannot assign to immutable `r`",
    ),
    (
      "let (..mut r, b) = (1, 2); r = (4, 5);",
      "expected (i32,), found (i32, i32)",
    ),
    ("let (1, ..x) = (2, 3);", "this pattern can fail to match"),
    ("if let (..x, y) = (1, 2) {}", "this pattern always matches"),
    (
      "match (true, 7) { (true, ..x) => x };",
      "non-exhaustive match, missing `(false, _)`",
    ),
    (
      "match (true, 7) { (true, ..) => 0, (true, 7) => 1, _ => 2 };",
      "unreachable match arm",
    ),
    (
      r#"match (true, 7, "q") { (true, ..p, _) | (false, _, ..p) => p };"#,
      "binding `p` has type (str,), expected (i32,)",
    ),
    (
      "match (true, 7) { (true, ..x) | (false, ..y) => 0 };",
      "does not bind `x`",
    ),
  ] {
    let pkg = Package::single(format!("fn main() {{ {body} }}"));
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains(expected), "{}", pkg.render(&err));
  }
}

#[test]
fn tuple_rest_reports_both_occurrences_of_a_repeated_marker_or_name() {
  for (pat, token, message) in [
    ("(_, ..a, ..b)", "..", "only one `..`"),
    ("(.., x, ..)", "..", "only one `..`"),
    ("(a, ..a)", "a", "duplicate pattern binding"),
    ("(..z, z)", "z", "duplicate pattern binding"),
    ("((..x), ..x)", "x", "duplicate pattern binding"),
  ] {
    let source = format!("fn main() {{ let {pat} = ((1, 2), 3, 4); }}");
    let err = Package::single(&source).check().unwrap_err();
    assert!(err.message.contains(message), "{err:?}");
    let earlier = err.previous.unwrap();
    assert!(earlier.start < err.span.start);
    assert_eq!(&source[earlier.start..earlier.end], token);
    assert_eq!(&source[err.span.start..err.span.end], token);
  }
}

#[test]
fn tuple_rest_diagnostics_suggest_where_to_place_names_and_types() {
  for (pat, at, help) in [
    ("(mut ..items, last)", "mut", "..mut fields"),
    ("(..mut, last)", ",", "..fields"),
    ("(a, ..(x, y))", "(", "..fields"),
    ("(a, ..tail: (i32,))", ":", "whole tuple"),
  ] {
    let src = format!("fn main() {{ let {pat} = (1, 2); }}");
    let err = Package::single(&src).check().unwrap_err();
    assert_eq!(&src[err.span.start..err.span.end], at);
    assert!(err.help.unwrap().contains(help));
  }
}

#[test]
fn tuple_rest_projects_only_a_named_nonempty_partial_result() {
  use goolang::ir::{Inst, Op};
  let program = check(
    r#"
    pub fn whole(p: (int, str)) -> (int, str) { let (..all) = p; all }
    pub fn middle(p: (i32, int, str, i32)) -> (int, str) { let (_, ..r, _) = p; r }
    pub fn empty(p: (i32, int)) { let (_, ..r, _) = p; r }
    pub fn skip(p: (i32, int, str)) -> str { let (.., s) = p; s }
    "#,
  );
  let body = |name| {
    program
      .functions
      .iter()
      .find(|f| f.name == name)
      .unwrap()
      .body
      .as_slice()
  };
  assert!(matches!(body("whole"), [Inst::Return(1)]));
  assert!(matches!(
    body("middle"),
    [Inst::Set(out, Op::TupleFields {source: 1, start: 1, width: 2}), Inst::Return(value)] if out == value
  ));
  assert!(matches!(
    body("empty"),
    [Inst::Set(_, Op::Unit), Inst::Return(_)]
  ));
  assert!(matches!(
    body("skip"),
    [Inst::Set(_, Op::Field(1, 2)), Inst::Return(_)]
  ));
}

#[test]
fn reduce_checks_the_step_and_result_even_if_no_combination_runs() {
  for (expr, why) in [
    ("reduce()", "expected 2 arguments, found 0"),
    ("[1].reduce()", "expected 2 arguments, found 1"),
    ("reduce([1], 0, max)", "expected 2 arguments, found 3"),
    (
      "[1].reduce(step: max)",
      "named arguments require a declared function",
    ),
    (
      "reduce::<i32>([1], max)",
      "`reduce` does not take type arguments",
    ),
    ("1.reduce(max)", "expected a sequence, found i32"),
    (
      "(1, true).reduce((a, b) => a)",
      "tuple fields must have the same type",
    ),
    ("[].reduce(max)", "cannot infer the element type"),
    ("[1].reduce(3)", "expected (i32, i32) => i32, found i32"),
    ("[1].reduce(a => a)", "expected 2 arguments, found 1"),
    ("[1].reduce((a, b) => a == b)", "expected i32, found bool"),
    (
      "[1].reduce((a, b) => Option::Some(a))",
      "expected i32, found i32 | None",
    ),
    (
      "[].reduce((a: int, b) => false)",
      "expected int, found bool",
    ),
    ("(0..0).reduce((a: int, b) => a)", "expected i32, found int"),
    ("[1].reduce(pow)", "cannot use `pow` as (i32, i32) => i32"),
    ("[1].reduce((1, b) => b)", "this pattern can fail to match"),
    ("reduce", "needs a callback type"),
  ] {
    assert_body_error(&format!("let y = {expr};"), why);
  }
  assert_body_error(
    "let xs = [1]; let r: Option<int> = xs.reduce(max);",
    "expected int | None, found i32 | None",
  );
  assert_body_error(
    "let f: ([int], (int, int) => int) => int = reduce;",
    "expected int, found int | None",
  );
  assert_body_error(
    "let reduce = 3; [1].reduce(max);",
    "cannot call a value of type i32",
  );
}

#[test]
fn reduce_consumes_rows_without_a_temporary_list_or_an_option_per_item() {
  use goolang::ir::{Inst, Op};

  let src = include_str!("fixtures/reduce.goo");
  assert_sequence_ops(
    src,
    &[
      ("total", &["loop"]),
      ("subtract", &["loop"]),
      ("digest", &["loop"]),
      ("choose", &["loop"]),
    ],
  );
  let program = check(src);
  let total = program
    .functions
    .iter()
    .find(|f| f.name == "total")
    .unwrap();
  let mut packs = 0;
  let mut steps = 0;
  fn visit(code: &[Inst], in_loop: bool, packs: &mut usize, steps: &mut usize) {
    for inst in code {
      match inst {
        Inst::Loop(body) => visit(body, true, packs, steps),
        Inst::If(_, yes, no) => {
          visit(yes, in_loop, packs, steps);
          visit(no, in_loop, packs, steps);
        }
        Inst::Set(_, Op::Pack(_)) => {
          assert!(!in_loop);
          *packs += 1;
        }
        Inst::Set(_, Op::Invoke(_, args)) => {
          assert!(in_loop);
          assert_eq!(args.len(), 2);
          *steps += 1;
        }
        _ => (),
      }
    }
  }
  visit(&total.body, false, &mut packs, &mut steps);
  assert_eq!((packs, steps), (2, 1));
}

#[test]
fn scan_requires_explicit_input_and_consistent_accumulator_types() {
  for (expr, message) in [
    ("scan()", "expected 3 arguments, found 0"),
    ("[1].scan(0)", "expected 3 arguments, found 2"),
    ("scan([1], 0, 1, max)", "expected 3 arguments, found 4"),
    (
      "[1].scan(0, step: max)",
      "named arguments require a declared function",
    ),
    (
      "scan::<int>([1], 0, max)",
      "`scan` does not take type arguments",
    ),
    ("1.scan(0, max)", "expected a sequence, found i32"),
    (
      "(1, true).scan(0, (a, b) => a)",
      "tuple fields must have the same type",
    ),
    ("[].scan(0, max)", "cannot infer the element type"),
    ("[1].scan(0, a => a)", "expected 2 arguments, found 1"),
    ("[1].scan(0, 3)", "expected (i32, i32) => i32, found i32"),
    ("[5n].scan(0, (a, b) => a + b)", "expected i32, found int"),
    (
      "list::<i32>().scan(0, (a, b) => a == b)",
      "expected i32, found bool",
    ),
    ("[1].scan(0, (a, b) => [a, b])", "expected i32, found [i32]"),
    ("scan", "needs a callback type"),
  ] {
    assert_body_error(&format!("let x = {expr};"), message);
  }
  assert_body_error(
    "let s = 0; let xs: [int] = [1].scan(s, max);",
    "expected int, found i32",
  );
  assert_body_error(
    "let f: ([int], int, (int, int) => int) => int = scan;",
    "expected int, found [int]",
  );
  assert_body_error(
    "let scan = 2; [1].scan(0, max);",
    "cannot call a value of type i32",
  );
}

#[test]
fn scan_collects_one_output_and_never_materializes_its_direct_input() {
  let ops = ["list", "item", "loop", "item"];
  assert_sequence_ops(
    include_str!("fixtures/scan.goo"),
    &[
      ("totals", &ops),
      ("running", &ops),
      ("trail", &ops),
      ("log_entries", &ops),
    ],
  );
}

#[test]
fn predicate_windows_require_one_boolean_callback_even_for_empty_inputs() {
  for name in ["take_while", "drop_while"] {
    for (body, message) in [
      ("P()", "expected 2 arguments, found 0"),
      ("[1].P()", "expected 2 arguments, found 1"),
      ("[1].P(true, false)", "expected 2 arguments, found 3"),
      (
        "[1].P(test: bool)",
        "named arguments require a declared function",
      ),
      ("P::<i32>([1], bool)", "does not take type arguments"),
      ("[].P(bool)", "cannot infer the element type"),
      ("(1, true).P(bool)", "tuple fields must have the same type"),
      ("1.P(bool)", "expected a sequence, found i32"),
      ("[1].P(3)", "expected (i32) => bool, found i32"),
      ("[1].P((x, y) => true)", "expected 1 argument, found 2"),
      ("[1].P(x => x)", "expected bool, found i32"),
      ("list::<int>().P(x => x)", "expected bool, found int"),
      ("[1].P(abs)", "cannot use `abs` as (i32) => bool"),
      ("[1].P((1) => true)", "this pattern can fail to match"),
      ("P", "needs a callback type"),
    ] {
      assert_body_error(&format!("let y = {};", body.replace('P', name)), message);
    }
    assert_body_error(
      &format!("let xs = [1]; let r: [int] = xs.{name}(bool);"),
      "expected [int], found [i32]",
    );
    assert_body_error(
      &format!("let {name} = true; [1].{name}(bool);"),
      "cannot call a value of type bool",
    );
    assert_body_error(
      &format!("let f: ([i32], (i32) => bool) => bool = {name};"),
      "expected bool, found [i32]",
    );
  }
}

#[test]
fn predicate_window_queries_retain_the_interval_until_collection() {
  assert_sequence_ops(
    include_str!("fixtures/predicate_windows.goo"),
    &[
      ("before", &["loop", "list", "loop", "item"]),
      ("after", &["loop", "list", "loop", "item"]),
      ("page", &["loop", "list", "loop", "item"]),
      ("picked", &["loop", "loop", "list", "loop", "item"]),
    ],
  );
  assert_sequence_ops(
    r#"
    pub fn size(n: i32) -> i32 { (0..n).drop_while(x => x < 3).len() }
    pub fn last_small(n: i32) -> Option<i32> { (0..n).take_while(x => x < 8).last() }
    "#,
    &[("size", &["loop"]), ("last_small", &["loop"])],
  );
}

#[test]
fn tuple_arguments_preserve_positions_types_and_diagnostic_ranges() {
  for (body, message, token) in [
    ("f(...);", "expected a tuple after `...`", "..."),
    ("f(...,3);", "expected a tuple after `...`", "..."),
    ("f(a: 1, ...p);", "positional arguments must precede", "..."),
    ("f(a: ...p);", "start of a positional argument", "..."),
    ("let x = [...p];", "start of a positional argument", "..."),
    ("let x = ...p;", "start of a positional argument", "..."),
    (
      "f(...());",
      "expected a tuple after `...`, found None",
      "...()",
    ),
    (
      "f(...[1,2]);",
      "expected a tuple after `...`, found [i32]",
      "...[1,2]",
    ),
    (
      "f(...3);",
      "expected a tuple after `...`, found i32",
      "...3",
    ),
    (
      "f(...0..2);",
      "expected a tuple after `...`, found range",
      "...0..2",
    ),
    ("f(...missing);", "unknown name", "missing"),
    ("f(...(1,));", "expected 2 arguments, found 1", "f(...(1,))"),
    ("f(...p, 3);", "expected 2 arguments, found 3", "f(...p, 3)"),
    ("f(...p, b: 1);", "already supplied positionally", "b"),
    (
      "f(...((1, 2),));",
      "expected 2 arguments, found 1",
      "f(...((1, 2),))",
    ),
    (
      "let x = (1, true); f(...x);",
      "expected i32, found bool",
      "...x",
    ),
    (
      "let x = (b\"a\",); edit(...x);",
      "expected bytearray, found bytes",
      "...x",
    ),
    ("f(..3);", "expected a lower bound", ".."),
    ("println(1...5);", "expected i32, found float", ".5"),
  ] {
    let source = format!(
      "fn f(a:i32,b:i32) {{}} fn edit(x:bytearray) {{}} fn main() {{ let p = (1,2); {body} }}"
    );
    let pkg = Package::single(source.clone());
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains(message), "{body} {}", pkg.render(&err));
    assert_eq!(&source[err.span.start..err.span.end], token, "{body}");
  }
}

#[test]
fn a_later_spread_or_guard_cannot_retype_an_earlier_argument() {
  for (body, error) in [
    (
      "let t:i32|None=1; println(t+1, ...if t is None {return;} else {(1,2)});",
      "invalid operands",
    ),
    (
      "let t:(i32,i32)|None=(1,2); println(...t, if t is None {return;} else {1});",
      "expected a tuple",
    ),
    (
      "let mut t:(i32,i32)|None=(1,2); println(if t is None {return;} else {1}, ...t);",
      "expected a tuple",
    ),
    (
      "let t:(i32,i32)|None=(1,2); println({ if t is None {return;}; 1 }, ...t);",
      "expected a tuple",
    ),
    (
      "let t:(i32,i32)|None=(1,2); println(true && (if t is None {return;} else {true}), ...t);",
      "expected a tuple",
    ),
    (
      "let x = loop { println({if false {break 1;} 3}, ...{if true {break 2n;}; (4,5)}); };",
      "expected i32, found int",
    ),
  ] {
    assert_body_error(body, error);
  }
}

#[test]
fn combined_spreads_share_the_expanded_type_limit() {
  assert_body_error(
    "let t = (1,) * 8193; println(...t, ...t);",
    "expanded type is too large",
  );
  assert_body_error(
    "let t = ([1],) * 4097; println(...t, ...t);",
    "expanded type is too large",
  );
}

#[test]
fn pairwise_requires_one_visible_iterable_with_a_common_element_type() {
  for (expression, message) in [
    ("pairwise()", "pairwise expects exactly one iterable"),
    ("[1,2].pairwise(1)", "pairwise expects exactly one iterable"),
    (
      "pairwise([1], [2])",
      "pairwise expects exactly one iterable",
    ),
    (
      "pairwise(xs: [1])",
      "named arguments require a declared function",
    ),
    ("pairwise::<int>([1])", "does not take type arguments"),
    ("pairwise(1)", "expected a sequence, found i32"),
    (
      "(1, true).pairwise()",
      "tuple fields must have the same type",
    ),
    ("[].pairwise()", "cannot infer the element type"),
    ("pairwise", "needs a callback type"),
    ("[1].pairwise", "no field `pairwise`"),
    ("[1,2].pairwise()[0].2", "no field `2`"),
    ("[1].pairwise().map(((x,y,z)) => y)", "tuple has 2 fields"),
  ] {
    assert_body_error(&format!("let y = {expression};"), message);
  }
  assert_body_error(
    "let f: ([i32]) => [i32] = pairwise;",
    "cannot use `pairwise`",
  );
  assert_body_error(
    "let xs = [1,2]; let p: [(int,int)] = xs.pairwise();",
    "found [(i32, i32)]",
  );
  assert_body_error(
    "let xs = [b\"a\"]; let p: [(bytearray,bytearray)] = pairwise(xs);",
    "found [(bytes, bytes)]",
  );
  assert_body_error(
    "let pairwise = true; [1,2].pairwise();",
    "cannot call a value of type bool",
  );
  assert_body_error(
    &format!("range(2){}.len();", ".pairwise()".repeat(14)),
    "expanded type is too large",
  );
}

#[test]
fn lazy_flat_map_keeps_range_sources_compact_and_checks_expanded_types() {
  use goolang::ir::{Inst, Op};

  fn check_body(code: &[Inst]) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::ListWithCapacity(_) | Op::ListWithPrefix(..) | Op::GrowList(..)) => {
          panic!("a lazy range group created a list");
        }
        Inst::If(_, yes, no) => {
          check_body(yes);
          check_body(no);
        }
        Inst::Loop(body) => check_body(body),
        _ => (),
      }
    }
  }
  let program = check(
    "
    use std::iter::cursor;
    pub fn prefix(n: i32) -> i32 {
      let stream = range(2147483647).cursor().flat_map(k => range(k));
      let mut total = 0;
      for x in stream.take(n) { total += x; }
      total
    }
    ",
  );
  for function in &program.functions {
    check_body(&function.body);
  }
  assert_body_error(
    &format!(
      "use std::iter::cursor; range(2){}.cursor().flat_map(n => [n]);",
      ".pairwise()".repeat(14)
    ),
    "expanded type is too large",
  );
}

#[test]
fn direct_pairwise_counts_and_loops_do_not_materialize_pairs_or_a_second_range() {
  use goo_runtime::Sequence;
  use goolang::ir::{Inst, Op};

  fn inspect(code: &[Inst], ranges: &mut usize) {
    for instruction in code {
      match instruction {
        Inst::Set(_, Op::Sequence(Sequence::Range, _)) => *ranges += 1,
        Inst::Set(_, Op::Pack(_) | Op::ListWithCapacity(_)) => panic!("unexpected collection"),
        Inst::If(_, yes, no) => {
          inspect(yes, ranges);
          inspect(no, ranges);
        }
        Inst::Loop(body) => inspect(body, ranges),
        _ => (),
      }
    }
  }
  let source = r#"
    pub fn count(n: i32) -> i32 { (0..n).pairwise().len() }
    pub fn gaps(n: i32) -> i32 {
      let mut total = 0;
      for (a, b) in pairwise(0..n) { total += b - a; }
      total
    }
  "#;
  assert_sequence_ops(source, &[("count", &[]), ("gaps", &["loop"])]);
  for function in check(source).functions.iter().filter(|f| f.public) {
    let mut ranges = 0;
    inspect(&function.body, &mut ranges);
    assert_eq!(ranges, 1, "{}", function.name);
  }
  assert_sequence_ops(
    include_str!("fixtures/pairwise.goo"),
    &[
      ("neighbors", &["list", "loop", "item"]),
      ("final_pairs", &["list", "loop", "item"]),
    ],
  );
}
#[test]
fn tuple_truth_requires_an_explicit_conversion() {
  for (statement, message) in [
    ("if (true,) {};", "expected bool, found (bool,)"),
    ("while (true,) { break; }", "expected bool, found (bool,)"),
    (
      "match 1 { n if (n > 0,) => {}, _ => {} };",
      "expected bool, found (bool,)",
    ),
    ("!(false,);", "expected bool, found (bool,)"),
    ("bool(([],));", "cannot infer the element type"),
    ("(false, 0).any();", "tuple fields must have the same type"),
    ("[(0, 0)].all(p => p);", "expected bool, found (i32, i32)"),
    ("let f: ((i32,)) => i32 = bool;", "expected i32, found bool"),
    ("let n: i32 = (true,).bool();", "expected i32, found bool"),
    (
      "let bool = 1; (true,).bool();",
      "cannot call a value of type i32",
    ),
    (
      "let xs: [i32 | (i32,)] = [0, (1,)]; xs.any();",
      "needs a predicate",
    ),
  ] {
    assert_body_error(statement, message);
  }
}

#[test]
fn tuple_reductions_can_skip_row_reads_only_without_a_predicate() {
  assert_sequence_ops(
    include_str!("fixtures/tuple_truth.goo"),
    &[("has_pair", &[]), ("every_pair", &[]), ("has_rows", &[])],
  );
  assert_sequence_ops(
    r#"
    pub fn seen(n: i32) -> bool { bool(range(n).pairwise()) }
    pub fn checked(n: i32) -> bool { range(n).pairwise().all(bool) }
    pub fn saved(n: i32) -> bool { let rows = range(n).pairwise(); rows.bool() }
    pub fn copied(n: i32) -> bool { bool(list(range(n).pairwise())) }
    "#,
    &[
      ("seen", &[]),
      ("checked", &["loop"]),
      ("saved", &["list", "loop", "item"]),
      ("copied", &["list", "loop", "item"]),
    ],
  );
}

#[test]
fn unzip_requires_one_fixed_tuple_type_and_checks_result_growth() {
  for (statement, message) in [
    ("unzip();", "expected 1 argument, found 0"),
    ("[(1, 2)].unzip(3);", "expected 1 argument, found 2"),
    ("unzip(1);", "expected a sequence, found i32"),
    ("[].unzip();", "cannot infer the element type"),
    (
      "zip().unzip();",
      "unzip requires tuple elements, found None",
    ),
    (
      "[[1], [2, 3]].unzip();",
      "unzip requires tuple elements, found [i32]",
    ),
    (
      r#"{"a": 1}.unzip();"#,
      "unzip requires tuple elements, found str",
    ),
    ("[(1, 2), (3, true)].unzip();", "expected i32, found bool"),
    (
      "((1, 2), (3, true)).unzip();",
      "tuple fields must have the same type",
    ),
    (
      "let xs: [(i32, i32) | i32] = [(1, 2)]; xs.unzip();",
      "unzip requires tuple elements",
    ),
    (
      "let (a, b) = zip([1]).unzip();",
      "tuple has 1 field, pattern has 2",
    ),
    (
      "let f = unzip;",
      "prelude function `unzip` needs a callback type",
    ),
    (
      "let f: ([(i32, str)]) => ([str], [i32]) = unzip;",
      "cannot use `unzip`",
    ),
    (
      "unzip::<i32>([(1, 2)]);",
      "`unzip` does not take type arguments",
    ),
    (
      "unzip(rows: [(1, 2)]);",
      "named arguments require a declared function",
    ),
    (
      "let unzip = true; [(1, 2)].unzip();",
      "cannot call a value of type bool",
    ),
  ] {
    assert_body_error(statement, message);
  }
  let fields = "i32,".repeat(8192);
  assert_body_error(
    &format!("let rows: [({fields})] = []; rows.unzip();"),
    "expanded type is too large",
  );
}

#[test]
fn unzip_builds_each_output_column_in_a_single_loop() {
  assert_sequence_ops(
    include_str!("fixtures/unzip.goo"),
    &[
      ("indices", &["list", "list", "loop", "item", "item"]),
      ("edges", &["list", "list", "loop", "item", "item"]),
      (
        "separate",
        &["list", "list", "list", "loop", "item", "item", "item"],
      ),
    ],
  );
}

#[test]
fn flatten_requires_an_iterable_at_both_levels() {
  for (statement, message) in [
    (
      "Result::<i32, str>::Ok(2).flatten();",
      "flatten requires a nested Result",
    ),
    ("flatten();", "expected 1 argument, found 0"),
    ("[[1]].flatten(1);", "expected 1 argument, found 2"),
    ("flatten(42);", "expected a sequence, found i32"),
    (
      "[1, 2].flatten();",
      "flatten requires iterable elements, found i32",
    ),
    (
      "zip().flatten();",
      "flatten requires iterable elements, found None",
    ),
    (
      "[(1, true)].flatten();",
      "tuple fields must have the same type",
    ),
    (
      r#"([1], ["a"]).flatten();"#,
      "tuple fields must have the same type",
    ),
    (
      "{1: [2]}.flatten();",
      "flatten requires iterable elements, found i32",
    ),
    ("[[], []].flatten();", "cannot infer the element type"),
    ("zip([], []).flatten();", "cannot infer the element type"),
    (
      "let xs: [str] | [i32] = [[], []].flatten();",
      "cannot infer the element type",
    ),
    ("let a: [str] = [[1]].flatten();", "expected str, found i32"),
    (
      "let f = flatten;",
      "prelude function `flatten` needs a callback type",
    ),
    (
      "let f: ([[i32]]) => [str] = flatten;",
      "cannot use `flatten`",
    ),
    (
      "let flatten = true; [[1]].flatten();",
      "cannot call a value of type bool",
    ),
    (
      "flatten::<i32>([[1]]);",
      "`flatten` does not take type arguments",
    ),
    (
      "flatten(rows: [[1]]);",
      "named arguments require a declared function",
    ),
  ] {
    assert_body_error(statement, message);
  }
}

#[test]
fn flatten_uses_one_fixed_list_for_tuples_and_grows_one_list_for_other_groups() {
  assert_sequence_ops(
    include_str!("fixtures/flatten.goo"),
    &[
      ("columns", &["list", "loop", "item", "item"]),
      ("adjacent", &["list", "loop", "item", "item"]),
      ("collect", &["list", "loop", "loop", "grow"]),
    ],
  );
}

#[test]
fn literal_exits_still_check_the_remaining_items_at_their_own_spans() {
  for (source, message, token) in [
    (
      "fn f() -> [i32] { [1, { return [4]; }, false] }",
      "expected i32, found bool",
      "false",
    ),
    (
      "fn f() -> [str] { [{ return []; }, 4] }",
      "expected str, found i32",
      "4",
    ),
    (
      "fn f() -> [int] { [{ return []; }, { return [true]; }] }",
      "expected int, found bool",
      "true",
    ),
    (
      "fn f() -> [[int]] { [[1], { return []; }, [true]] }",
      "expected int, found bool",
      "true",
    ),
    (
      r#"fn f() -> (i32, str) { ({ return (1, "b"); }, 3) }"#,
      "expected str, found i32",
      "3",
    ),
    (
      r#"fn f() -> set<i32> { {3, { return {1,}; }, "a"} }"#,
      "expected i32, found str",
      r#""a""#,
    ),
    (
      r#"fn f() -> dict<str, i32> { {"a": 1, { return {"c": 3}; }: 2, 4: 4} }"#,
      "expected str, found i32",
      "4",
    ),
    (
      r#"fn f() -> dict<str, i32> { {"a": 1, "b": { return {"c": 3}; }, "c": false} }"#,
      "expected i32, found bool",
      "false",
    ),
    (
      "fn f() -> i32 { let m = {{ return 1; }: 1, [2]: 2}; m.len() }",
      "is not an orderable scalar key",
      "[2]",
    ),
    (
      "fn f() -> dict<str, i32> { {{ return {}; }: bad()} }",
      "unknown function `bad`",
      "bad",
    ),
  ] {
    let error = Package::single(source).check().unwrap_err();
    assert!(error.message.contains(message), "{source}: {error:?}");
    assert_eq!(&source[error.span.start..error.span.end], token, "{source}");
  }
}

#[test]
fn a_trailing_exit_cannot_hide_the_type_of_a_literal_lookup() {
  for expr in [
    "[false, false, { continue; }][0]",
    "{0: false, 1: { break; }}[0]",
  ] {
    let body = format!("for i in 0..3 {{ let n: i32 = {expr}; }}");
    assert_body_error(&body, "expected i32, found bool");
  }
  assert_body_error(
    "let xs = {{ return; },};",
    "cannot infer a set element type when every element exits",
  );
  assert_body_error(
    "let xs = {{ return; }: 1};",
    "cannot infer a dictionary key type when every key exits",
  );
}

#[test]
fn loops_stop_after_one_iter_call_and_report_the_source() {
  for (decl, binding, error) in [
    ("", "", "expected a sequence, found Batch"),
    (
      "fn iter(b: Batch) -> Batch { b }",
      "",
      "`iter` must return an iterable, found Batch",
    ),
    (
      "impl Batch { fn iter(self) -> i32 { 1 } }",
      "",
      "`iter` must return an iterable, found i32",
    ),
    (
      "fn iter(b: Batch) -> (i32, bool) { (1, true) }",
      "",
      "tuple fields must have the same type",
    ),
    (
      "impl Batch { fn iter(self, n: i32) -> range { range(n) } } fn iter(b: Batch) -> [i32] { [1] }",
      "",
      "expected 1 argument, found 0",
    ),
    (
      "fn iter(b: Batch) -> [i32] { [1] }",
      "let iter = false;",
      "cannot call a value of type bool",
    ),
    (
      "",
      "let iter = (s: str) => [s];",
      "expected str, found Batch",
    ),
    (
      "",
      "{ let iter = (b: Batch) => [1]; }",
      "expected a sequence, found Batch",
    ),
  ] {
    for body in ["for x in input {}", "let result = [x for x in input];"] {
      let src = format!(
        "struct Batch {{}} {decl} fn main() {{ let input = Batch {{}}; {binding} {body} }}"
      );
      let diag = Package::single(&src).check().unwrap_err();
      assert!(diag.message.contains(error), "{diag:?} for {src}");
      assert_eq!(&src[diag.span.start..diag.span.end], "input");
    }
  }
  let src = "fn collect<S>(source: S) -> [i32] { [x for x in source] }";
  let error = Package::single(src).check().unwrap_err();
  assert!(
    error
      .message
      .contains("cannot iterate over type parameter `S`")
  );
  assert!(error.help.unwrap().contains("callback"));
}

#[test]
fn iteration_leaves_other_operations_and_the_underlying_traversal_intact() {
  let src = "struct Shift {} impl Shift { fn iter(self) -> range { 0..3 } }";
  for (expr, error) in [
    ("day[0]", "cannot index Shift"),
    ("day.sum()", "expected a sequence, found Shift"),
    ("[x for (x,y) in day]", "expected a tuple, found i32"),
  ] {
    let source = format!("{src} fn main() {{ let day = Shift {{}}; {expr}; }}");
    let diag = Package::single(source).check().unwrap_err();
    assert!(diag.message.contains(error), "{diag:?} for {expr}");
  }
  assert_sequence_ops(
    include_str!("fixtures/iterable.goo"),
    &[
      ("first_after", &["loop"]),
      ("select", &["list", "loop", "grow"]),
      ("handlers", &["list", "loop", "grow"]),
    ],
  );
}

#[test]
fn declared_parameters_reject_tests_mutation_and_mismatched_shapes() {
  for (src, expected, at) in [
    (
      "fn f(Option::Some(x): Option<i32>) {}",
      "this pattern can fail",
      "Option::Some(x)",
    ),
    (
      "fn f([x, ..]: [i32]) {}",
      "this pattern can fail",
      "[x, ..]",
    ),
    ("fn f((0, x): (i32, i32)) {}", "this pattern can fail", "0"),
    ("fn f(mut n: i32) {}", "parameters are immutable", "n"),
    (
      "fn f((x, ..mut tail): (i32, i32)) {}",
      "parameters are immutable",
      "tail",
    ),
    (
      "fn f((x, _): (i32, i32)) { x = 3; }",
      "cannot assign to immutable `x`",
      "x",
    ),
    (
      "fn f((a, b, c): (i32, i32)) {}",
      "tuple has 2 fields",
      "(a, b, c)",
    ),
    ("fn f((a, b): i32) {}", "expected a tuple", "(a, b)"),
    (
      "struct R { x: i32, y: i32 } fn f(R { x }: R) {}",
      "missing field `y`",
      "R { x }",
    ),
    ("fn f((x, y)) {}", "expected `:`", ")"),
    (
      "fn f((x, y): (i32, i32) = (1, true)) {}",
      "expected i32",
      "true",
    ),
    (
      "fn f(n: i32 = 0, (x, y): (i32, i32)) {}",
      "a required parameter cannot follow",
      "(x, y)",
    ),
    (
      "fn f(n: i32 = x, (x, y): (i32, i32) = (2, 3)) {}",
      "unknown name `x`",
      "x",
    ),
    (
      "fn f((x, y): (i32, i32) = (x, y)) {}",
      "unknown name `x`",
      "x",
    ),
  ] {
    let err = Package::single(src).check().unwrap_err();
    assert!(err.message.contains(expected), "{src} {err:?}");
    assert_eq!(&src[err.span.start..err.span.end], at, "{src}");
  }
}

#[test]
fn parameter_names_are_distinct_and_patterns_do_not_distinguish_overloads() {
  for (src, name, message) in [
    (
      "fn f(x @ (x, y): (i32, i32)) {}",
      "x",
      "duplicate parameter",
    ),
    (
      "fn f(pair @ (x, y): (i32, i32), x: i32) {}",
      "x",
      "duplicate parameter",
    ),
    (
      "fn f((a, b): (i32, i32), (b, c): (i32, i32)) {}",
      "b",
      "duplicate parameter",
    ),
    (
      "struct A {} impl A { fn f(self, (self, y): (i32, i32)) {} }",
      "self",
      "duplicate parameter",
    ),
    (
      "multi fn f((x, _): (i32, i32)) {} multi fn f((_, y): (i32, i32)) {}",
      "f",
      "duplicate overload",
    ),
  ] {
    let err = Package::single(src).check().unwrap_err();
    assert!(err.message.contains(message), "{src} {err:?}");
    let first = err.previous.unwrap();
    assert!(first.end <= err.span.start);
    assert_eq!(&src[first.start..first.end], name);
    assert_eq!(&src[err.span.start..err.span.end], name);
  }
}

#[test]
fn argument_labels_belong_to_whole_parameters() {
  for (pattern, hint) in [
    ("pair @ (x, y)", "`pair:`"),
    ("(x, y)", "positional argument"),
  ] {
    let src = format!("fn f({pattern}: (i32, i32)) {{}} fn main() {{ f(x: (1, 2)); }}");
    let err = Package::single(&src).check().unwrap_err();
    assert_eq!(err.message, "unknown argument `x` for `f`");
    assert_eq!(&src[err.span.start..err.span.end], "x");
    assert!(err.help.unwrap().contains(hint));
  }
  for (decl, call, message) in [
    (
      "fn f((x, y): (i32, i32), n: i32) {}",
      "f(n: 0)",
      "missing positional argument 1",
    ),
    (
      "fn f(_: i32, n: i32) {}",
      "f(n: 0)",
      "missing positional argument 1",
    ),
    (
      "fn f((x, y): (i32, i32)) {}",
      "f(...(1, 2))",
      "expected 1 argument, found 2",
    ),
    (
      "fn f((x, y): (i32, i32), n: i32 = 0) {}",
      "let g = f; g((1, 2))",
      "expected 2 arguments, found 1",
    ),
    (
      "struct A {} impl A { fn f(self, (x, y): (i32, i32), n: i32) {} }",
      "let a = A {}; a.f(n: 0)",
      "missing positional argument 1",
    ),
    (
      "struct A {} impl A { fn f<T>(self, ([..xs],): ([T],) = ([],)) {} }",
      "let a = A {}; a.f()",
      "cannot infer the type of omitted positional argument 1",
    ),
  ] {
    let src = format!("{decl} fn main() {{ {call}; }}");
    let err = Package::single(&src).check().unwrap_err();
    assert!(err.message.contains(message), "{src} {err:?}");
  }
}

#[test]
fn result_markers_require_a_parameter_list_type_and_block() {
  for (body, message, at) in [
    ("x -> i32 { x }", "needs a parameter list", "x"),
    (
      "(n: i32) -> { n }",
      "expected a lambda result type after `->`",
      "{",
    ),
    ("(n: i32) -> i32 n", "expected a block", "n"),
    ("(n: i32) -> i32 => n", "expected a block", "=>"),
    ("(n) -> i32 { n }", "cannot infer the type of `n`", "n"),
    ("(n: i32) -> Label { n }", "unknown type `Label`", "Label"),
    (
      "(n: i32 = 1) -> i32 { n }",
      "only declared function parameters",
      "=",
    ),
    (
      "((x, x): (i32, i32)) -> i32 { x }",
      "duplicate lambda parameter",
      "x",
    ),
    (
      "([x, ..]: [i32]) -> i32 { x }",
      "this pattern can fail",
      "[x, ..]",
    ),
  ] {
    let src = format!("fn main() {{ let f = {body}; }}");
    let err = Package::single(&src).check().unwrap_err();
    assert!(err.message.contains(message), "{src} {err:?}");
    assert_eq!(&src[err.span.start..err.span.end], at);
  }
}

#[test]
fn declared_results_constrain_the_body_and_must_agree_with_the_context() {
  for (body, message, at) in [
    (
      "let f = (n: i32) -> str { return n; };",
      "expected str, found i32",
      "n",
    ),
    (
      "let f = (n: i32) -> str { str(n); };",
      "expected str, found None",
      "{ str(n); }",
    ),
    (
      "let f = () -> i32 { return; };",
      "expected i32, found None",
      "return;",
    ),
    (
      "let f = () -> dict<str, int> {};",
      "expected dict<str, int>, found None",
      "{}",
    ),
    (
      "let f = (n: i32) -> int { n };",
      "expected int, found i32",
      "n",
    ),
    (
      "let f: (i32) => i32 = (x) -> int { int(x) };",
      "expected i32, found int",
      "int",
    ),
    (
      "let f: (i32) => int = (x: int) -> int { x };",
      "expected i32, found int",
      "x",
    ),
    (
      "let f = () -> (i32) => str { (n) -> i32 { n } };",
      "expected str, found i32",
      "i32",
    ),
    (
      "let f = (r: Option<i32>) -> Result<i32, str> { Result::Ok(r!) };",
      "cannot propagate i32 | None",
      "r!",
    ),
    (
      "let f = (r: Result<i32, i32>) -> Result<str, str> { Result::Ok(str(r!)) };",
      "cannot propagate Result",
      "r!",
    ),
    (
      "let f = () -> i32 { return 0; 1 };",
      "unreachable expression",
      "1",
    ),
    (
      "let mut n = 3; let f = () -> () { n += 1; };",
      "cannot assign to immutable",
      "n",
    ),
    (
      "loop { let f = () -> i32 { break; }; break; }",
      "loop control outside",
      "break;",
    ),
  ] {
    let src = format!("fn main() {{ {body} }}");
    let err = Package::single(&src).check().unwrap_err();
    assert!(err.message.contains(message), "{src} {err:?}");
    assert_eq!(&src[err.span.start..err.span.end], at, "{src}");
  }
}

#[test]
fn an_unconstrained_exit_points_to_the_lambda_result_syntax() {
  let pkg = Package::single("fn main() { let f = (n: i32) => { return n; }; }");
  let err = pkg.check().unwrap_err();
  assert!(err.message.contains("known"), "{err:?}");
  assert!(err.help.unwrap().contains("->"));
}

#[test]
fn the_function_type_limit_includes_the_declared_result() {
  let source = |width| {
    format!(
      "type Wide = ({}); fn f() {{ let identity = (x: Wide) -> Wide {{ x }}; }}",
      "i32, ".repeat(width),
    )
  };
  check(&source(8190));
  let err = Package::single(source(8191)).check().unwrap_err();
  assert!(err.message.contains("too large"), "{err:?}");
}

#[test]
fn using_requires_one_named_immutable_callback_in_the_optional_suffix() {
  for (params, message, at) in [
    ("using score: i32", "requires a function type", "i32"),
    ("using score: T", "requires a function type", "T"),
    ("using _: (T) => i32", "needs a callback name", "_"),
    ("using mut f: () => T", "parameters are immutable", "mut"),
    ("using f @ (x,): (T,)", "single callback name", "@"),
    (
      "using f: () => i32 = () => 1",
      "cannot also have a default",
      "=",
    ),
    (
      "using f: () => T, x: T",
      "a required parameter cannot follow",
      "x",
    ),
    ("x: T, using x: (T) => i32", "duplicate parameter", "x"),
  ] {
    let source = format!("fn call<T>({params}) {{}}");
    let err = Package::single(&source).check().unwrap_err();
    assert!(err.message.contains(message), "{source} {err:?}");
    assert_eq!(&source[err.span.start..err.span.end], at);
  }
  let pkg = Package::single("struct Row {} impl Row { fn check(using self) {} }");
  assert!(
    pkg
      .check()
      .unwrap_err()
      .message
      .contains("a receiver cannot")
  );
}

#[test]
fn contextual_lookup_requires_an_exact_reference_and_respects_shadowing() {
  for (helper, local, message) in [
    ("", "", "no callback `score` in scope"),
    (
      "fn score(n: i32) -> i32 { n }",
      "let score = false;",
      "found bool",
    ),
    (
      "fn score(n: i32) -> str { str(n) }",
      "",
      "found (i32) => str",
    ),
    ("fn score(n: str) -> i32 { 0 }", "", "found (str) => i32"),
    (
      "fn score(n: i32, k: i32 = 0) -> i32 { n + k }",
      "",
      "found (i32, i32) => i32",
    ),
    (
      "fn score(n: i32, using f: () => i32) -> i32 { f() } fn f() -> i32 { 1 }",
      "",
      "found (i32, () => i32) => i32",
    ),
  ] {
    for call in ["3.apply()", "apply(3)"] {
      let src = format!(
        "{helper} fn apply<T>(n: T, using score: (T) => i32) -> i32 {{ score(n) }}
        fn main() {{ {local} println({call}); }}"
      );
      let err = Package::single(&src).check().unwrap_err();
      assert!(err.message.contains(message), "{src} {err:?}");
      assert_eq!(&src[err.span.start..err.span.end], "apply");
    }
  }
}

#[test]
fn a_callback_method_blocks_fallback_and_needs_the_full_receiver_type() {
  for (extra, expected) in [
    ("fn score(self) -> str { \"wrong\" }", "found (Row) => str"),
    (
      "fn score(self, x: i32 = 1) -> i32 { x }",
      "found (Row, i32) => i32",
    ),
  ] {
    let source = format!(
      "struct Row {{}} impl Row {{ {extra} }}
      fn score(r: Row) -> i32 {{ 1 }}
      fn read<T>(x: T, using score: (T) => i32) -> i32 {{ x.score() }}
      fn main() {{ read(Row {{}}); }}"
    );
    let err = Package::single(&source).check().unwrap_err();
    assert!(err.message.contains(expected), "{source} {err:?}");
    check(&source.replace("read(Row {})", "read(Row {}, score)"));
  }
  for (row, value) in [
    (
      "struct Row {} impl Row { fn score(r: Row) -> i32 { 1 } }",
      "Row {}",
    ),
    ("struct Row { score: () => i32 }", "Row { score: () => 1 }"),
  ] {
    let src = format!(
      "{row} fn read<T>(x: T, using score: (T) => i32) -> i32 {{ x.score() }}
      fn main() {{ read({value}); }}"
    );
    let err = Package::single(src).check().unwrap_err();
    assert!(
      err.message.contains("no callback `score` in scope"),
      "{err:?}"
    );
  }
}

#[test]
fn lookup_cannot_choose_a_different_overload_or_satisfy_an_indirect_call() {
  let src = "
    fn one(n: i32) -> i32 { n }
    multi fn get(x: i32, using one: (i32) => i32) -> i32 { one(x) }
    multi fn get(x: i32, using two: (i32) => bool) -> i32 { 2 }
    fn main() { get(3); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(err.message.contains("ambiguous call"), "{err:?}");
  let src = src.replace(
    "get(x: i32, using one: (i32)",
    "get<T>(x: T, using one: (T)",
  );
  let err = Package::single(src).check().unwrap_err();
  assert!(
    err.message.contains("no callback `two` in scope"),
    "{err:?}"
  );
  let src = "
    fn one(n: i32) -> i32 { n }
    fn apply(x: i32, using one: (i32) => i32) -> i32 { one(x) }
    fn main() { let f = apply; f(3); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(
    err.message.contains("expected 2 arguments, found 1"),
    "{err:?}"
  );
}

#[test]
fn a_nullary_callback_can_infer_a_result_and_obeys_the_expansion_limit() {
  let src = "
    fn make() -> i32 { 3 }
    fn get<T>(using make: () => T) -> T { make() }
    fn main() { let x = get(); }
  ";
  check(src);
  check(&src.replace("let x =", "let x: i32 ="));
  check(&src.replace("get();", "get::<i32>();"));

  let src = format!(
    "type Row = ({});
    fn copy<T>(x: T, using dup: (T) => T) -> T {{ dup(x) }}
    fn duplicate(x: Row) -> Row {{ copy(x) }}",
    "i32,".repeat(8191)
  );
  let err = Package::single(src).check().unwrap_err();
  assert!(
    err.message.contains("expanded type is too large"),
    "{err:?}"
  );
}

#[test]
fn a_missing_callback_result_still_checks_lookup_and_inputs_at_the_call() {
  let project = "fn run<X, Y>(n: X, using key: (X) => Y) -> Y { key(n) }";
  for (declaration, local, expected) in [
    ("", "", "no callback `key` in scope"),
    (
      "fn key(x: i32) -> i32 { x }",
      "let key = false;",
      "expected (i32) => _ for `using key`, found bool",
    ),
    ("fn key(x: str) -> i32 { 0 }", "", "found (str) => i32"),
    (
      "fn key(x: i32, n: i32 = 1) -> i32 { x + n }",
      "",
      "found (i32, i32) => i32",
    ),
    (
      "fn key<T>(x: i32) -> [T] { [] }",
      "",
      "no matching reference to `key`",
    ),
  ] {
    let src = format!("{project} {declaration} fn main() {{ {local} println(3.run()); }}");
    let err = Package::single(&src).check().unwrap_err();
    assert!(err.message.contains(expected), "{src} {err:?}");
    assert_eq!(&src[err.span.start..err.span.end], "run");
  }
  check(&format!(
    "{project} fn key<T>(x: i32) -> [T] {{ [] }}
    fn main() {{ let items: [i32] = run(3); }}"
  ));
}

#[test]
fn inferring_a_callback_result_cannot_overwrite_existing_evidence() {
  for (src, expected) in [
    (
      "
      fn make() -> i32 { 1 }
      fn run<T>(using make: () => T) -> T { make() }
      fn main() { let x: str = run(); }
    ",
      "expected () => str for `using make`",
    ),
    (
      "
      fn a(x: i32) -> str { str(x) }
      fn b(x: i32) -> i32 { x }
      fn go<T, U>(x: T, using a: (T) => U, using b: (T) => U) -> U { a(x) }
      fn main() { go(3); }
    ",
      "expected (i32) => str for `using b`",
    ),
    (
      "
      fn run<T, U>(n: T, using dup: (T) => (U, U)) -> U { dup(n).0 }
      fn dup(n: i32) -> (i32, str) { (n, str(n)) }
      fn main() { run(3); }
    ",
      "result (i32, str) does not match",
    ),
  ] {
    let err = Package::single(src).check().unwrap_err();
    assert!(err.message.contains(expected), "{src} {err:?}");
  }
}

#[test]
fn a_cycle_of_callbacks_needs_a_starting_type() {
  let src = "
    fn a(n: i32) -> str { str(n) }
    fn b(s: str) -> i32 { s.len() }
    fn go<A, B>(x: i32, using a: (A) => B, using b: (B) => A) -> i32 { x }
    fn main() { println(go(0)); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(
    err
      .message
      .contains("cannot infer the type of omitted argument `a`")
  );
  check(&src.replace("go(0)", "go(0, a)"));
  check(&src.replace("go(0)", "go::<i32, str>(0)"));
  check(
    &src
      .replace("go<A, B>(x: i32", "go<A, B>(x: A")
      .replace("-> i32 { x }", "-> i32 { 1 }"),
  );
}

#[test]
fn callback_evidence_cannot_choose_between_call_layouts() {
  let src = "
    multi fn f<T>(x: i32, using choose: (i32) => T) -> T { choose(x) }
    multi fn f(x: str) -> str { x }
    fn choose(x: i32) -> i32 { x }
    fn main() { println(f(3)); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(err.message.contains("no matching overload of `f`"));
  check(&src.replace("f(3)", "f(3, choose)"));
  check(&src.replace("f(3)", "f::<i32>(3)"));
}

#[test]
fn a_missing_lambda_input_can_point_to_a_failed_callback_lookup() {
  let run = "fn run<S, T, R>(f: (T) => R, value: S, using key: (S) => T) -> R { f(key(value)) }";
  for (declaration, local, call, expected, part) in [
    (
      "",
      "",
      "run(n => n, 3)",
      "no callback `key` in scope",
      "run",
    ),
    (
      "",
      "",
      "run(((x, y)) => x + y, 3)",
      "no callback `key` in scope",
      "run",
    ),
    (
      "",
      "let key = 1;",
      "run(n => n, 3)",
      "for `using key`, found i32",
      "run",
    ),
    (
      "fn key(x: str) -> i32 { 1 }",
      "",
      "run(n => n, 3)",
      "found (str) => i32",
      "run",
    ),
    (
      "fn key(x: i32) -> i32 { x }",
      "",
      "run((n: str) => n, 3)",
      "expected (i32) => str",
      "run",
    ),
    (
      "fn key(x: i32) -> i32 { x }",
      "",
      "run(n => unknown(n), 3)",
      "unknown function `unknown`",
      "unknown",
    ),
  ] {
    let src = format!("{run} {declaration} fn main() {{ {local} {call}; }}");
    let error = Package::single(&src).check().unwrap_err();
    assert!(error.message.contains(expected), "{src} {error:?}");
    assert_eq!(&src[error.span.start..error.span.end], part);
  }
}

#[test]
fn a_lambda_does_not_create_evidence_for_an_unseeded_cycle() {
  let src = "
    fn key(x: i32) -> str { str(x) }
    fn length(s: str) -> i32 { s.len() }
    fn run<S, T>(f: (T) => i32, using key: (S) => T, using length: (T) => S) -> i32 { 1 }
    fn main() { println(run(n => n.len())); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(err.message.contains("cannot infer the type of `n`"));
  check(&src.replace("n =>", "(n: str) =>"));
  check(&src.replace("run(n", "run::<i32, str>(n"));
}

#[test]
fn callback_inputs_do_not_choose_the_enclosing_overload() {
  let src = "
    fn key(x: i32) -> str { str(x) }
    multi fn run<S, T>(x: S, f: (T) => i32, using key: (S) => T) -> i32 { f(key(x)) }
    multi fn run(x: str, f: (i32) => i32) -> i32 { f(x.len()) }
    fn main() { println(run(3, n => n.len())); }
  ";
  let err = Package::single(src).check().unwrap_err();
  assert!(
    err.message.contains("cannot infer the type of `n`"),
    "{err:?}"
  );
  check(&src.replace("run(3", "run::<i32, str>(3"));
}

#[test]
fn wide_contextual_lambdas_share_one_input_preview() {
  let fields = (0..512)
    .map(|i| format!("x{i}"))
    .collect::<Vec<_>>()
    .join(",");
  let params = vec!["T"; 512].join(",");
  let values = vec!["x"; 512].join(",");
  check(&format!(
    "
    fn seed() -> i32 {{ 1 }}
    fn run<T, R>(f: ({params}) => R, using seed: () => T) -> R {{
      let x = seed();
      f({values})
    }}
    fn main() {{
      let n = run(if true {{ ({fields}) => x0 }} else {{ ({fields}) => x511 }});
      println(n);
    }}
  "
  ));
}
