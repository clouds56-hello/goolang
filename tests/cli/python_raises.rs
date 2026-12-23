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
fn return_type_controls_the_boundary() {
  let source = "#[python(raises)] pub fn f() -> Result<int, str> { Result::Ok(1n) }";
  let err = goolang::Package::single(source).check().unwrap_err();
  assert!(err.message.contains("automatically"));

  let program = goolang::Package::single(
    "
    pub fn advance(n: i32?) { n! + 1 }
    pub fn check() -> Result<bool, int> { Result::Err(42n) }
    pub fn value() -> [Result<bool, int>] { [check()] }
    ",
  )
  .check()
  .unwrap();
  let stub = goolang::python::emit_stub(&program).unwrap();
  let line = |name: &str| stub.lines().find(|s| s.contains(name)).unwrap();
  assert!(line("def advance").contains("-> int:"), "{stub}");
  assert!(line("def check").contains("-> bool:"), "{stub}");
  assert!(line("def value").contains("-> list["), "{stub}");
}

#[test]
fn bytecode_follows_the_result_through_bindings_maps_and_value_uses() {
  let program = goolang::Package::single(
    r#"
    type Checked = Result<i32, str>;
    fn read(n: i32) -> Checked {
      if n < 0 { return Result::Err("negative"); }
      n
    }
    pub fn advance(n: i32?) { n! + 1 }
    pub fn direct(n: i32) -> Checked { read(n)! + 1 }
    pub fn alias(n: i32) -> Checked { let f = read; f(n)! + 1 }
    pub fn tail(n: i32) -> Checked { read(n) }
    pub fn mapped(n: i32) -> Checked {
      let saved = read(n);
      let value = saved.map(x => x + 1).map(x => x * 2);
      value!
    }
    pub fn changed(n: i32) -> Checked { read(n).map_err(e => "bad " + e) }
    pub fn delayed(n: i32) -> Checked {
      let saved = read(n);
      println("finished reading");
      let content = saved!;
      content + 1
    }
    pub fn inspected(n: i32) -> i32 {
      match read(n) { Result::Ok(x) => x, Result::Err(_) => 0 }
    }
    pub fn discarded(n: i32) { read(n); }
    fn use_it(r: Checked) -> bool { r.is_ok() }
    pub fn passed(n: i32) -> bool {
      let saved = read(n);
      println("before argument");
      use_it(saved)
    }
    pub fn stored(n: i32) -> [Checked] { [read(n)] }
    fn checked(n: i32) -> Result<i32, Exception> { #try(6 / n) }
    pub fn capture(n: i32) { #try(checked(n)!)! }
    pub fn captured(n: i32) -> bool { (6 / n).#try().is_err() }
  "#,
  )
  .check()
  .unwrap();
  for version in ["3.12", "3.13", "3.14"] {
    let (_, functions) = goolang::python::inspect(&program, version.parse().unwrap()).unwrap();
    let body = |name: &str| {
      functions
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .body
        .as_str()
    };
    let pairs = |s: &str| {
      s.lines()
        .filter(|line| {
          let mut parts = line.split_whitespace().skip(1);
          parts.next() == Some("BUILD_TUPLE") && parts.next() == Some("2")
        })
        .count()
    };
    for name in [
      "read",
      "advance",
      "direct",
      "alias",
      "tail",
      "mapped",
      "changed",
      "delayed",
      "inspected",
      "discarded",
      "capture",
      "captured",
    ] {
      assert_eq!(pairs(body(name)), 0, "{version} {name}\n{}", body(name));
    }
    for name in ["read", "advance", "changed"] {
      assert!(body(name).contains("RAISE_VARARGS"), "{version} {name}");
    }
    for name in ["direct", "alias", "tail", "mapped"] {
      let s = body(name);
      assert!(
        !s.contains("CHECK_EXC_MATCH") && !s.contains("RAISE_VARARGS"),
        "{version} {name}\n{s}"
      );
    }
    assert!(!body("alias").contains("BUILD_TUPLE"));
    let capture = body("capture");
    assert_eq!(capture.matches("CHECK_EXC_MATCH").count(), 1, "{capture}");
    assert!(!capture.contains(" args"), "{capture}");
    assert!(capture.contains("RAISE_VARARGS"), "{capture}");
    // An immediate ! consumes the call directly, without an intermediate
    // payload slot or a write of the unused success tag.
    for name in ["direct", "alias"] {
      let s = body(name);
      assert!(!s.contains("DELETE_FAST"), "{version} {name}\n{s}");
      assert!(
        !s.lines()
          .any(|line| line.contains("LOAD_CONST") && line.ends_with("  0")),
        "{version} {name}\n{s}"
      );
    }
    for name in ["delayed", "inspected", "discarded", "changed"] {
      assert!(body(name).contains("CHECK_EXC_MATCH"), "{version} {name}");
    }
    let delayed = body("delayed");
    assert!(delayed.rfind("RERAISE").unwrap() > delayed.find("finished reading").unwrap());
    assert!(!delayed.contains(" args"), "{delayed}");
    for name in ["passed", "stored"] {
      assert_eq!(pairs(body(name)), 1, "{version} {name}\n{}", body(name));
    }
    let passed = body("passed");
    assert!(passed.find("before argument").unwrap() < passed.find("BUILD_TUPLE").unwrap());
  }
}

#[test]
fn string_errors_keep_the_standalone_abi_and_file_order() {
  let program = |reverse: bool| {
    let mut pkg = goolang::Package::single("");
    pkg.sources.clear();
    for (name, text) in [
      (
        "a.goo",
        "use z::value; pub fn run() -> Result<i32, str> { value() }",
      ),
      (
        "z.goo",
        r#"fn value() -> Result<i32, str> { Result::Err("bad") }"#,
      ),
    ] {
      pkg.sources.push(goolang::Source {
        path: name.into(),
        text: text.into(),
      });
    }
    if reverse {
      pkg.sources.reverse();
    }
    pkg.check().unwrap()
  };
  let forward = program(false);
  let reversed = program(true);
  assert!(forward.python_imports.is_none());
  for version in ["3.12", "3.13", "3.14"] {
    let emit = |p| goolang::python::emit_for(p, version.parse().unwrap()).unwrap();
    assert!(emit(&forward) == emit(&reversed));
  }
  assert!(goolang::wasm::emit(&forward).unwrap() == goolang::wasm::emit(&reversed).unwrap());
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  {
    let emit = |p| goolang::native::emit_extension(p, "tokens");
    assert!(emit(&forward).unwrap() == emit(&reversed).unwrap());
    assert!(goolang::native::emit(&forward).unwrap() == goolang::native::emit(&reversed).unwrap());
    let record =
      goolang::Package::single("struct A {} pub fn f() -> Result<A, str> { Result::Ok(A {}) }")
        .check()
        .unwrap();
    assert!(emit(&record).unwrap_err().contains("cannot return A"));
  }
}
