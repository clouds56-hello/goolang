use super::{Package, expect, expect_guide};

#[test]
fn multi_guide() {
  expect_guide(include_str!("../../rfcs/0307-multiple-dispatch.md"));
}

#[test]
fn saved_groups_use_the_callers_input_and_keep_the_bound_receiver() {
  expect(
    r#"
    type Cell = i32 | str;
    multi fn label(x: i32) -> str { f"n{x}" }
    multi fn label(x: str) -> str { f"s{x}" }
    fn apply<T>(x: T, using label: (T) => str) -> str { x.label() }
    fn forward<T, R>(x: T, using label: (T) => R) -> R { label(x) }
    fn context<T>(x: T, using label: (T) => str) -> str { apply(x) }

    struct Row { name: str }
    impl Row {
      multi fn write(self, x: i32) -> str { f"{self.name}={x}" }
      multi fn write(self, x: str) -> str { f"{self.name}:{x}" }
    }
    fn row() -> Row { println("created"); Row { name: "r" } }
    fn saved() -> (Cell) => str { row().write }

    fn main() {
      let f: (Cell) => str = label;
      let g = saved();
      let h: (Row, Cell) => str = Row::write;
      let xs: [Cell] = [3, "y"];
      for x in xs {
        println(f(x), g(x), h(Row { name: "t" }, x), forward(x), context(x));
      }
      println(xs.map(label));
    }
    "#,
    "created\nn3 r=3 t=3 n3 n3\nsy r:y t:y sy sy\n[\"n3\", \"sy\"]\n",
  );
}

#[test]
fn an_erased_parameter_requires_the_operation_to_be_passed_for_caller_dispatch() {
  expect(
    r#"
    multi fn label(x: i32) -> str { "number" }
    multi fn label<T>(x: T) -> str { "fallback" }
    fn erased<T>(x: T) -> str { label(x) }
    fn inferred<T>(x: T, using label: (T) => str) -> str { label(x) }
    fn main() {
      let x: i32 | str = 4;
      println(erased(x), inferred(x), inferred(4), inferred("x"));
    }
    "#,
    "fallback number number fallback\n",
  );
}

#[test]
fn generic_nullable_dispatch_uses_the_callers_layout() {
  expect(
    r#"
    multi fn tag(x: None) -> str { "none" }
    multi fn tag<T>(x: T) -> str { "some" }
    fn maybe<T>(x: T?) -> str { tag(x) }
    fn main() {
      let a: i32 | str = "x";
      let b: i32? = None;
      let c: i32? = 2;
      println(maybe(a), maybe::<i32 | str>(None), maybe::<i32?>(b), maybe::<i32?>(c));
    }
    "#,
    "some none none some\n",
  );
}

#[test]
fn the_combination_limit_applies_only_to_positions_that_affect_selection() {
  let source = |n: usize, input: &str| {
    let repeated = |field: &str| vec![field; n].join(", ");
    format!(
      "type Cell = i32 | str;
      multi fn select(_: i32, {}) {{}}
      multi fn select(_: str, {}) {{}}
      fn run(x: Cell) {{ select(x, {}); }}",
      repeated(input),
      repeated("_: Cell"),
      repeated("x")
    )
  };
  let common = Package::single(source(32, "_: Cell"));
  common.check().unwrap();
  let wide = Package::single(source(8, "_: i32"));
  let error = wide.check().unwrap_err();
  let message = wide.render(&error);
  assert!(message.contains("more than 256 combinations"), "{message}");
}

#[test]
fn references_require_every_parameter_and_check_the_full_result() {
  for (contract, expected) in [
    ("(i32 | str) => str", "no matching reference"),
    ("(i32 | str, bool) => str", "expected callback result str"),
  ] {
    let source = format!(
      r#"
      multi fn act(x: i32, flag: bool = true) -> i32 {{ x }}
      multi fn act(x: str, flag: bool = true) -> str {{ x }}
      fn main() {{ let f: {contract} = act; }}
      "#
    );
    let package = Package::single(&source);
    let error = package.check().unwrap_err();
    let message = package.render(&error);
    assert!(message.contains(expected), "{message}");
  }
}

#[test]
fn dispatch_uses_every_input_once_and_only_the_selected_defaults() {
  expect(
    r#"
    type Cell = i32 | str;
    fn read(n: i32) -> Cell {
      println("read", n);
      if n == 0 { "x" } else { n }
    }
    fn extra(s: str) -> str { println(s); s }
    multi fn join(a: str, b: i32, c: str = extra("text")) -> str { f"{a}{b}{c}" }
    multi fn join(b: str, a: i32, c: str = extra("number"), z: str = "") -> str { f"{a}{b}{c}{z}" }
    multi fn join<T>(a: T, b: T) -> str { "same" }

    fn main() {
      println(join(b: read(1), a: read(0)));
      println(join(a: read(2), b: read(0)));
      println(join(a: read(1), b: read(2)));
      println(join(a: read(0), b: read(0)));
    }
    "#,
    "read 1\nread 0\ntext\nx1text\nread 2\nread 0\nnumber\n2xnumber\nread 1\nread 2\nsame\nread 0\nread 0\nsame\n",
  );
}

#[test]
fn results_join_across_methods_generic_fallbacks_and_nullability() {
  expect(
    r#"
    struct Reader { delta: i32 }
    impl Reader {
      multi fn next(self, x: i32) -> i32 { x + self.delta }
      multi fn next<T>(self, x: T) -> T { x }
    }
    multi fn tag(v: None) -> str { "empty" }
    multi fn tag(v: str) -> str { v }
    multi fn tag(v: i32) -> str { str(v) }

    fn show(x: str | i32 | None) -> str {
      let reader = Reader { delta: 3 };
      tag(reader.next(x))
    }
    fn main() {
      println(show(1), show("red"), show(None));
    }
    "#,
    "4 red empty\n",
  );
}

#[test]
fn rejects_an_uncovered_or_ambiguous_combination_at_the_call() {
  for (cases, expected) in [
    (
      "multi fn pick(x: i32, y: str) {} multi fn pick(x: i32, y: i32) {}",
      "no matching overload",
    ),
    (
      "multi fn pick<T>(x: T, y: i32) {} multi fn pick<T>(x: str, y: T) {}",
      "ambiguous call",
    ),
  ] {
    let source = format!("{cases} fn test(x: str | i32) {{ pick(x, 1); }}");
    let package = Package::single(&source);
    let error = package.check().unwrap_err();
    let message = package.render(&error);
    assert!(
      message.contains(expected) && message.contains("(str, i32)"),
      "{message}"
    );
  }
}
