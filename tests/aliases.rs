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
      "type M<K> = dict<K, i32>; fn f<K>(m: M<K>) {} fn g() { f::<[bool]>({}); }",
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

#[test]
fn type_defaults_report_the_invalid_parameter_or_application() {
  for (src, expected, at) in [
    (
      "type Bad<K = str, V> = (K, V);",
      "required type parameter cannot follow",
      "V",
    ),
    (
      "struct Bad<K = K> { key: K }",
      "default cannot refer to `K`",
      "K",
    ),
    (
      "enum Bad<T = Option<U>, U = str> { Row(T, U) }",
      "default cannot refer to `U`",
      "U",
    ),
    (
      "type Bad<T = Missing> = T;",
      "unknown type `Missing`",
      "Missing",
    ),
    ("type Bad<T = Bad> = T;", "type default cycle", "Bad"),
    (
      "struct A<T = B> {} enum B<U = A> { Empty }",
      "type default cycle",
      "A",
    ),
    (
      "type Id<T = str, V = T> = V;",
      "unused alias parameter",
      "T",
    ),
    (
      "type Pair<K, V = K> = (K, V); type Bad = Pair;",
      "expects 1 to 2 type arguments",
      "Pair",
    ),
    (
      "enum Row<A, B = [A]> { Y } fn f() { let x = Row::<i32, str, i32>::Y; }",
      "expects 1 to 2 type arguments",
      "Row",
    ),
    (
      "type Short<A, B = A> = dict<B, A>; type Bad = Short<[str]>;",
      "orderable scalar key",
      "Short<[str]>",
    ),
    (
      "type Reply<T, E = str> = Result<T, E>; fn f() { let x = Reply::<_>::Err(\"bad\"); }",
      "cannot infer this type argument",
      "_",
    ),
    (
      "struct Pair<T, U = T> { k: T, v: U } fn f() { let p = Pair::<_> { k: 4, v: \"four\" }; }",
      "expected i32, found str",
      "\"four\"",
    ),
    (
      "struct Row<T = str> { x: T } impl Row { fn empty(self) {} }",
      "expects 1 type parameter",
      "Row",
    ),
    (
      "fn id<T = i32>(x: T) -> T { x }",
      "type parameter defaults belong",
      "=",
    ),
    (
      "struct Row<T = str> { x: T } impl<T = str> Row<T> { fn empty(self) {} }",
      "type parameter defaults belong",
      "=",
    ),
    (
      "type X<T = i32> = T; multi fn f(x: X) {} multi fn f(x: i32) {}",
      "duplicate overload",
      "f",
    ),
    (
      "type X<A,B=A>=Result<A,B>; fn f(x: X<_>) {}",
      "whole type argument in an expression",
      "_",
    ),
  ] {
    let pkg = Package::single(src);
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(expected),
      "{src}\n{}",
      pkg.render(&err)
    );
    assert_eq!(&src[err.span.start..err.span.end], at, "{src}");
  }
}

#[test]
fn omitted_defaults_resolve_long_chains_iteratively() {
  let mut links = String::new();
  for i in 0..2048 {
    links.push_str(&format!("type A{i}<T = A{}> = T;\n", i + 1));
  }
  let program = |last: &str| {
    Package::single(format!(
      "{links}type A2048 = {last}; fn f(x: A0) -> i32 {{ x }}"
    ))
  };
  // A supplied argument skips the recursive default on A0.
  program("A0<i32>").check().unwrap();
  let err = program("A0").check().unwrap_err();
  assert!(err.message.contains("type default cycle"));
}

#[test]
fn dependent_defaults_observe_expanded_type_limits() {
  for nested in [false, true] {
    let mut params = String::from("T0 = i32");
    let max = if nested { 127 } else { 13 };
    for i in 1..=max {
      let t = format!("T{}", i - 1);
      let next = if nested {
        format!("[{t}]")
      } else {
        format!("({t}, {t})")
      };
      params.push_str(&format!(", T{i} = {next}"));
      if i + 1 < max {
        continue;
      }
      for use_site in ["fn f(x: Row) {}", "fn f() { let x = Row::<str> {}; }"] {
        let pkg = Package::single(format!("struct Row<{params}> {{}} {use_site}"));
        if i + 1 == max {
          pkg.check().unwrap();
        } else {
          assert_eq!(
            pkg.check().unwrap_err().message,
            "expanded type is too large"
          );
        }
      }
    }
  }
}
