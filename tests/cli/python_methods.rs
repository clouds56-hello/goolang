use super::*;

const GUIDE: &str = include_str!("../../rfcs/0286-python-instance-methods.md");

#[test]
fn instance_binding_and_inherited_calls() {
  let source = format!(
    "{}\n{}",
    rfc_sample(GUIDE, "rust"),
    include_str!("../fixtures/python_methods.goo")
  );
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}\n{}",
    rfc_sample(GUIDE, "python"),
    include_str!("../fixtures/python_methods.py")
  );
  for host in python_types::hosts() {
    python_client(host, "ops", &source, &script);
  }
}

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_subclass_keeps_hooks_and_gradients() {
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Move one method from a Python class")
    .unwrap();
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}\n{}",
    rfc_sample(guide, "python"),
    include_str!("../fixtures/torch_methods.py")
  );
  for host in python_types::hosts() {
    python_client(host, "ops", rfc_sample(guide, "rust"), &script);
  }
}

#[test]
fn methods_require_a_public_body_and_a_required_input() {
  let public = "requires an ordinary public function";
  let required = "required first parameter";
  for (source, message) in [
    ("fn f(self) {}", public),
    ("pub multi fn f(x: i32) {}", public),
    ("pub const A: i32 = 0;", public),
    ("#[kernel] pub fn f(x: float) -> float { x }", public),
    ("#[test] fn f() {}", public),
    ("pub fn f<T>(x: T) -> T { x }", "non-generic"),
    ("pub fn f() {}", required),
    ("pub fn f(self = 0) {}", required),
    ("pub fn f(using cb: (i32) => i32) {}", required),
    ("pub fn f(x, self) {}", "receiver must be the first"),
    ("pub fn f(x: int) -> int = lib::call;", "without attributes"),
    ("#[python(method)] pub fn f(self) {}", "duplicate"),
  ] {
    let pkg = goolang::Package::single(format!("#[python(method)] {source}"));
    let err = pkg.check().unwrap_err();
    assert!(
      err.message.contains(message),
      "{source} expected {message}, got {err:?}"
    );
  }
  let pkg = goolang::Package::single("struct A {} impl A { #[python(method)] pub fn f(self) {} }");
  assert!(pkg.check().unwrap_err().message.contains(public));
}

#[test]
fn explicit_calls_and_portable_exports_keep_their_arity() {
  let src = "pub fn delta(self: i32, y: i32) -> i32 { self - y }";
  let plain = goolang::Package::single(src).check().unwrap();
  let method = goolang::Package::single(format!("#[python(method)] {src}"))
    .check()
    .unwrap();
  assert!(method.functions.iter().any(|f| f.python_method));
  let wasm = |program| goolang::wasm::emit(program).unwrap();
  assert!(wasm(&plain) == wasm(&method));
  if goolang::native::check_host().is_ok() {
    let native = |program| goolang::native::emit(program).unwrap();
    assert!(native(&plain) == native(&method));
  }

  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "ops/Goo.toml", "[package]\nname = 'ops'");
  write(root, "ops/src/lib.goo", &format!("#[python(method)] {src}"));
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'client'\n[dependencies]\nops = { path = 'ops' }",
  );
  write(
    root,
    "src/main.goo",
    "use ops::lib::delta; fn main() { let f = delta; println(delta(9, 3), f(3, 2), 9.delta(2)); }",
  );
  both(root, ".", "6 1 7\n");
  write(
    root,
    "src/main.goo",
    &format!("{}\nfn main() {{ forward(3); }}", rfc_sample(GUIDE, "rust")),
  );
  fails(root, &["check", "."], "2 arguments");
  write(root, "src/main.goo", rfc_sample(GUIDE, "rust"));
  fails(
    root,
    &["check", "-t", "wasm", "."],
    "unannotated parameters",
  );
}
