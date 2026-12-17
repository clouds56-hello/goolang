use super::expect;

#[test]
fn identifiers_guide() {
  super::expect_guide(include_str!("../../rfcs/0075-identifier-tests.md"));
}

#[test]
fn identifiers_distinguish_start_continuation_and_keyword_spelling() {
  expect(
    r#"
    const NAME: bool = "茶2".isidentifier();
    const MARK: bool = !isidentifier("\u{301}") && "e\u{301}".isidentifier();
    const NUMBER: bool = !"42".isidentifier() && "_42".isidentifier();
    fn source(value: str) -> str { print(">"); value }
    fn main() {
      assert(NAME && MARK && NUMBER);
      let good = ["a", "_", "_1", "class", "if", "fn", "海", "時2", "Ж", "\u{1c89}9",
        "a\u{1ccf0}", "a\u{301}", "\u{2118}", "a\u{b7}", "𠀀", "a\u{200c}", "b\u{200d}"];
      let bad = ["", "3", "\u{b7}", "\u{301}x", "🌟", "²", "x²", "a b", "a-b", "a.b",
        "x\n", "\tx", "a\0", "a\u{200b}", "\u{10ffff}", "\u{37a}"];
      println([s for s in good if !s.isidentifier()]);
      println([s for s in bad if s.isidentifier()]);
      println(source("_first").isidentifier(), isidentifier(source("part2")), source("0") |> isidentifier);
      println(b"key_2".decode().isidentifier());
    }
    "#,
    "[]\n[]\n>>>true true false\ntrue\n",
  );
}

#[test]
fn continuation_state_survives_utf8_blocks_and_closure_capture() {
  expect(
    r#"
    fn start(s: str) -> bool { s.isidentifier() }
    fn main() {
      for count in 8188..8196 {
        let prefix = "a" * count;
        for middle in ["0", "\u{301}", "\u{b7}", "𠀀", "\u{1ccf0}"] {
          let value = prefix + middle + "2" * 8200;
          assert(start(value));
          assert(!start(value + "!"));
          assert(!start("!" + value));
        }
        assert(!start(prefix + "\u{200b}" + "x"));
      }
      let cases = ["", "x", "3", "_a", "_2", "a-b", "class"];
      let results = [[], cases.map(s => s.isidentifier())];
      let reads = [() => s.isidentifier() for s in cases];
      println(results, reads[0](), reads[1](), reads[2]());
    }
    "#,
    "[[], [false, true, false, true, true, false, true]] false true false\n",
  );
}

#[test]
fn package_and_local_functions_named_isidentifier_take_precedence() {
  expect(
    r#"
    fn main() {
      println("42".isidentifier(), "a" |> isidentifier, isidentifier("ok"));
      let isidentifier = (n: i32) => n % 2 == 0;
      println(isidentifier(2));
    }
    fn isidentifier(value: str) -> i32 { value.len() }
    "#,
    "2 1 2\ntrue\n",
  );
}
