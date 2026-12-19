use super::*;

#[test]
fn protocol_visibility_follows_the_written_method_across_packages() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  write(
    root,
    "model/src/data.goo",
    "pub struct Samples { xs: [i32] }",
  );
  let methods = r#"
    impl data::Samples {
      #[protocol(enter)] pub fn read(self) -> Self { self }
      #[protocol(exit)] pub fn finish(self) { println("end"); }
      #[protocol(len)] pub fn size(self) -> i32 { self.xs.len() }
      #[protocol(iter)] pub fn items(self) -> [i32] { self.xs }
    }
  "#;
  write(root, "model/src/api.goo", methods);
  let caller = r#"
    fn main() {
      let record = Input { xs: [2, 3] };
      with record as batch {
        println(len(batch), batch.size(), Input::size(batch));
        for n in batch { println(n); }
      }
    }
    use model::data::Samples as Input;
  "#;
  write(root, "src/main.goo", caller);
  both(root, ".", "2 2 2\n2\n3\nend\n");
  for name in ["read", "finish", "size", "items"] {
    let hidden = methods.replace(&format!("pub fn {name}"), &format!("fn {name}"));
    write(root, "model/src/api.goo", &hidden);
    fails(
      root,
      &["check", "."],
      &format!("method `{name}` is private"),
    );
  }
  write(root, "model/src/api.goo", methods);
  write(
    root,
    "src/main.goo",
    &caller.replace("Input::size", "Input::len"),
  );
  fails(root, &["check", "."], "`len`");
}

#[test]
fn invalid_protocols_are_diagnosed_on_unused_declarations() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let cases = [
    (
      "#[protocol(enter)] fn open() {}",
      "requires a receiver method",
    ),
    (
      "#[protocol(unknown)] fn open(self) {}",
      "unknown protocol `unknown`",
    ),
    (
      "#[protocol(enter)] #[protocol(exit)] fn open(self) {}",
      "duplicate `#[protocol]`",
    ),
    (
      "#[protocol(exit)] fn close(self) -> bool { true }",
      "must return ()",
    ),
    ("#[protocol(enter)] fn open(self, n: i32) {}", "only `self`"),
    (
      "#[protocol(iter)] fn each(self) -> Self { self }",
      "must return an iterable",
    ),
    (
      "#[protocol(str)] fn chars(self) -> [str] { [] }",
      "must return str",
    ),
    (
      "#[protocol(len)] fn count(self) -> int { 1n }",
      "must return i32",
    ),
    (
      "#[protocol(len)] multi fn count(self) -> i32 { 0 }",
      "cannot be overloaded",
    ),
    (
      "#[protocol(enter)] fn open<T>(self) {}",
      "declare type parameters",
    ),
    (
      "#[protocol(enter)] fn open(self) {} fn enter(self) {}",
      "conflicts with an existing method",
    ),
    (
      "#[protocol(exit)] fn a(self) {} } impl Job { #[protocol(exit)] fn b(self) {}",
      "duplicate protocol `exit`",
    ),
    ("#[protocol(enter, exit)] fn open(self) {}", "expected `)`"),
  ];
  for (method, error) in cases {
    write(
      root,
      "test.goo",
      &format!("struct Job {{}} impl Job {{ {method} }}"),
    );
    fails(root, &["check", "test.goo"], error);
  }
  for declaration in ["fn open() {}", "struct Settings {}"] {
    write(
      root,
      "test.goo",
      &format!("#[protocol(enter)] {declaration}"),
    );
    fails(root, &["check", "test.goo"], "requires a receiver method");
  }
}
