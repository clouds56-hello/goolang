use super::{expect, run};

#[test]
fn padding_guide() {
  super::expect_guide(include_str!("../../rfcs/0068-padding.md"));
}

#[test]
fn alignments_signs_constants_and_snapshot_types() {
  expect(
    r#"
    const CODE: str = zfill("-005", 7);
    const HEX: bytes = b"\x03\xfe".center(5, b"\xff");
    const T: str = "茶".rjust(4, "🐍").ljust(6, "0");
    const SKIP: bool = true || "x".ljust(2, "") == b"x".center(2147483647).decode();

    fn main() {
      println(CODE, HEX.hex(), T, SKIP);
      println(repr("".ljust(3)), repr("x".rjust(4)), repr("ab".center(5)));
      println("a".center(4, "."), center("ab", 5, "."), "π" |> center(6, "猫"));
      println("é".ljust(4, "-"), "💿".rjust(4, "π").len());
      for data in ["", "-", "+", "007", "+9", "-9", "--", "−9", " 1"] {
        println(data.zfill(4), data.zfill(-2147483648) == data);
      }
      let mut buf: bytearray = b"XabY";
      let view = memoryview(buf)[1..3];
      let fill = memoryview(b"0\xff!")[1..2];
      let old: bytearray = buf.ljust(2);
      let field: bytearray = buf.center(7, fill);
      let padded: bytes = view.rjust(4, bytearray(b"\x00"));
      buf[1] = 90;
      println(buf.hex(), old.hex(), field.hex(), padded.hex(), view.ljust(5, b"\x23").hex());
      println(b"-5".zfill(5), view.zfill(4), bytearray(b"+").zfill(3));
      println([[], [view.zfill(3)]], [Option::None, Option::Some(buf.center(4))]);
    }
    "#,
    concat!(
      "-000005 ffff03feff 🐍🐍🐍茶00 true\n",
      "\"   \" \"   x\" \"  ab \"\n",
      ".a.. ..ab. 猫猫π猫猫猫\n",
      "é-- 4\n",
      "0000 true\n",
      "-000 true\n",
      "+000 true\n",
      "0007 true\n",
      "+009 true\n",
      "-009 true\n",
      "-00- true\n",
      "00−9 true\n",
      "00 1 true\n",
      "585a6259 58616259 ffff58616259ff 00006162 6162232323\n",
      "b'-0005' b'00ab' bytearray(b'+00')\n",
      "[[], [b'0ab']] [Option::None, Option::Some(bytearray(b'XZbY'))]\n",
    ),
  );
}

#[test]
fn receiver_width_and_fill_run_once_in_order() {
  expect(
    r#"
    fn val() -> str { print("v"); "id" }
    fn width() -> i32 { print("w"); 5 }
    fn fill() -> str { print("f"); "-" }
    fn first() -> i32 { ljust({ return 1; }, width(), fill()) }
    fn second() -> i32 { val().rjust({ return 2; }, fill()) }
    fn third() -> i32 { val() |> center(width(), { return 3; }) }

    fn main() {
      println(ljust(val(), width(), fill()));
      println(val().rjust(width(), fill()));
      println(val() |> center(width(), fill()));
      println(first(), second(), third());
      let mut x: bytearray = b"abc";
      let y = x.center({ x[0] = 90; 7 }, memoryview(x)[0..1]);
      println(x.hex(), y.hex());
      let f = (n: i32) => n - 2;
      println(Hook { zfill: f }.zfill(8), Box { x: 5 }.center(4));
      let ljust = (n: i32) => n + 1;
      println(ljust(8));
    }
    struct Hook { zfill: (i32) => i32 }
    struct Box { x: i32 }
    impl Box { fn center(self, n: i32) -> i32 { self.x * n } }
    "#,
    "vwfid---\nvwf---id\nvwf--id-\nvvw1 2 3\n5a6263 5a5a6162635a5a\n6 20\n9\n",
  );
}

#[test]
fn declared_functions_take_precedence_in_all_three_call_forms() {
  expect(
    r#"
    fn main() { println(center(3, 2), 4.center(7), 2 |> center(1)); }
    pub fn center(a: i32, b: i32) -> i32 { a + b }
    "#,
    "5 11 3\n",
  );
}

#[test]
fn padding_reaches_the_exact_encoded_size_limit() {
  expect(
    r#"
    fn main() {
      let text = "茶".rjust(16777214, " ");
      println(text.len(), text.endswith("茶"));
      let field = "".center(4194304, "🦀");
      println(field.len(), field.startswith("🦀"));
      let row = b"-1".zfill(16777216);
      println(row.len(), row[0], row[row.len() - 1]);
      let binary = bytearray(b"").ljust(16777216, b"\xff");
      println(binary.len(), binary[0]);
    }
    "#,
    "16777214 true\n4194304 true\n16777216 45 49\n16777216 255\n",
  );
}

#[test]
fn bad_fills_and_excessive_expansion_stop_execution() {
  for expr in [
    "\"\".center(1, \"\")",
    "\"abc\".rjust(-3, \"ab\")",
    "\"x\".ljust(5, \"é\")",
    "b\"\".rjust(0, b\"xx\")",
    "bytearray(b\"abc\").center(20, b\"\")",
    "memoryview(b\"abc\").ljust(1, memoryview(b\"--\"))",
    "\"\".zfill(2147483647)",
    "b\"0\".rjust(16777217)",
    "\"茶\".ljust(16777215)",
    "\"\".center(4194305, \"🦀\")",
    "\"❄\".rjust(4194305, \"🦀\")",
  ] {
    for output in run(&format!("fn main() {{ {expr}; println(42); }}")) {
      assert!(!output.status.success(), "{expr}");
      assert!(output.stdout.is_empty(), "{expr}");
    }
  }
}
