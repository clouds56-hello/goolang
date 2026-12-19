use super::*;

fn check(target: &str, suffix: &str) {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0183-python-keyword-arguments.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let fields = (0..300)
    .map(|i| format!("p{i}: i32"))
    .collect::<Vec<_>>()
    .join(", ");
  let wide = format!("pub fn wide({fields}) -> i32 {{ p1 + p257 + p299 }}");
  let sample = include_str!("../fixtures/python_keywords.goo");
  write(root, "exports.goo", &format!("{sample}\n{guide}\n{wide}"));
  success(
    root,
    &[
      "build",
      "-t",
      target,
      "exports.goo",
      "-o",
      &format!("exports.{suffix}"),
    ],
  );
  let result = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args([
      "-I",
      "-X",
      "dev",
      "-c",
      include_str!("../fixtures/python_keywords.py"),
    ])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}\n{}",
    String::from_utf8_lossy(&result.stdout),
    String::from_utf8_lossy(&result.stderr)
  );
}

#[test]
fn bytecode() {
  check("python", "pyc");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension", "so");
}

#[test]
fn labels_travel_with_public_declarations_only() {
  let source = |reverse: bool, first: &str, internal: &str| {
    let mut pkg = goolang::Package::single("");
    pkg.sources.clear();
    let public =
      format!("pub fn pair({first}: i32, _: i32, z: i32) -> i32 {{ combine({first}, z) }}");
    let private = format!("fn combine({internal}: i32, y: i32) -> i32 {{ {internal} - y }}");
    let prefix = "pub fn plus(v: i32) -> i32 { v + 1 }";
    let order = if reverse {
      format!("{prefix}\n{public}")
    } else {
      format!("{public}\n{prefix}")
    };
    for (name, text) in [
      ("a.goo", format!("use b::combine;\n{order}")),
      ("b.goo", private),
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
  let a = source(false, "left", "i");
  let b = source(true, "left", "j");
  let c = source(false, "other", "i");
  let function = |name: &str| a.functions.iter().find(|f| f.name == name).unwrap();
  assert_eq!(
    function("pair").parameter_labels,
    [Some("left".to_owned()), None, Some("z".to_owned())]
  );
  assert!(function("combine").parameter_labels.is_empty());
  for v in ["3.12", "3.13", "3.14"] {
    let emit = |p| goolang::python::emit_for(p, v.parse().unwrap()).unwrap();
    assert!(emit(&a) == emit(&b));
    assert!(emit(&a) != emit(&c));
  }
  assert!(goolang::wasm::emit(&a).unwrap() == goolang::wasm::emit(&c).unwrap());
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  {
    let emit = |p| goolang::native::emit_extension(p, "sample").unwrap();
    assert!(emit(&a) == emit(&b));
    assert!(goolang::native::emit(&a).unwrap() == goolang::native::emit(&c).unwrap());
  }
}
