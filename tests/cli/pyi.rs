use super::*;

const GUIDE: &str = include_str!("../../rfcs/0257-python-call-signatures.md");

fn check(target: &str) {
  python_client(
    target,
    "pyi_calls",
    include_str!("../fixtures/pyi_calls.goo"),
    include_str!("../fixtures/pyi_calls.py"),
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

fn run_guide(index: usize, expected: &str) {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let example = GUIDE
    .split("```rust\n")
    .nth(index)
    .unwrap()
    .split("```")
    .next()
    .unwrap();
  write(root, "guide.goo", example);
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, "guide.goo"]), expected);
  }
  fails(root, &["check", "-t", "wasm", "guide.goo"], "Python import");
}

#[test]
fn guide() {
  run_guide(1, rfc_sample(GUIDE, "text"));
  let (_, dynamic) = GUIDE
    .split_once("### Let Python interpret one input")
    .unwrap();
  run_guide(3, rfc_sample(dynamic, "text"));
}

#[test]
#[ignore = "requires PyTorch"]
fn torch_call_protocol_preserves_hooks() {
  run_guide(2, "6\n");
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    python_client(
      target,
      "linear",
      r#"
      use python::torch::Tensor;
      use python::torch::nn::Linear;
      use python::PyObject;

      #[pyi]
      impl Linear {
        weight: Tensor;
        fn forward(self, input: Tensor) -> Tensor;
        #[protocol(call)]
        fn apply(self, input: Tensor) -> Tensor;
      }

      multi fn inferred(_: [Tensor]) -> bool { true }
      multi fn inferred(_: [PyObject]) -> bool { false }
      pub fn compare(layer: Linear, x: Tensor) -> (Tensor, Tensor) {
        assert(inferred([layer.weight]));
        let direct = layer.forward(x);
        let called = layer(x);
        assert(inferred([direct]) && inferred([called]));
        (direct, called)
      }

      pub fn weight(layer: Linear) -> Tensor { layer.weight }

      pub fn saved(layer: Linear, x: Tensor) -> (Tensor, Tensor) {
        let forward = layer.forward$((Tensor) => Tensor);
        let invoke = layer$((Tensor) => Tensor);
        (forward(x), invoke(x))
      }
      "#,
      concat!(
        include_str!("../fixtures/linear_hooks.py"),
        "\nassert linear.weight(layer) is layer.weight\n",
      ),
    );
  }
}

#[test]
fn signatures_attach_to_paths_in_one_file_only() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='app'");
  write(
    root,
    "src/tools.goo",
    r#"
    use python::absent_probe::Layer;
    use python::absent_probe::score;
    use python::PyObject;
    fn unknown(x: Layer) -> PyObject { x.step(true) }
    fn compute() -> PyObject { score(true) }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use python::absent_probe as lib;
    use python::absent_probe::{Layer as Network, score};
    use python::PyObject;
    fn check(input: lib::Tensor) -> int {
      let layer = Network();
      let output = layer.step(input);
      let total = lib::score(output) + score(input);
      {
        use python::other::score;
        let _: PyObject = score(false);
      }
      total + 1n
    }
    fn dynamic(layer: Network, x: PyObject) -> PyObject { layer(x) }
    #[pyi] fn score(x: lib::Tensor) -> int;
    #[pyi] impl lib::Layer { fn step(self, x: lib::Tensor) -> lib::Tensor; }
    "#,
  );
  success(root, &["check", "-t", "python", "."]);
  write(root, "src/missing.goo", "fn f() { score(1); }");
  fails(
    root,
    &["check", "-t", "python", "."],
    "unknown function `score`",
  );
}

#[test]
fn reject_invalid_signatures_even_when_unused() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (source, error) in [
    (
      "#[pyi] fn missing() -> int;",
      "requires an imported Python function",
    ),
    (
      "#[pyi] fn f(x: int) = missing;",
      "expected an imported Python function",
    ),
    (
      "#[pyi] impl PyObject { fn f(self); }",
      "requires an imported Python class",
    ),
    ("#[pyi] impl Layer {}", "at least one signature"),
    ("#[pyi] impl Layer { fn f(x: int); }", "needs `self` first"),
    ("#[pyi] impl Layer { fn f(self, self); }", "belongs first"),
    (
      "#[pyi] impl Layer { fn new(x: int) -> int; }",
      "must return `Self`",
    ),
    ("#[pyi] impl Layer { fn f(self) {} }", "ends with `;`"),
    (
      "#[pyi] fn lib::a<T>(x: T) -> T;",
      "cannot declare type parameters",
    ),
    (
      "#[pyi] fn lib::a(x: int, x: int);",
      "duplicate Python parameter",
    ),
    ("#[pyi] fn lib::a(x: int = 1);", "write `= ...`"),
    ("#[pyi] fn lib::a(*);", "expected a keyword-only parameter"),
    (
      "#[pyi] fn lib::a(x, *,);",
      "expected a keyword-only parameter",
    ),
    (
      "#[pyi] fn lib::a(*args);",
      "expected a keyword-only parameter",
    ),
    ("#[pyi] fn lib::a(*, x, *, y);", "only one `*` separator"),
    (
      "#[pyi] fn lib::a(*, _);",
      "keyword-only parameter needs a name",
    ),
    ("#[pyi] fn lib::a(x, *, x);", "duplicate Python parameter"),
    (
      "#[pyi] fn lib::a(x: int = ..., y: bool);",
      "cannot follow a Python default",
    ),
    (
      "#[pyi] fn lib::a() -> set<int>;",
      "unsupported Python signature result",
    ),
    (
      "struct P {} #[pyi] fn lib::a(x: P);",
      "cannot pass P directly to Python",
    ),
    (
      "#[pyi] fn lib::a(); #[pyi] fn a();",
      "duplicate Python signature",
    ),
    (
      "#[pyi] impl Layer { fn f(self); fn f(self); }",
      "duplicate Python signature",
    ),
    (
      "#[pyi] impl Layer { #[protocol(call)] fn act(self); #[protocol(call)] fn run(self); }",
      "duplicate Python signature",
    ),
    (
      "#[pyi] impl Layer { fn new() -> Self; fn new() -> Self; }",
      "duplicate Python signature",
    ),
    (
      "#[pyi] fn Layer(); #[pyi] impl Layer { fn f(self); }",
      "duplicate Python signature",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::PyObject; use python::absent_probe as lib; use python::absent_probe::{{a, Layer}}; {source}"
      ),
    );
    fails(root, &["check", "-t", "python", "bad.goo"], error);
  }
}

#[test]
fn reject_invalid_calls_before_execution() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let prelude = r#"
    use python::absent_probe::{Layer, Tensor, size, measure};
    use python::PyObject;
    struct Row { count: int }
    #[pyi] impl Layer {
      fn new(width: int) -> Self;
      fn forward(self, x: Tensor, scale: float = ...) -> Tensor;
      #[protocol(call)] fn invoke(self, x: Tensor) -> Tensor;
    }
    #[pyi] fn size(_: int) -> int;
    #[pyi] fn measure(_, offset = ..., *, reverse: bool = ..., key, obj: PyObject = ...) -> int;
  "#;
  for (expr, error) in [
    ("Layer()", "missing argument `width`"),
    ("Layer(false)", "expected int, found bool"),
    ("Layer(1).forward()", "missing argument `x`"),
    ("Layer(2).forward(1)", "expected absent_probe.Tensor"),
    (
      "layer.forward(Tensor(), 2.0, 3.0)",
      "too many positional arguments",
    ),
    (
      "layer.forward(Tensor(), x: Tensor())",
      "already supplied positionally",
    ),
    ("layer.forward(y: Tensor())", "unknown keyword `y`"),
    (
      "layer.forward(Tensor(), scale: true)",
      "expected float, found bool",
    ),
    ("layer(true)", "expected absent_probe.Tensor"),
    ("layer(input: Tensor())", "unknown keyword `input`"),
    ("size()", "missing argument 1"),
    ("size(x: 1)", "unknown keyword `x`"),
    ("size(false)", "expected int, found bool"),
    ("measure(key: 2)", "missing argument 1"),
    ("measure([])", "missing argument `key`"),
    ("measure([], 1, 3, key: 2)", "too many positional arguments"),
    (
      "measure([], key: 1, reverse: 3)",
      "expected bool, found i32",
    ),
    (
      "measure([], key: 1, obj: [3])",
      "expected PyObject, found [i32]",
    ),
    (
      "measure(Row { count: 1n }, key: 1)",
      "cannot pass Row directly to Python",
    ),
    ("measure([], key: 1, other: 2)", "unknown keyword `other`"),
    ("layer.forward(Tensor())$int + true", "invalid operands"),
  ] {
    write(
      root,
      "bad.goo",
      &format!("{prelude}\nfn f(layer: Layer) {{ {expr}; }}"),
    );
    fails(root, &["check", "-t", "python", "bad.goo"], error);
  }
}
