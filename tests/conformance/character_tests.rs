use super::expect;

#[test]
fn character_test_guide() {
  super::expect_guide(include_str!("../../rfcs/0054-character-tests.md"));
}

#[test]
fn unicode_levels_empty_values_and_block_boundaries() {
  expect(
    r#"
    const HEADER: bool = "茶2".isalnum() && b"A9".isalnum() && !b"A9".isalpha();
    const DIGIT: bool = "\u{1ccf0}".isdecimal() && !"\u{1ccf0}".isascii();
    const MARKS: bool = "e\u{301}".isprintable() && !"e\u{301}".isalpha();
    const ASCII: bool = b"\0\x7f".isascii() && !b"\x80".isascii();
    const EMPTY: bool = "".isprintable() && "".isascii() && !"".isdigit();
    fn main() {
      assert(HEADER && DIGIT && MARKS && ASCII && EMPTY);
      for s in ["\u{1c89}", "أ", "中", "ǅ", "ʰ", "é"] {
        assert(s.isalpha() && s.isalnum() && s.isprintable());
      }
      for s in ["²", "३", "²३²", "⅓", "四", "\u{1ccf0}", "\u{1c}", "\u{a0}", "", "A\u{301}"] {
        println(s.isascii(), s.isspace(), s.isalpha(), s.isalnum(),
          s.isdecimal(), s.isdigit(), s.isnumeric(), s.isprintable());
      }
      for s in ["\n", "\u{ad}", "\u{e000}", "\u{2028}", "\u{10ffff}"] {
        assert(!s.isprintable());
      }
      assert("\u{1c}\u{1f}\u{3000}\t".isspace() && !"\u{200b}".isspace());
      assert(b" \x0b\t\r\n".isspace() && !b"\x1c".isspace());
      assert(memoryview(b"\xff07\x80")[1..3].isdigit());
      let a: bytearray = b"";
      assert(a.isascii() && !a.isspace() && !a.isalnum());
      assert(!b"".isdigit() && !memoryview(a).isalpha() && memoryview(a).isascii());
      for n in 8189..8194 {
        let s = "A" * n + "𠀀" + "É" * 9000;
        assert(s.isalpha() && !s.isascii() && s.isprintable());
        assert(!(s + "0").isalpha() && (s + "0").isalnum());
        let data = b"\xff!" + b"1" * n + b"x";
        let v = memoryview(data)[1..][1..];
        assert(v[..n].isdigit() && v.isalnum() && !v.isdigit());
      }
    }
    "#,
    concat!(
      "false false false true false true true true\n",
      "false false false true true true true true\n",
      "false false false true false true true true\n",
      "false false false true false false true true\n",
      "false false true true false false true true\n",
      "false false false true true true true true\n",
      "true true false false false false false false\n",
      "false true false false false false false false\n",
      "true false false false false false false true\n",
      "false false false false false false false true\n",
    ),
  );
}

#[test]
fn ordinary_calls_and_methods_evaluate_their_input_once() {
  expect(
    r#"
    struct Rules { isascii: (i32) => i32 }
    fn read() -> str { print("r"); "茶" }
    fn data() -> bytearray { print("a"); b"02" }
    fn view() -> memoryview { print("v"); memoryview(b"  ") }
    fn stop() -> bool { isalpha({ return true; }) }
    fn main() {
      let rows = [[], [read().isalpha(), data().isdigit(), isspace(view())]];
      let labels = [Option::None, Option::Some(read().isprintable())];
      let rules = Rules { isascii: x => x * 2 };
      println(rows, labels, stop());
      let local_isascii = {
        let isascii = (x: i32) => x + 1;
        isascii(2)
      };
      println(local_isascii, rules.isascii(2), "茶".isascii());
      println(isalnum("4"), "A".isalnum(), 0.isnumeric());
    }
    fn isalnum(s: str) -> str { s + "!" }
    fn isnumeric(n: i32) -> i32 { n + 3 }
    "#,
    "ravr[[], [true, true, true]] [Option::None, Option::Some(true)] true\n3 4 false\n4! A! 3\n",
  );
}
