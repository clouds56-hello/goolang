use super::*;

fn check(target: &str) {
  python_client(
    target,
    "ascription",
    include_str!("../fixtures/ascription.goo"),
    include_str!("../fixtures/ascription.py"),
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
fn python_guide() {
  let guide = include_str!("../../rfcs/0255-postfix-type-ascription.md");
  let source = guide
    .split("```rust\n")
    .nth(2)
    .unwrap()
    .split("```")
    .next()
    .unwrap();
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "main.goo", source);
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      "2 42\n42\n"
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn captured_types_use_the_callers_scope() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='app'");
  write(
    root,
    "src/tools.goo",
    r#"
    type Number = str;
    macro pair<$T>($x) { ("value"$$Number, $x$$$T) }
    macro through<$T>($x) { #pair::<$T>($x) }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    type Number = int;
    fn example<T>(x: T) -> (str, T) { #tools::through::<T>(x) }
    fn main() {
      let (a, b) = #tools::through::<Number>(4);
      println(a, b + 1n, example("text").1);
    }
    "#,
  );
  both(root, ".", "value 5 text\n");
}

#[test]
fn python_checks_reject_unrepresentable_types() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for ty in ["Point", "dict<int, str>", "set<int>"] {
    write(
      root,
      "main.goo",
      &format!(
        "use python::PyObject; struct Point {{ x: int }} fn test(x: PyObject) {{ x${ty}; }}"
      ),
    );
    fails(
      root,
      &["check", "-t", "python", "main.goo"],
      "unsupported Python type check",
    );
  }
}
