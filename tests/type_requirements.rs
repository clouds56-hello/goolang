//! RFC 0294. Check contracts before linking and after specialization.

use goolang::{Package, ir::Program, python, wasm};

fn check(source: &str) -> Program {
  let package = Package::single(source);
  package
    .check()
    .unwrap_or_else(|e| panic!("{}", package.render(&e)))
}

fn reject(source: &str, expected: &str) {
  let pkg = Package::single(source);
  let error = pkg.check().expect_err(source);
  assert!(
    error.message.contains(expected),
    "{source}\n{}",
    pkg.render(&error)
  );
}

#[test]
fn public_contracts_include_signatures_bodies_and_calls_even_without_live_code() {
  let program = check(
    r#"
    pub fn front<A>(items: [A]) -> bool { middle(items[0]) }
    fn middle<T>(key: T) -> bool { local(key) }
    fn local<K>(key: K) -> bool {
      let d: dict<K, bool> = {};
      key in d
    }
    fn read<Key, Value>(items: dict<Key, [Value]>, key: Key) -> [Value] { items[key] }
    fn result<K, V>() -> dict<K, V> { {} }
    fn explicit<A, B>(x: A, y: B) where set<A>, dict<B, [A]>, {}
    fn both<A, B>(x: A, y: B) where set<A> { let _ = {y: x}; }
    fn plain<V>(x: dict<str, V>) {}
  "#,
  );
  assert!(program.functions.is_empty());
  assert!(
    program
      .type_requirements
      .iter()
      .all(|c| c.function.is_none())
  );
  let get = |name: &str| {
    program
      .type_requirements
      .iter()
      .find(|c| c.name == name)
      .unwrap()
  };
  assert_eq!(
    get("front").signature,
    "pub fn front<A>(items: [A]) -> bool where dict<A, bool>"
  );
  assert_eq!(get("middle").inferred, ["dict<T, bool>"]);
  assert_eq!(get("local").inferred, ["dict<K, bool>"]);
  assert_eq!(get("read").inferred, ["dict<Key, [Value]>"]);
  assert_eq!(get("result").inferred, ["dict<K, V>"]);
  assert_eq!(get("explicit").declared, ["set<A>", "dict<B, [A]>"]);
  assert!(get("explicit").inferred.is_empty());
  assert_eq!(get("both").declared, ["set<A>"]);
  assert_eq!(get("both").inferred, ["dict<B, A>"]);
  assert!(program.type_requirements.iter().all(|c| c.name != "plain"));
}

#[test]
fn linked_contracts_distinguish_overloads_and_skip_unreachable_bodies() {
  let program = check(
    r#"
    struct Index<K> { contents: dict<K, bool> }
    fn dropped<K>(key: K) where set<K> {}
    multi fn pick<T>(key: T) -> bool where set<T> { true }
    multi fn pick<T>(xs: [T], key: T) -> bool { key in dict::fromkeys(xs, true) }
    fn main() { println(pick(1), pick(["a", "b"], "a")); }
    "#,
  );
  assert_eq!(program.type_requirements.len(), 4);
  for contract in &program.type_requirements {
    if contract.name == "pick" {
      let function = &program.functions[contract.function.unwrap()];
      assert_eq!(function.name, "pick");
      if contract.declared.is_empty() {
        assert_eq!(contract.inferred, ["dict<T, bool>"]);
        assert_eq!(function.params.len(), 2);
      } else {
        assert_eq!(contract.declared, ["set<T>"]);
        assert_eq!(function.params.len(), 1);
      }
    } else {
      assert!(contract.function.is_none());
    }
  }
}

#[test]
fn require_keys_at_concrete_uses_including_unused_bodies_and_references() {
  for source in [
    "fn f<T>(k: T) where dict<T, bool> {} fn bad() { f([0]); }",
    "fn f<T>(k: T) { let d = {k: 1}; } fn bad() { let x = f::<[i32]>; }",
    "fn f<T>(k: T) { let d = {k: 1}; } fn bad() { let x: ([i32]) => () = f; }",
    "fn f<T>(k: T) { set([k]); } fn g<U>(x: U) { f(x); } fn bad() { g([0]); }",
    "fn f<T>(k: T) { frozenset([k]); } fn bad() { f(1j); }",
    "fn f<T>(k: T) { dict::fromkeys([k]); } fn bad() { f((1, 2)); }",
    "fn f<T>(k: T) { let xs = {k: true}; } fn bad<K>(x: K) { f([x]); }",
    "fn f<T>(k: T, b: bool = k in {k,}) {} fn bad() { f([0], true); }",
    "fn f<T>(k: T) { let g = () => k in {k,}; } fn bad() { f([0]); }",
    "fn f<K>() -> dict<K, bool> { {} } fn bad() { f::<[i32]>(); }",
    "fn f<K>(k: K) { let d: dict<[K], bool> = {}; }",
    "fn f<K>(k: K) where dict<[K], bool> {}",
    "fn f<T>() {} fn g<K>(k: K) { f::<dict<K, i32>>(); } fn bad() { g([1]); }",
  ] {
    reject(source, "orderable scalar key");
  }
  reject(
    "fn f<K>() where dict<K, bool> {} fn bad() { f(); }",
    "cannot infer the key type",
  );
  reject("fn f<K>() where dict<Missing, K> {}", "unknown type");
  reject("fn f<K>() where dict<K> {}", "expects 2 type arguments");
  reject("fn f<K>() where {}", "expected");
}

#[test]
fn a_call_error_points_to_the_use_and_identifies_the_substituted_requirement() {
  let source = r#"
    fn helper<K>(x: K) { let d = {x: true}; }
    fn outer<A>(x: A) { helper(x); }
    fn bad() { outer([1]); }
  "#;
  let diagnostic = Package::single(source).check().unwrap_err();
  assert_eq!(&source[diagnostic.span.start..diagnostic.span.end], "outer");
  assert!(diagnostic.help.unwrap().contains("dict<[i32], bool>"));
}

#[test]
fn key_diagnostics_use_the_callers_parameter_names_and_type_spans() {
  for (usage, location) in [
    ("fn f<Row>(other: bool, d: Index<[Row]>) {}", "Index<[Row]>"),
    ("fn f<Row>() -> Index<[Row]> { loop {} }", "Index<[Row]>"),
    ("fn f<Row, R: Read<[Row]>>(r: R) {}", "Read<[Row]>"),
    ("struct Page<Row> { data: Index<[Row]> }", "Index<[Row]>"),
    ("fn f<Row>() where Index<[Row]> {}", "Index<[Row]>"),
    ("fn f<Row>(x: Row) { inner([x]); }", "inner"),
  ] {
    let source = format!(
      r#"
      struct Index<K> {{ entries: dict<K, bool> }}
      interface Read<K> {{ fn read(self) -> Index<K>; }}
      fn inner<K>(k: K) {{ let data = {{k: true}}; }}
      {usage}
    "#
    );
    let error = Package::single(&source).check().unwrap_err();
    assert_eq!(&source[error.span.start..error.span.end], location);
    assert!(error.message.starts_with("[Row]"), "{error:?}");
    assert!(error.help.unwrap().contains("dict<[Row], bool>"));
  }
  for body in [
    "let d: dict<[Key], bool> = {};",
    "let d = dict::<[Key], bool>();",
    "let d = {[key]: true};",
    "let d = set([[key]]);",
  ] {
    reject(&format!("fn f<Key>(key: Key) {{ {body} }}"), "[Key]");
  }
}

#[test]
fn data_requirements_follow_fields_variants_interfaces_defaults_and_aliases() {
  let types = r#"
    type Flip<A, B> = Index<B, A>;
    struct Page<T> { next: Option<Page<T>>, data: Payload<T> }
    enum Payload<X> { Empty, Items(Flip<[X], X>) }
    interface Reader<K> { fn load(self) -> Page<K>; }
    struct Index<K, V> { data: dict<K, V> }
    impl<K, V> Index<K, V> { fn count() -> i32 { 0 } }
  "#;
  let program = check(types);
  for name in ["Flip", "Page", "Payload", "Reader", "Index", "Index::count"] {
    let contract = program
      .type_requirements
      .iter()
      .find(|c| c.name == name)
      .unwrap();
    assert_eq!(contract.inferred.len(), 1, "{contract:?}");
  }
  for usage in [
    "type Bad = Index<[i32], str>;",
    "fn bad(x: [Option<Reader<[int]>>]) {}",
    "fn bad(x: Flip<str, complex>) {}",
    "fn bad(x: Page<[str]>) {}",
    "fn bad() { let x = Payload::<[str]>::Empty; }",
    "fn bad() { let x = Flip::<bool, [str]>::count; }",
    "fn bad() { Index::<[i32], str>::count(); }",
    "struct Bad<T = Page<[int]>> { item: T }",
    "struct Bad<T = [int]> { item: Page<T> }",
    "struct Bad<T> { value: Page<[T]> }",
    "fn bad<T>(v: T) where Page<T> {} fn use_bad() { bad([1]); }",
  ] {
    reject(&format!("{types}\n{usage}"), "orderable scalar key");
  }
  check(&format!(
    r#"{types}
    struct Choice<T, K = T> {{ data: Index<K, T> }}
    fn ok(x: Flip<[int], str>, y: Choice<str>, z: Choice<[int], int>) {{}}
  "#
  ));
}

#[test]
fn key_eligibility_does_not_grant_comparison_or_change_overload_selection() {
  reject(
    "fn f<T>(x: T, y: T) -> bool where set<T> { x < y }",
    "invalid operands",
  );
  reject(
    "fn f<T>(xs: [T]) where dict<T, bool> { sorted(xs); }",
    "orderable scalar key",
  );
  let program = check(
    r#"
    multi fn flag<T>(v: T) -> bool { v in {v,} }
    multi fn flag(v: [i32]) -> bool { false }
    fn select(xs: [i32]) -> bool { flag(xs) }
    fn main() { println(select([1])); }
  "#,
  );
  assert_eq!(program.type_requirements.len(), 1);
  assert_eq!(program.type_requirements[0].name, "flag");
}

#[test]
fn mutual_recursion_and_value_growth_have_finite_contracts() {
  let source = r#"
    fn a<K, V>(k: K, v: V, n: i32) -> bool {
      if n == 0 { k in {k: v} } else { b([v], k, n - 1) }
    }
    fn b<X, Y>(x: X, y: Y, n: i32) -> bool { a(y, x, n) }
  "#;
  let program = check(source);
  assert_eq!(program.type_requirements.len(), 2);
  assert_eq!(program.type_requirements[0].inferred, ["dict<K, V>"]);
  assert_eq!(program.type_requirements[1].inferred, ["dict<Y, X>"]);
  reject(
    &format!("{source} fn bad() {{ b(4, [1], 2); }}"),
    "orderable scalar key",
  );
}

#[test]
fn long_call_chains_propagate_requirements_without_recursing_through_bodies() {
  let mut source = String::new();
  for i in 0..1024 {
    source.push_str(&format!("fn step_{i}<T>(x: T) {{ step_{}(x); }}\n", i + 1));
  }
  source.push_str("fn step_1024<T>(x: T) { let d = {x: true}; }");
  let program = check(&source);
  assert_eq!(program.type_requirements.len(), 1025);
  source.push_str("fn bad() { step_0([0]); }");
  reject(&source, "orderable scalar key");
}

#[test]
fn collecting_a_key_requirement_does_not_expand_unbounded_value_types() {
  let mut source = String::new();
  for i in 0..160 {
    source.push_str(&format!(
      "fn f{i}<K, V>(k: K, v: V) {{ f{}(k, [v]); }}\n",
      i + 1
    ));
  }
  source.push_str("fn f160<K, V>(k: K, v: V) { let d = {k: v}; }");
  source.push_str("fn main() { f0(1, 2); }");
  let program = check(&source);
  let first = program
    .type_requirements
    .iter()
    .find(|c| c.name == "f0")
    .unwrap();
  assert_eq!(first.inferred, ["dict<K, None>"]);
  source.push_str("fn bad() { f0([1], 2); }");
  reject(&source, "orderable scalar key");
}

#[test]
fn inferred_and_written_requirements_emit_the_same_artifacts() {
  let compile = |clause: &str| {
    let program = check(&format!(
      r#"
      fn lookup<K>(key: K) -> bool {clause} {{ let d = {{key: true}}; d[key] }}
      fn main() {{ println(lookup(3), lookup("x")); }}
    "#
    ));
    assert_eq!(
      program
        .functions
        .iter()
        .filter(|f| f.name == "lookup")
        .count(),
      1
    );
    let mut result = vec![wasm::emit(&program).unwrap()];
    for version in [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ] {
      result.push(python::emit_for(&program, version).unwrap());
    }
    result
  };
  assert!(compile("") == compile("where dict<K, bool>"));
}

#[test]
fn a_dictionary_placeholder_can_become_a_callers_type_parameter() {
  let source = r#"
    pub fn outer<T>(t: T) -> bool { inner(t) }
    fn inner<K>(x: K) -> bool {
      let mut seen: dict<_, bool> = {};
      for item in [x] { seen[item] = true; }
      seen[x]
    }
    fn main() { println(outer("goo"), outer(42)); }
  "#;
  let program = check(source);
  assert_eq!(program.type_requirements[0].inferred, ["dict<K, bool>"]);
  assert_eq!(program.type_requirements[1].inferred, ["dict<T, bool>"]);
  reject(
    &format!("{source} fn bad() {{ outer([1]); }}"),
    "orderable scalar key",
  );
  for spelling in [
    ": dict<K, bool> = {}",
    " = dict::<_, bool>()",
    ": dict<_, bool> = dict()",
  ] {
    let other = check(&source.replace(": dict<_, bool> = {}", spelling));
    assert!(wasm::emit(&program).unwrap() == wasm::emit(&other).unwrap());
    for version in [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ] {
      assert!(
        python::emit_for(&program, version).unwrap() == python::emit_for(&other, version).unwrap()
      );
    }
  }
}

#[test]
fn only_direct_uses_of_the_same_local_can_fill_a_dictionary_column() {
  for body in [
    "",
    "let _ = d.len();",
    "let mut d: dict<i32, bool> = {}; d[1] = true;",
    "if true { let mut d: dict<i32, bool> = {}; d[1] = true; }",
    "for d in [{1: true}] { let _ = d[1]; }",
    "let lookup = (x: i32) => d[x];",
    "let get = (other: dict<str, bool>, x: i32) => x; let _ = d.get(7);",
  ] {
    let source = format!("fn f<K>(k: K) {{ let mut d: dict<_, bool> = {{}}; {body} }}");
    let err = Package::single(&source).check().expect_err(&source);
    assert_eq!(&source[err.span.start..err.span.end], "_");
    assert!(
      err.message.contains("cannot infer this type argument"),
      "{err:?}"
    );
  }
  let source = "fn f() { let d: dict<_, _> = {}; let b = 1 in d; }";
  let err = Package::single(source).check().unwrap_err();
  assert_eq!(err.span.start, source.find("_>").unwrap());
  reject(
    "fn get(d: dict<str, bool>, x: i32) {} fn f() { let d: dict<_, bool> = {}; d.get(7); }",
    "cannot infer this type argument",
  );
  reject(
    "fn f(x: i32) { let mut d = dict(); d[x] = true; }",
    "cannot infer the type of empty dict",
  );
}

#[test]
fn dictionary_columns_stay_fixed_after_local_inference() {
  for (source, expected) in [
    ("fn f() { let d: dict<_, bool> = {1: 1}; }", "expected bool"),
    (
      "fn f() { let d: dict<_, bool> = [1]; }",
      "expected a dictionary",
    ),
    (
      "fn f() { let mut d: dict<_, bool> = {}; d[1] = true; d[\"a\"] = false; }",
      "expected i32",
    ),
    (
      "fn f() { let mut d: dict<_, bool> = {}; d[[1]] = true; }",
      "orderable scalar key",
    ),
    (
      "fn f<_>(x: _) { let d: dict<_, bool> = {}; } fn bad() { f([1]); }",
      "orderable scalar key",
    ),
    ("fn f(d: dict<_, bool>) {}", "whole type argument"),
    (
      "fn f() { let d: dict<_, Option<_>> = {1: Option::Some(1)}; }",
      "whole type argument",
    ),
    (
      "fn f() { let d: dict<_> = {}; }",
      "expects 2 type arguments",
    ),
  ] {
    reject(source, expected);
  }
}
