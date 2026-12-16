use super::{expect, run};

#[test]
fn formatting_guide() {
  let src = include_str!("../../rfcs/0013-collection-display.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(
    src,
    r#"{"amy": 8, "lee": None} [("amy", 8), ("lee", None)]
{"a", "z"} range(3, -1, -1)
label "two\nlines" [true, false]
"#,
  );
}

#[test]
fn nested_forms_preserve_order_and_escaped_text() {
  expect(
    r#"
    const QUOTED: str = repr("海\t\n\"\\\0\x7f\u{2028}");
    fn note(i: i32) -> i32 { print(i); i }
    fn main() {
      let empty: set<i32> = set();
      let frozen: frozenset<str> = frozenset();
      let d: dict<i32, str> = {};
      let xs: [str] = [];
      println(empty, frozen, d, xs, (true,), {5,}, frozenset(["x"]));
      let mixed: [str | None | int] = ["raw", None, 1, "n"];
      println(mixed, str(mixed[0]), repr(mixed[0]), repr(None), (1.5, 4j, (), False));
      println(range(2), memoryview(b"hello")[1..4], bytearray(b"hi"));
      println({"one": [b"1", b"\xff"], "two": [b"2"]});
      println(QUOTED, repr("海\t\n\"\\\0\x7f\u{2028}"));
      println([note(1), note(2)], note(3));
    }
    "#,
    r#"set() frozenset() {} [] (true,) {5,} frozenset({"x",})
["raw", None, 1, "n"] raw "raw" None (1.5, 4j, (), false)
range(0, 2) memoryview(b'ell') bytearray(b'hi')
{"one": [b'1', b'\xff'], "two": [b'2']}
"海\t\n\"\\\0\x7f\u{2028}" "海\t\n\"\\\0\x7f\u{2028}"
123[1, 2] 3
"#,
  );
}

#[test]
fn joined_parts_survive_many_allocations() {
  let expected = (0..10000)
    .map(|i| format!("({i}, \"海🌙\")"))
    .collect::<Vec<_>>()
    .join(", ");
  expect(
    r#"
    fn main() {
      let pairs = range(10000).map(i => (i, "海🌙"));
      println(str(pairs));
    }
    "#,
    &format!("[{expected}]\n"),
  );
}

#[test]
fn repr_can_be_shadowed_by_a_package_function() {
  expect(
    "fn main() { println(repr(42)); } fn repr(n: i32) -> i32 { n + 1 }",
    "43\n",
  );
}

#[test]
fn shared_unicode_entries_cannot_expand_without_limit() {
  let outputs = run(
    r#"
    fn main() {
      let shared = "海🌙" * 32768;
      let entries = range(144).map(i => shared);
      println(repr(entries).len());
    }
    "#,
  );
  for result in outputs {
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
  }
}
