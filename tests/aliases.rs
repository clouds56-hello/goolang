use goolang::{Package, Source, python, wasm};

#[test]
fn alias_errors_preserve_definition_and_application_rules() {
  for (source, message) in [
    (
      "type Pair<T> = (T, T); type Bad = Pair;",
      "expects 1 type arguments",
    ),
    (
      "type Pair<T> = (T, T); type Bad = Pair<bool, i32>;",
      "expects 1 type arguments",
    ),
    ("type Pair<T, T> = (T, T);", "duplicate type parameter"),
    ("type Bad<T> = [i32];", "unused alias parameter `T`"),
    ("type Bad<T, U> = (T, T);", "unused alias parameter `U`"),
    (
      "type Other = bool; type Bad<Other> = Other;",
      "shadows a package type",
    ),
    ("type Bad<int> = int;", "shadows a package type"),
    ("type Bad<T> = T<i32>;", "expects 0 type arguments"),
    ("type Bad<T> = Missing<T>;", "unknown type `Missing`"),
    (
      "type Loop<T> = [Loop<T>];",
      "type alias cycle: Loop -> Loop",
    ),
    (
      "type M<K> = dict<K, i32>; type Bad = M<[bool]>;",
      "orderable scalar key",
    ),
    (
      "type M<K> = dict<K, i32>; fn f<K>(m: M<K>) {}",
      "orderable scalar key",
    ),
    ("type M<T> = dict<[T], i32>;", "orderable scalar key"),
    (
      "type S<T> = set<T>; type Bad = S<complex>;",
      "orderable scalar key",
    ),
    ("type M<T> = T | None; fn f<T>(x: M<T>) {}", "concrete type"),
    (
      "type M<T> = T | None; struct Bad<T> { x: [M<T>] }",
      "concrete type",
    ),
    (
      "type Index<T> = dict<str, T>; fn f(x: Index<str, i32>) {}",
      "expects 1 type arguments",
    ),
    (
      "type C<T> = Result<T, str>; fn f() { let v: C<int> = C::Err(3); }",
      "expected str, found i32",
    ),
    (
      "type C<T> = Result<T, str>; fn f() { let v = C::Err(3); }",
      "expected str, found i32",
    ),
    (
      "type C<T> = Result<T, str>; fn f() { let v = C::Err(\"error\"); }",
      "cannot infer all type arguments",
    ),
    (
      "struct Two<A, B> { x: A, y: B } type Diag<T> = Two<T, T>; fn f() { Diag { x: true, y: 3 }; }",
      "expected bool, found i32",
    ),
    (
      "struct Two<A, B> { x: A, y: B } type Diag<T> = Two<T, T>; fn f(v: Two<i32, str>) { let Diag { .. } = v; }",
      "cannot unpack",
    ),
    (
      "type Pair<T> = (T, T); multi fn f(p: Pair<int>) {} multi fn f(p: (int, int)) {}",
      "duplicate overload",
    ),
  ] {
    let pkg = Package::single(source);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "expected {message} in {source}: {}",
      pkg.render(&err)
    );
  }
}

#[test]
fn transparent_aliases_emit_identical_code_to_their_expansions() {
  fn compile(text: &str) -> Vec<Vec<u8>> {
    let pkg = Package::single(text);
    let p = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    let mut artifacts = vec![wasm::emit(&p).unwrap()];
    for version in [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ] {
      artifacts.push(python::emit_for(&p, version).unwrap());
    }
    artifacts
  }

  let named = compile(
    "type Pair<T> = (T, T);
    type ByName<V> = dict<str, Pair<V>>;
    type Checked<T> = Result<T, str>;
    pub fn lookup_total(d: ByName<int>, name: str) -> Checked<int> {
      if let Option::Some((a, b)) = d.get(name) {
        Checked::Ok(a + b)
      } else {
        Checked::Err(name)
      }
    }",
  );
  let expanded = compile(
    "pub fn lookup_total(d: dict<str, (int, int)>, name: str) -> Result<int, str> {
      if let Option::Some((a, b)) = d.get(name) {
        Result::Ok(a + b)
      } else {
        Result::Err(name)
      }
    }",
  );
  for (i, (a, b)) in named.iter().zip(expanded).enumerate() {
    assert!(a == &b, "alias changed emitted artifact {i}");
  }
}

#[test]
fn alias_order_and_expansion_limits_apply_across_files() {
  let mut pkg = Package::single("type A<T> = types::B<[T]>;");
  pkg.sources.push(Source {
    path: "types.goo".into(),
    text: "type B<T> = main::A<(T, T)>;".to_owned(),
  });
  for _ in 0..2 {
    let err = pkg.check().unwrap_err();
    assert_eq!(err.message, "type alias cycle: A -> B -> A");
    assert!(pkg.render(&err).contains("types.goo"));
    pkg.sources.reverse();
  }
  let mut code = "type A0<T> = (T, T);".to_owned();
  for i in 1..=40 {
    code.push_str(&format!("type A{i}<T> = A{}<A{}<T>>;", i - 1, i - 1));
  }
  let err = Package::single(code).check().unwrap_err();
  assert_eq!(err.message, "expanded type is too large");
}

#[test]
fn a_union_alias_needs_consistent_fixed_arguments() {
  for (owner, value) in [
    ("Either", "union"),
    ("Either::<str, bool>", "union"),
    ("Either::<int, int>", "union"),
    ("Either::<int, bool>", "union"),
    ("Either::<int, bool>", "single"),
    ("Either::<i32, i32>", "union"),
  ] {
    let pkg = Package::single(format!(
      r#"
      struct Row<T> {{ v: T }}
      type Either<A, B> = Row<A | B>;
      impl<T> Row<T> {{
        fn pair<U>(self, x: U) -> (T, U) {{ (self.v, x) }}
      }}
      fn f(union: Row<str | int>, single: Row<int>) {{
        {owner}::pair({value}, false);
      }}
      "#
    ));
    let e = pkg.check().unwrap_err();
    assert!(
      if owner == "Either" {
        e.message.contains("no matching overload")
      } else {
        e.message.starts_with("expected Row<")
      },
      "{owner} {value}: {}",
      pkg.render(&e)
    );
  }
}
