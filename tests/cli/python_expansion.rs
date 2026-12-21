use super::*;

fn check(target: &str) {
  // Exercise extended name and constant indices, with zero positional fields.
  let labels = (0..270)
    .map(|n| format!("k{n}: {n}"))
    .collect::<Vec<_>>()
    .join(", ");
  let source = format!(
    "{}\npub fn wide(call: Object, kw: Object) -> Object {{ call(**kw, {labels}) }}",
    include_str!("../fixtures/python_expansion.goo")
  );
  let script = format!(
    "{}\nassert api.wide(record, {{'first': None}}) == ((), [('first', None)] + [(f'k{{i}}', i) for i in range(270)])",
    include_str!("../fixtures/python_expansion.py")
  );
  python_client(target, "expanded", &source, &script);
  python_client(
    target,
    "keyword_batch",
    include_str!("../fixtures/keyword_batch.goo"),
    include_str!("../fixtures/keyword_batch.py"),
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
#[ignore = "requires CPU PyTorch in the selected CPython environment"]
fn keyword_batch_gradients() {
  for host in super::python_types::hosts() {
    python_client(
      host,
      "keyword_batch",
      include_str!("../fixtures/keyword_batch.goo"),
      r#"
import sys
import torch
sys.path.insert(0, ".")
import keyword_batch as goo

model = torch.nn.Linear(2, 1)
x = torch.tensor([[1., 2.]], requires_grad=True)
batch = {"input": x}
row = dict(batch, labels=object())
variables = (x, model.weight, model.bias)
for call in (model, model.forward):
  expected = call(**batch)
  gradients = torch.autograd.grad(expected.square().sum(), variables)
  for fn, source in [(goo.forward, batch), (goo.filtered, row)]:
    actual = fn(call, source)
    assert torch.equal(actual, expected)
    for got, want in zip(torch.autograd.grad(actual.square().sum(), variables), gradients):
      assert torch.equal(got, want)
    assert source["input"] is x and "labels" in row
"#,
    );
  }
}

#[test]
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0213-python-call-expansion.md");
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(rfc, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "guide.goo"]);
    assert_eq!(output, rfc_sample(rfc, "text"));
  }
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");
}

#[test]
fn preserve_static_calls_and_keyword_order() {
  let dir = tempdir().unwrap();
  for (body, reason) in [
    ("f(*[1]);", "requires a Python call"),
    ("f(**kw);", "requires a Python call"),
    ("typed(*a);", "requires a Python call"),
    ("@echo(*a);", "macro arguments cannot use Python expansion"),
    (
      "@echo(**kw);",
      "macro arguments cannot use Python expansion",
    ),
    ("call(*);", "expected an expression to expand"),
    ("call(**,);", "expected an expression to expand"),
    ("call(*4);", "requires an iterable"),
    ("call(**{1: 3});", "dictionary with string keys"),
    ("call(**[3]);", "dictionary with string keys"),
    ("call(*a, **kw, 2);", "positional arguments must precede"),
    ("call(x: 1, *a);", "positional arguments must precede"),
    ("call(x: 1, **kw, x: 2);", "duplicate named argument"),
    ("call(**missing);", "unknown name"),
    ("call(*a, **missing);", "unknown name"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!(
        "use python::{{PyObject, builtins as py}}; macro echo($x) {{ $x }}\n\
          fn f(n: i32) {{}} fn typed(x: PyObject) -> int = py::len;\n\
          fn bad(call: PyObject, a: PyObject, kw: PyObject) {{ {body} }}"
      ),
    );
    fails(dir.path(), &["check", "bad.goo"], reason);
  }
}
