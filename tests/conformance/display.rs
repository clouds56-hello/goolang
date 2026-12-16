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

#[test]
fn record_and_enum_display_guide() {
  let guide = include_str!("../../rfcs/0025-data-display.md");
  let program = guide
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let output = guide
    .split_once("```text\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, output);
}

#[test]
fn generic_records_aliases_enum_payloads_and_empty_cases() {
  expect(
    r#"
    struct Empty {}
    struct Boxed<T> { x: T, i: i32 }
    enum Msg<T> { Reset, Read(T), Mark(T, str) }
    type Named = Boxed<str>;
    type Label = Msg<Named>;
    enum Tree { End, Node(str, [Tree]) }
    fn main() {
      let b = Named { i: 1, x: "📦\n" };
      let forms: [Label] = [Label::Reset, Label::Read(b), Label::Mark(b, "tag")];
      let tree = Tree::Node("r", [Tree::Node("l", [Tree::End]), Tree::End]);
      println(Empty {}, repr(b));
      println(forms);
      println(f"<{tree!r}>");
      let records: dict<str, Option<Named>> = {"x": Option::Some(b), "y": Option::None};
      println(records);
      let none: [Option<i32>] = [];
      println(none, tree == tree, forms == forms, b == b);
    }
    "#,
    r#"Empty {} Boxed { x: "📦\n", i: 1 }
[Msg::Reset, Msg::Read(Boxed { x: "📦\n", i: 1 }), Msg::Mark(Boxed { x: "📦\n", i: 1 }, "tag")]
<Tree::Node("r", [Tree::Node("l", [Tree::End]), Tree::End])>
{"x": Option::Some(Boxed { x: "📦\n", i: 1 }), "y": Option::None}
[] true true true
"#,
  );
}

#[test]
fn nested_escaping_and_captures_reuse_the_typed_representation() {
  expect(
    r#"
    struct Message { text: str, id: i32, data: memoryview }
    enum Event { Open, Sent(Message), Failed((str, i32)) }
    fn make(i: i32) -> Message {
      print(i);
      Message { data: memoryview(b"\x00a"), id: i, text: "say \"hi\"\\\t\n" }
    }
    fn main() {
      let events: [Event | None] = [Event::Sent(make(2)), None, Event::Open, Event::Failed(("x", 4))];
      println(events);
      let render = (e: Event) => f"{e}";
      println(render(Event::Sent(make(3))));
      let result: Result<Option<str>, Event> = Result::Ok(Option::Some("ok"));
      println(result, repr(result) == str(result));
    }
    "#,
    r#"2[Event::Sent(Message { text: "say \"hi\"\\\t\n", id: 2, data: memoryview(b'\x00a') }), None, Event::Open, Event::Failed(("x", 4))]
3Event::Sent(Message { text: "say \"hi\"\\\t\n", id: 3, data: memoryview(b'\x00a') })
Result::Ok(Option::Some("ok")) true
"#,
  );
}

#[test]
fn user_data_display_counts_labels_punctuation_and_quotes() {
  expect(
    r#"
    struct R { s: str }
    fn main() {
      let s = "x" * (16777216 - 11);
      println(str(R { s }).len());
    }
    "#,
    "16777216\n",
  );
  for expression in [
    r#"R { s: "x" * (16777216 - 10) }"#,
    r#"Message::Text("x" * (16777216 - 16))"#,
    r#"Message::Both(s, s)"#,
  ] {
    let program = format!(
      r#"
      struct R {{ s: str }}
      enum Message {{ Text(str), Both(str, str) }}
      fn main() {{
        let s = "🌛" * 2097152;
        println(str({expression}).len());
      }}
    "#
    );
    for output in run(&program) {
      assert!(!output.status.success(), "{expression}");
      assert!(output.stdout.is_empty());
    }
  }
}
