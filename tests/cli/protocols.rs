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
      with batch = record {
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
fn cursor_roles_resolve_across_files_and_respect_method_visibility() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let adapter = r#"
    pub struct Data { item: i32 }
    impl Data {
      #[protocol(iter)]
      pub fn rows(self) -> state::Cursor<i32> {
        state::Cursor { item: Option::Some(self.item) }
      }
    }
  "#;
  let step = r#"
    impl<T> state::Cursor<T> {
      #[protocol(next)]
      pub fn pull(self) -> Option<(T, Self)> {
        Option::Some((self.item!, Self { item: Option::None }))
      }
    }
  "#;
  write(root, "model/src/api.goo", adapter);
  write(
    root,
    "model/src/state.goo",
    "pub struct Cursor<T> { item: Option<T> }",
  );
  write(root, "model/src/z.goo", step);
  write(
    root,
    "src/main.goo",
    r#"
    fn main() { println([x for x in Data { item: 9 }]); }
    use model::api::Data;
  "#,
  );
  both(root, ".", "[9]\n");
  write(root, "model/src/z.goo", "");
  write(root, "model/src/a.goo", step);
  both(root, ".", "[9]\n");
  for (file, src, method) in [("a", step, "pull"), ("api", adapter, "rows")] {
    let path = format!("model/src/{file}.goo");
    write(root, &path, &src.replace("pub fn", "fn"));
    fails(
      root,
      &["check", "."],
      &format!("method `{method}` is private"),
    );
    write(root, &path, src);
  }
  write(
    root,
    "model/src/a.goo",
    &step
      .replace("#[protocol(next)]", "")
      .replace("pull", "next"),
  );
  fails(root, &["check", "."], "`iter` must return an iterable");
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
      "must return None",
    ),
    ("#[protocol(enter)] fn open(self, n: i32) {}", "only `self`"),
    (
      "#[protocol(iter)] fn each(self) -> Self { self }",
      "must return an iterable",
    ),
    (
      "#[protocol(next)] fn advance(self) -> Option<i32> { Option::None }",
      "Option<(Item, Self)>",
    ),
    (
      "#[protocol(next)] fn step(self) -> Result<(i32, Self), ()> { Result::Err(()) }",
      "Option<(Item, Self)>",
    ),
    (
      "#[protocol(next)] fn step(self) -> Option<(Self, i32)> { Option::None }",
      "Option<(Item, Self)>",
    ),
    (
      "#[protocol(next)] fn step(self, n: i32 = 1) -> Option<(i32, Self)> { Option::None }",
      "requires only `self`",
    ),
    (
      "#[protocol(next)] fn step(self) -> Option<((), Self)> { Option::None } fn next(self) {}",
      "conflicts with an existing method",
    ),
    (
      "#[protocol(str)] fn chars(self) -> [str] { [] }",
      "must return str",
    ),
    (
      "#[protocol(float)] fn convert(self) -> str { \"1\" }",
      "must return float",
    ),
    (
      "#[protocol(i32)] fn convert(self, base: i32 = 10) -> i32 { base }",
      "requires only `self`",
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
  write(
    root,
    "test.goo",
    r#"
      struct Job<T> { item: T }
      impl<T> Job<T> {
        #[protocol(next)]
        fn step(self) -> Option<(T, Job<i32>)> { Option::None }
      }
    "#,
  );
  fails(root, &["check", "test.goo"], "Option<(Item, Self)>");
  for declaration in ["fn open() {}", "struct Settings {}"] {
    write(
      root,
      "test.goo",
      &format!("#[protocol(enter)] {declaration}"),
    );
    fails(root, &["check", "test.goo"], "requires a receiver method");
  }
}

#[test]
fn direct_and_nested_operators_enforce_visibility_in_each_package() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let library = r#"
    pub struct Point { x: i32, label: str }
    impl Point {
      #[protocol(add)]
      pub fn translate(self, n: i32) -> Self { Self { x: self.x + n, ..self } }
      #[protocol(getitem)]
      pub fn lookup(self, key: str) -> i32 { self.x }
      #[protocol(eq)]
      pub fn compare(self, other: Self) -> bool { self.x == other.x }
    }
    pub fn first(a: Point, b: Point) -> bool { [a] == [b] }
  "#;
  let header = r#"
    use model::api::{Point as P, first};
    fn main() {
      let a = P { x: 2, label: "a" };
      let b = P { x: 2, label: "b" };
      println(first(a, b));
  "#;
  write(root, "model/src/api.goo", library);
  write(
    root,
    "src/main.goo",
    &format!("{header} println((a + 1)[\"x\"], a == b, [a] == [b]); }}"),
  );
  both(root, ".", "true\n3 true true\n");
  for (name, use_site) in [
    ("translate", "a + 1"),
    ("lookup", "b[\"x\"]"),
    ("compare", "a != b"),
    ("compare", "[a] == [b]"),
    ("compare", "Option::Some([a]) == Option::Some([b])"),
  ] {
    let api = library.replace(&format!("pub fn {name}"), &format!("fn {name}"));
    write(root, "model/src/api.goo", &api);
    write(root, "src/main.goo", &format!("{header} {use_site}; }}"));
    fails(
      root,
      &["check", "."],
      &format!("method `{name}` is private"),
    );
  }
}

#[test]
fn operator_roles_are_explicit_and_their_inputs_are_checked() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for (method, use_site, message) in [
    (
      "#[property] fn cost(self, other: i32) -> i32 { other }",
      "",
      "property requires only",
    ),
    (
      "#[protocol(setitem)] fn update(self, key: i32) {}",
      "",
      "protocol `setitem` requires",
    ),
    (
      "#[protocol(setitem)] fn update(self, key: i32, value: str) {}",
      "p[0] = 3;",
      "expected str",
    ),
    (
      "#[protocol(setitem)] fn update(self, key: i32, value: str) {}",
      "p[0] += \"x\";",
      "simple assignment only",
    ),
    (
      "#[protocol(gt)] fn greater(self, key: i32) -> str { \"ok\" }",
      "let result: bool = p > 1;",
      "expected bool",
    ),
    (
      "#[protocol(add)] fn add(self) {}",
      "",
      "one required argument",
    ),
    (
      "#[protocol(getitem)] fn fetch(self, i: i32 = 0) {}",
      "",
      "one required argument",
    ),
    (
      "#[protocol(eq)] fn same(self, a: Self, b: i32) -> bool { true }",
      "",
      "one required argument",
    ),
    (
      "#[protocol(eq)] fn same(self, a: i32) -> bool { true }",
      "",
      "a second `Self`",
    ),
    (
      "#[protocol(eq)] fn same(self, a: Self) -> i32 { 1 }",
      "",
      "`bool` result",
    ),
    (
      "fn add(self, n: i32) -> Self { self }",
      "p + 1;",
      "invalid operands for Add",
    ),
    (
      "fn getitem(self, i: i32) -> i32 { i }",
      "p[0];",
      "cannot index",
    ),
    (
      "#[protocol(getitem)] fn fetch(self, i: str) -> str { i }",
      "p[2];",
      "expected str",
    ),
    (
      "#[protocol(getitem)] fn fetch(self, i: i32) -> i32 { i }",
      "p[2] = 3;",
      "indexed assignment requires",
    ),
    (
      "#[protocol(getitem)] fn fetch(self, i: i32) -> i32 { i }",
      "for v in p {}",
      "expected a sequence",
    ),
    (
      "#[protocol(add)] fn add(self, n: i32) -> i32 { n }",
      "p += 1;",
      "expected Point",
    ),
    (
      "#[protocol(add)] fn add(self, n: bool) -> Self { self }",
      "p + 1;",
      "expected bool",
    ),
    (
      "#[protocol(add)] fn add(self, n: i32) -> Self { self }",
      "1 + p;",
      "invalid operands",
    ),
  ] {
    write(
      root,
      "test.goo",
      &format!(
        "struct Point {{}} impl Point {{ {method} }} fn main() {{ let mut p = Point {{}}; {use_site} }}"
      ),
    );
    fails(root, &["check", "test.goo"], message);
  }
}
