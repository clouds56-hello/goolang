use super::*;

fn check(target: &str) {
  python_client(
    target,
    "python_callable",
    include_str!("../fixtures/python_callable.goo"),
    include_str!("../fixtures/python_callable.py"),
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
fn guide() {
  let guide = include_str!("../../rfcs/0258-python-callable-ascription.md");
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "main.goo", rfc_sample(guide, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(guide, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn incompatible_arguments_and_signatures() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (body, message) in [
    (r#"obj$((int) => int)("wrong");"#, "expected int, found str"),
    ("obj$((int) => int)();", "expected 1"),
    (
      "obj$((int) => set<int>);",
      "unsupported Python callable result",
    ),
    (
      "obj$((Point) => int);",
      "cannot pass Point directly to Python",
    ),
    ("3$((int) => int);", "found i32"),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::PyObject; struct Point {{ x: int }} fn test(obj: PyObject) {{ {body} }}"
      ),
    );
    fails(root, &["check", "-t", "python", "bad.goo"], message);
  }
}

#[test]
fn callable_inputs_guide() {
  let guide = include_str!("../../rfcs/0278-python-callable-parameters.md");
  let source = rfc_sample(guide, "rust");
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}\n",
    rfc_sample(guide, "python")
  );
  for host in python_types::hosts() {
    python_client(host, "visits", source, &script);
    let (_, example) = include_str!("../../docs/python.md")
      .split_once("## Accept a Python callback")
      .unwrap();
    python_client(
      host,
      "client",
      rfc_sample(example, "rust"),
      &format!(
        "import sys\nsys.path.insert(0, '.')\n{}",
        rfc_sample(example, "python")
      ),
    );
  }
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "visits.goo",
    &format!(
      r#"{source}
fn main() {{
  println(visit([2n, 5n, 7n], (_, count) => count < 4n));
}}
"#
    ),
  );
  for target in ["python", "native", "wasm"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, "visits.goo"]), "7\n");
  }
  write(
    root,
    "bad.goo",
    &source.replace("report(\"train\", tokens)", "report(\"train\", true)"),
  );
  fails(root, &["check", "bad.goo"], "expected int, found bool");
}

#[test]
fn callable_inputs_convert_once_before_defaults() {
  for host in python_types::hosts() {
    python_client(
      host,
      "callable_inputs",
      include_str!("../fixtures/callable_inputs.goo"),
      include_str!("../fixtures/callable_inputs.py"),
    );
  }
}

#[test]
fn bytecode_inputs_preserve_returned_goo_closures() {
  python_client(
    "python",
    "saved",
    r#"
type Step = (int) => int;
fn triple(n: int) -> int { n * 3n }
pub fn choose(n: int) -> Step {
  if n == 0 { return triple; }
  x => n + x
}
pub fn echo(step: Step) -> Step { step }
pub fn text() -> (str) => str { x => x.lower() }
pub fn apply(step: Step) -> int { step(7) }
"#,
    r#"
import gc
import sys
sys.path.insert(0, ".")
import saved

f = saved.choose(35)
g = saved.echo(abs)
gc.collect()
assert saved.apply(f) == 42
assert saved.apply(saved.echo(f)) == 42
assert saved.apply(saved.choose(0)) == 21
assert saved.apply(g) == 7
assert saved.apply(saved.echo(g)) == 7

class Match:
  def __eq__(self, other):
    raise AssertionError("called equality while recognizing a closure")

for bad in ((), f[:1], f + (1,), (Match(), 1), (abs,), (g[0], None), saved.text()):
  try:
    saved.echo(bad)
  except TypeError:
    pass
  else:
    raise AssertionError("accepted a foreign or incomplete closure")
"#,
  );
}
