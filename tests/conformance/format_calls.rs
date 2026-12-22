use super::expect;

#[test]
fn checked_format_calls_guide() {
  super::expect_guide(include_str!("../../rfcs/0115-format-calls.md"));
}

#[test]
fn the_default_and_empty_specification_use_ordinary_display() {
  expect(
    r#"
    struct Item { id: i32, title: str }
    fn main() {
      let packet = Item { id: 3, title: "雪" };
      println(format(packet), packet.format(""));
      println(format(true), format(None), ().format(), format("a\nb"));
      println(format((1,)), format(["a", "b"], ""), format(Option::Some(3)));
      println(format(b"goo"), bytearray(b"goo").format(), format(memoryview(b"X")));
      println(format(2..5), format([1, 2].reversed()), format(-0.0, ""));
    }
    "#,
    concat!(
      "Item { id: 3, title: \"雪\" } Item { id: 3, title: \"雪\" }\n",
      "true None None a\n",
      "b\n",
      "(1,) [\"a\", \"b\"] Option::Some(3)\n",
      "b'goo' bytearray(b'goo') memoryview(b'X')\n",
      "range(2, 5) [2, 1] -0.0\n",
    ),
  );
}

#[test]
fn calls_accept_the_integer_real_and_complex_presentations() {
  expect(
    r##"
    fn main() {
      println(31.format("#06x"), format(255, "#010_b"), (-12345).format("+012,d"));
      println(format(1n << 100, "#_X"), format(0x1f319, "*^3c"));
      println(format(0.125, ".1%"), (-0.0).format("+z.2f"), format(1n << 20, ".2e"));
      println(format(1.25 - 2j, "+.1f"), 2j.format("^10.2f") + "|");
      println(format(3.125, ".2f"), format(3.375, ".2f"), (-0.0).format("+.1f"));
    }
    "##,
    concat!(
      "0x001f 0b1111_1111 -000,012,345\n",
      "0X10_0000_0000_0000_0000_0000_0000 *🌙*\n",
      "12.5% +0.00 1.05e+06\n",
      "+1.2-2.0j 0.00+2.00j|\n",
      "3.12 3.38 -0.0\n",
    ),
  );
}

#[test]
fn fill_and_precision_operate_on_decoded_unicode_scalars() {
  expect(
    r#"
    fn main() {
      println("猫👋abc".format("🌙^6.2s"), format("Q", "{<4"), "A".format("}>3"));
      println(format("e\u{301}a", ".2"), format("{}", ":^4"), format("☕", "🔥>3"));
      println(format("a", "\0^3s").encode().hex(), "b".format("\n<3").encode().hex());
      println(format(repr("a\n"), ".>8"), format(str([1, 2]), ">8"));
      println(ascii("雪").format("*^12"), format("ab", ".0") == "");
    }
    "#,
    concat!(
      "🌙🌙猫👋🌙🌙 Q{{{ }}A\n",
      "é :{}: 🔥🔥☕\n",
      "006100 620a0a\n",
      "...\"a\\n\"   [1, 2]\n",
      "**\"\\u96ea\"** true\n",
    ),
  );
}

#[test]
fn formats_can_be_forward_declared_and_dead_conversions_are_skipped() {
  expect(
    r##"
    const TAG: str = format(CODE, HEX);
    const PAIR: str = 12.format(DIGITS) + ":" + format(5, DIGITS);
    const HALF: str = format(0.5, RATE);
    const C: str = (1.0 + 2j).format(".1f");
    const SIMPLE: str = format(false, EMPTY);
    const SAFE: bool = true || format(-1, "c") == "";
    const SKIP: bool = false && (-1).format("c") == "";
    const CODE: i32 = 29;
    const HEX: str = "#" + "06X";
    const DIGITS: str = "02d";
    const RATE: str = f".{2}%";
    const EMPTY: str = "";
    fn main() {
      println(TAG, PAIR, HALF, C, SIMPLE, SAFE, SKIP);
      println(TAG == CODE.format(HEX), HALF == 0.5.format(RATE), format(None));
    }
    "##,
    concat!(
      "0X001D 12:05 50.00% 1.0+2.0j false true false\n",
      "true true None\n",
    ),
  );
}

#[test]
fn a_shared_specification_keeps_the_defaults_of_each_value_type() {
  expect(
    r#"
    const LABEL: str = format("x", WIDTH);
    const COUNT: str = 3.format(WIDTH);
    const WIDTH: str = "4";
    fn main() {
      println(LABEL + "|" + COUNT, 2j.format(WIDTH) + "|" + format("y", WIDTH));
      println(format(1.0, WIDTH) + "|" + 7n.format(WIDTH));
    }
    "#,
    "x   |   3   2j|y   \n 1.0|   7\n",
  );
}

#[test]
fn a_typed_function_reference_formats_one_value_at_a_time() {
  expect(
    r##"
    type Show = (i32) => str;
    fn apply<T, U>(f: (T) => U, x: T) -> U { f(x) }
    fn show(x: i32, render: Show = format) -> str { render(x) }
    fn main() {
      let show_pair: ((str, i32)) => str = format;
      let integer: (int) => str = format;
      println(show_pair(("X", 9)), integer(10000000000n));
      println(apply(format, 12), [2, 5].map(format), ("a", "b").map(format));
      let label: Show = if true { format } else { n => n.format("04d") };
      println(show(8), label(8), show(8, n => n.format("03d")));
      println([1, 2].map(x => x.format(HEX)), [(2, 3), (4, 5)].map(format));
    }
    const HEX: str = "#04X";
    "##,
    concat!(
      "(\"X\", 9) 10000000000\n",
      "12 [\"2\", \"5\"] [\"a\", \"b\"]\n",
      "8 8 008\n",
      "[\"0X01\", \"0X02\"] [\"(2, 3)\", \"(4, 5)\"]\n",
    ),
  );
}

#[test]
fn ordinary_and_uniform_calls_prefer_methods_and_explicit_dots_can_call_fields() {
  expect(
    r##"
    struct Card { number: i32 }
    impl Card {
      fn format(self, mark: str = "!") -> str { mark + self.number.format("02d") }
    }
    struct Field { format: (str) => str }
    fn main() {
      let card = Card { number: 7 };
      let marker = "?";
      println(format(card), card.format(), format(card, marker), card.format(marker));
      println([card].map(format), [card].map(c => c.format()));
      let field = Field { format: s => "label " + s };
      println(field.format(marker), 7.format("#04x"), format(9));
      let format = (n: i32) => n + 1;
      println(format(card), card.format(), 8.format(), format(9), f"{card}");
    }
    "##,
    concat!(
      "!07 !07 ?07 ?07\n",
      "[\"Card { number: 7 }\"] [\"!07\"]\n",
      "label ? 0x07 9\n",
      "!07 !07 9 10 Card { number: 7 }\n",
    ),
  );
}

#[test]
fn lexical_functions_win_and_interpolation_remains_intrinsic() {
  expect(
    r#"
    fn main() {
      let spec = "ok";
      println(format(3, spec), 3.format(spec), f"{3:02d}");
      let format = (v: str) => "inner " + v;
      println("x".format(), format("y"), f"{"z":.>4}");
    }
    fn format(n: i32, text: str) -> str { f"{n}-{text}" }
    "#,
    concat!("3-ok 3-ok 03\n", "inner x inner y ...z\n",),
  );
}

#[test]
fn the_value_runs_once_and_an_early_exit_skips_the_conversion() {
  expect(
    r#"
    fn note(n: i32) -> i32 { print(n); n }
    fn maybe(n: i32) -> str {
      format(if n == 0 { return "none"; } else { note(n) }, "03d")
    }
    fn stop() -> str { format({ return "early"; }, "d") }
    fn main() {
      println(note(1).format("02d"), format(note(2), "02d"), note(3).format());
      println(maybe(0), maybe(4), stop());
      let mut amount = 8;
      let result = format({ amount += 1; amount }, "03d");
      println(amount, result);
      println(true || format(note(-1), "c") == "", false && note(-1).format("c") == "");
    }
    "#,
    concat!(
      "12301 02 3\n",
      "4none 004 early\n",
      "9 009\n",
      "true false\n",
    ),
  );
}

#[test]
fn formatted_results_supply_evidence_to_other_expressions() {
  expect(
    r#"
    fn run(f: (str) => i32) -> i32 { f("ok") }
    fn main() {
      println([[], [format(3)]], [[], [2.format("03d")]]);
      let rates = [0.1, 0.12].map(n => format(n, ".0%"));
      println(" ".join(rates), [1, 2].map(format).map(len).sum());
      println(run(s => format(s, ".>4").len()), format(42, "X").len());
    }
    "#,
    concat!("[[], [\"3\"]] [[], [\"002\"]]\n", "10% 12% 2\n", "4 2\n",),
  );
}

#[test]
fn format_calls_check_values_only_when_the_conversion_runs() {
  for call in [
    r#"format(note(-1), "c")"#,
    r#"note(55296).format("c")"#,
    r#"note(1114112).format("c")"#,
    r#"format(note(1), "016777216,d")"#,
    r#"format(note(2), "🌙>4194305d")"#,
  ] {
    let source = format!(
      r#"fn note(n: i32) -> i32 {{ print("seen"); n }}
      fn main() {{
        let value = {call};
        print("finished");
      }}"#
    );
    for output in super::run(&source) {
      assert!(!output.status.success(), "{call}");
      assert_eq!(output.stdout, b"seen", "{call}");
    }
  }
}
