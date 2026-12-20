use super::*;

const GUIDE: &str = include_str!("../../rfcs/0187-python-result-errors.md");

fn check(target: &str) {
  let sample = include_str!("../fixtures/python_raises.goo");
  let guide = rfc_sample(GUIDE, "rust");
  let script = include_str!("../fixtures/python_raises.py");
  let client = rfc_sample(GUIDE, "python");
  python_client(
    target,
    "tokens",
    &format!("{sample}\n{guide}"),
    &format!("{script}\n{client}"),
  );
}

#[test]
fn bytecode() {
  check("python");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension");
}

#[test]
fn dependency_calls_keep_the_goo_result() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "tokens/Goo.toml", "[package]\nname = 'tokens'");
  write(root, "tokens/src/lib.goo", rfc_sample(GUIDE, "rust"));
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'client'\n[dependencies]\ntokens = { path = 'tokens' }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tokens::lib::token_id;
    fn main() {
      let callback = token_id;
      assert(token_id(300).is_err());
      assert(callback(300, 512) == Result::Ok(300n));
      println("checked");
    }
  "#,
  );
  both(root, ".", "checked\n");
}

#[test]
fn raises_requires_a_supported_error_and_an_ordinary_export() {
  let plain = "requires an ordinary public function";
  let result = "requires Result<T, str> or Result<T, PyObject>";
  for (source, message) in [
    ("fn f() {}", plain),
    ("pub multi fn f() {}", plain),
    ("pub const A: i32 = 0;", plain),
    ("#[kernel] pub fn f(x: float) -> float { x }", plain),
    ("#[test] fn f() {}", plain),
    (
      "pub fn f<T>(x: T) -> Result<T, str> { Result::Ok(x) }",
      "non-generic",
    ),
    ("pub fn f() -> i32 { 1 }", result),
    ("pub fn f() -> Option<str> { Option::None }", result),
    ("pub fn f() -> Result<(), int> { Result::Ok(()) }", result),
    (
      "pub fn f() -> Result<i32, str> = lib::call;",
      "without attributes",
    ),
    ("#[python(raises)] pub fn f() {}", "duplicate"),
  ] {
    let pkg = goolang::Package::single(format!("#[python(raises)] {source}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{source} {}",
      pkg.render(&err)
    );
  }
  let method = "struct S {} impl S { #[python(raises)] pub fn check(self) {} }";
  let err = goolang::Package::single(method).check().unwrap_err();
  assert!(err.message.contains(plain));
}

#[test]
fn string_errors_keep_the_standalone_abi_and_file_order() {
  let program = |enabled: bool, reverse: bool| {
    let attr = if enabled { "#[python(raises)]" } else { "" };
    let mut pkg = goolang::Package::single("");
    pkg.sources.clear();
    for (name, text) in [
      (
        "a.goo",
        format!("use z::value; {attr} pub fn run() -> Result<i32, str> {{ value() }}"),
      ),
      (
        "z.goo",
        "fn value() -> Result<i32, str> { Result::Err(\"bad\") }".to_owned(),
      ),
    ] {
      pkg.sources.push(goolang::Source {
        path: name.into(),
        text,
      });
    }
    if reverse {
      pkg.sources.reverse();
    }
    pkg.check().unwrap()
  };
  let plain = program(false, false);
  let annotated = program(true, false);
  let reversed = program(true, true);
  assert!(annotated.python_imports.is_none());
  for version in ["3.12", "3.13", "3.14"] {
    let emit = |p| goolang::python::emit_for(p, version.parse().unwrap()).unwrap();
    assert!(emit(&annotated) == emit(&reversed));
    assert!(emit(&annotated) != emit(&plain));
  }
  assert!(goolang::wasm::emit(&plain).unwrap() == goolang::wasm::emit(&annotated).unwrap());
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  {
    let emit = |p| goolang::native::emit_extension(p, "tokens");
    assert!(emit(&plain).unwrap_err().contains("cannot return Result"));
    assert!(emit(&annotated).unwrap() == emit(&reversed).unwrap());
    assert!(goolang::native::emit(&plain).unwrap() == goolang::native::emit(&annotated).unwrap());
    let record = goolang::Package::single(
      "struct A {} #[python(raises)] pub fn f() -> Result<A, str> { Result::Ok(A {}) }",
    )
    .check()
    .unwrap();
    assert!(emit(&record).unwrap_err().contains("cannot return A"));
  }
}
