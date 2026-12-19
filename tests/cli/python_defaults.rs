use super::*;

fn check(target: &str, suffix: &str) {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let block = |kind: &str| {
    include_str!("../../rfcs/0184-python-default-arguments.md")
      .split_once(&format!("```{kind}\n"))
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  let mut fields = vec![String::from("p0: i32 = 1")];
  fields.extend((1..300).map(|i| format!("p{i}: i32 = p{} + 1", i - 1)));
  let wide = format!(
    "#[python(defaults)] pub fn wide({}) -> i32 {{ p299 }}",
    fields.join(", ")
  );
  let sample = include_str!("../fixtures/python_defaults.goo");
  write(
    root,
    "schedule.goo",
    &format!("{sample}\n{}\n{wide}", block("rust")),
  );
  success(
    root,
    &[
      "build",
      "schedule.goo",
      "-t",
      target,
      "-o",
      &format!("schedule.{suffix}"),
    ],
  );
  let script = include_str!("../fixtures/python_defaults.py");
  let result = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args([
      "-I",
      "-X",
      "dev",
      "-c",
      &format!("{script}\n{}", block("python")),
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
fn a_dependency_keeps_its_own_initializers_and_visibility() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "lib/Goo.toml", "[package]\nname = 'library'");
  write(
    root,
    "lib/src/lib.goo",
    r#"
    #[python(defaults)]
    pub fn offset(x: i32, y: i32 = extra(x)) -> i32 { x + y }
    fn extra(x: i32) -> i32 { x + 5 }
  "#,
  );
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'client'\n[dependencies]\nlib = {path = '../lib'}",
  );
  write(
    root,
    "app/src/main.goo",
    r#"
    use lib::offset as add;
    #[python(defaults)]
    pub fn run(value: i32, step: i32 = add(value)) -> i32 { step }
    fn extra(x: i32) -> i32 { x - 5 }
    fn main() { println(run(3)); }
  "#,
  );
  both(root, "app", "11\n");
  success(root, &["build", "app", "-t", "python", "-o", "client.pyc"]);
  let result = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args([
      "-I",
      "-c",
      r#"
import sys
sys.path.insert(0, ".")
import client
assert client.run(value=3) == 11
assert client.run(3, step=6) == 6
for name in ("offset", "add", "extra"):
  assert not hasattr(client, name)
"#,
    ])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  assert!(result.stdout.is_empty());
}
