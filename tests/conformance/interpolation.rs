use super::{expect, run};

#[test]
fn interpolation_guide() {
  let guide = include_str!("../../rfcs/0022-interpolation.md");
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
fn braces_comments_escapes_and_nested_fields_use_the_expression_grammar() {
  expect(
    r#"
    fn f(k: i32) -> i32 { k + 1 }
    fn main() {
      println(f"".len(), f"abc".len(), "plain {name}", b"{{}}".decode());
      println(f"{{{{{1 + 2}}}}}::{.5}:{ /* } /* { */ */ "{" + "}" }");
      println(f"{ { "a": "b" }["a"]!r}, { { let v = 1; v + 1 } }".strip());
      println(f"{f"hello {f"{1}"}" + " there "}{["nice", "食"]}");
      println(f"\u{7b} {1 != 2} \u{7d} {!false} {b"\xff"} {f(2)}");
      println(f"{ // } this line is inside the field
        ("tea", 3).1 + 1
      } {match 3 { 1 => "one", _ => "many" }}");
      println(f" hi \"{1}\":\t{"cat"}\\ ".strip(), f"{1}{2}{3}", f"{f(1)}".len());
      println(f"{"a,b".split(",") |> map(x => f"<{x}>")}");
    }
    "#,
    concat!(
      "0 3 plain {name} {{}}\n",
      "{{3}}::0.5:{}\n",
      "\"b\", 2\n",
      "hello 1 there [\"nice\", \"食\"]\n",
      "{ true } true b'\\xff' 3\n",
      "4 many\n",
      "hi \"1\":\tcat\\ 123 1\n",
      "[\"<a>\", \"<b>\"]\n",
    ),
  );
}

#[test]
fn intrinsic_display_works_with_collections_captures_and_narrowing() {
  expect(
    r#"
    fn label(x: str | int | None) -> str {
      if x is str { return f"{x!r}"; }
      f"{x}"
    }
    fn main() {
      let str = "shadow\n";
      let repr = f"{str!r}";
      let v = (n: i32) => f"{n}~{repr}";
      println(v(3));
      println(f"{true} {None} {()} {range(3)} {memoryview(b"ab")}");
      println(f"{["pear", "🍇"]} { { "x": (42, false) } } {bytearray(b"abc")}");
      println(f"{label("tea")} {label(12n)} {label(None)}");
      let mut name = "old";
      let show = (n: i32) => f"{name}/{n}";
      name = "new";
      println(f"{show(4)} {name}");
    }
    "#,
    concat!(
      "3~\"shadow\\n\"\n",
      "true None () range(0, 3) memoryview(b'ab')\n",
      "[\"pear\", \"🍇\"] {\"x\": (42, false)} bytearray(b'abc')\n",
      "\"tea\" 12 None\n",
      "old/4 new\n",
    ),
  );
}

#[test]
fn fields_observe_order_once_and_stop_at_an_early_exit() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { print(n); n }
    fn some(x: Option<str>) -> Option<str> {
      Option::Some(f"{mark(1)}:{x?!r}:{mark(2)}")
    }
    fn early() -> i32 {
      f"{mark(3)}{ { return 7; } }{mark(4)}"
    }
    fn main() {
      println(f"{mark(5)}-{mark(6)}-{mark(7)}");
      if let Option::Some(s) = some(Option::Some("ha")) { println(s); }
      let _ = some(Option::None);
      println("done");
      println(early());
      for n in 0..4 {
        if n == 1 { f"{ {continue;} }"; }
        if n == 3 { f"{ {break;} }"; }
        println(f"{n}");
      }
    }
    "#,
    "5675-6-7\n121:\"ha\":2\n1done\n37\n0\n2\n",
  );
}

#[test]
fn package_constants_and_runtime_fields_agree_for_scalar_types() {
  expect(
    r#"
    const text: str = f"{APP} {{{MAJOR}}} {label!r} {f"{N + 2n}"} {3.25} {2j} {true} {None} {b"\x00"}";
    const label: str = f"{APP}\t\"{MAJOR}\"";
    fn main() {
      let app = "tea🍇";
      let major = 2;
      let name = f"{app}\t\"{major}\"";
      let n = 12n;
      let runtime = f"{app} {{{major}}} {name!r} {f"{n + 2n}"} {3.25} {2j} {true} {None} {b"\x00"}";
      println(runtime == text, text);
      println(f"{false && 1 / 0 == 0}", skipped);
    }
    const APP: str = "tea🍇";
    const MAJOR: i32 = 2;
    const N: int = 12;
    const skipped: bool = true || f"{1 / 0}" == "";
    "#,
    "true tea🍇 {2} \"tea🍇\\t\\\"2\\\"\" 14 3.25 2j true None b'\\x00'\nfalse true\n",
  );
}

#[test]
fn many_adjacent_fields_share_a_single_join() {
  let fields = "{42}".repeat(2048);
  let src = format!("fn main() {{ println(f\"{fields}\".len()); }}");
  expect(&src, "4096\n");
}

#[test]
fn interpolation_checks_utf8_size_before_evaluating_later_fields() {
  expect(
    r#"
    fn main() {
      let half = "🟢" * 2097152;
      println(f"{half}{half}".len());
    }
    "#,
    "4194304\n",
  );
  for output in run(
    r#"
    fn late() -> str { println("unexpected"); "extra" }
    fn main() {
      let half = "🟢" * 2097152;
      println(f"{half}x{half}{late()}");
    }
  "#,
  ) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
  }
}
