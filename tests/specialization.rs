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
    "id::<A>(b) |> id::<B>",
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
