use super::{expect, run};

#[test]
fn expandtabs_guide() {
  super::expect_guide(include_str!("../../rfcs/0069-tab-stops.md"));
}

#[test]
fn tab_stops_measure_scalars_and_bytes_and_reset_on_cr_or_lf() {
  expect(
    r#"
    const HEADER: str = "a\tb".expandtabs();
    const RAW: bytes = expandtabs(b"\xff\t\t!", 3);
    const EMPTY: str = "\t\t".expandtabs(-2147483648);
    const SKIP: bool = true || "\t".expandtabs(2147483647) == "";
    fn main() {
      println(repr(HEADER), RAW.hex(), repr(EMPTY), SKIP);
      println(repr("a\tb\tc".expandtabs(4)));
      println(repr("\t\tX\r\n\tE\rX\tF".expandtabs(3)));
      println(repr("猫\tπ\t\n🍵\tY\r\t+".expandtabs(4)));
      println("é\tX".expandtabs(4).len(), "abc\x0b\tY".expandtabs(4).len());
      println("a\tb".expandtabs(0), expandtabs("abc", 2147483647));
      let mut data: bytearray = b"Xa\t\xffY";
      let before = memoryview(data)[1..4];
      let old: bytearray = data.expandtabs(4);
      let out: bytes = before.expandtabs(2);
      data[1] = 90;
      println(data.hex(), old.hex(), out.hex(), before.expandtabs().hex());
      println([[], [data.expandtabs()]], [Option::None, Option::Some(out.expandtabs(0))]);
    }
    "#,
    concat!(
      "\"a       b\" ff202020202021 \"\" true\n",
      "\"a   b   c\"\n",
      "\"      X\\r\\n   E\\rX  F\"\n",
      "\"猫   π   \\n🍵   Y\\r    +\"\n",
      "5 9\n",
      "ab abc\n",
      "585a09ff59 58612020ff59 6120ff 6120202020202020ff\n",
      "[[], [bytearray(b'XZ      \\xffY')]] [Option::None, Option::Some(b'a \\xff')]\n",
    ),
  );
}

#[test]
fn expandtabs_calls_evaluate_once_and_keep_the_original_input() {
  expect(
    r#"
    fn val() -> str { print("v"); "i\td" }
    fn width() -> i32 { print("w"); 3 }
    fn first() -> i32 { expandtabs({ return 1; }, width()) }
    fn second() -> i32 { val().expandtabs({ return 2; }) }

    fn main() {
      println(expandtabs(val(), width()));
      println(val().expandtabs(width()));
      println(val() |> expandtabs(width()));
      println(val() |> expandtabs());
      println(first(), second());
      let mut data: bytearray = b"a\t";
      let old = data.expandtabs({ data[0] = 90; 4 });
      let now = memoryview(data).expandtabs({ data[0] = 88; 2 });
      println(data.hex(), old.hex(), now.hex());
      let f = (n: i32) => n - 2;
      println(Hook { expandtabs: f }.expandtabs(8), Box { x: 5 }.expandtabs(4));
      let expandtabs = (n: i32) => n + 1;
      println(expandtabs(8));
    }
    struct Hook { expandtabs: (i32) => i32 }
    struct Box { x: i32 }
    impl Box { fn expandtabs(self, n: i32) -> i32 { self.x * n } }
    "#,
    "vwi  d\nvwi  d\nvwi  d\nvi       d\nv1 2\n5809 61202020 5a20\n6 20\n9\n",
  );
}

#[test]
fn package_function_takes_precedence_over_expandtabs() {
  expect(
    r#"
    fn main() { println(expandtabs(3, 2), 4.expandtabs(7), 2 |> expandtabs(1)); }
    pub fn expandtabs(a: i32, b: i32) -> i32 { a + b }
    "#,
    "5 11 3\n",
  );
}

#[test]
fn encoded_results_fit_even_when_upper_bounds_exceed_the_limit() {
  expect(
    r#"
    fn main() {
      let limit = 16 * 1024 * 1024;
      let text = "🍵\t".expandtabs(limit - 3);
      println(text.len(), text.startswith("🍵 "));
      let raw = b"a\tb\t".expandtabs(limit / 2);
      println(raw.len(), raw[limit / 2], raw[limit - 1]);
      let cr = "ab\rQ\t".expandtabs(limit - 3);
      println(cr.len(), cr.startswith("ab\rQ "));
      let lf = b"X\nY\t".expandtabs(limit - 2);
      println(lf.len(), lf[1], lf[limit - 1]);
    }
    "#,
    "16777213 true\n16777216 98 32\n16777216 true\n16777216 10 32\n",
  );
}

#[test]
fn excessive_expansion_fails_before_output() {
  for expr in [
    "\"\\t\".expandtabs(2147483647)",
    "b\"\\t\".expandtabs(16777217)",
    "\"🍵\\t\".expandtabs(16777214)",
    "b\"a\\tb\\t\".expandtabs(8388609)",
    "\"ab\\rQ\\t\".expandtabs(16777214)",
    "b\"X\\nY\\t\".expandtabs(16777215)",
    "bytearray(b\"\\t!\").expandtabs(16777216)",
    "memoryview(b\"//\\t/\")[2..3].expandtabs(2147483647)",
  ] {
    for output in run(&format!("fn main() {{ {expr}; println(7); }}")) {
      assert!(!output.status.success(), "{expr}");
      assert!(output.stdout.is_empty(), "{expr}");
    }
  }
}
