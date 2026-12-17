use super::{expect, run};

#[test]
fn hexadecimal_floats_guide() {
  super::expect_guide(include_str!("../../rfcs/0062-hex-floats.md"));
}

#[test]
fn constant_and_runtime_conversions_round_once() {
  expect(
    r#"
    const TEXT: str = PARSED.hex();
    const PARSED: Binary64 = Binary64::fromhex(SOURCE);
    const SOURCE: str = "\x0b -0X.8p+1\r\t";
    const SMALLEST: float = float::fromhex("0.0000000000001p-1022");
    const NEG_ZERO: str = hex(float::fromhex("-1p-1075"));
    const LIMIT: str = float::fromhex("1.fffffffffffff7p1023").hex();
    const SKIP: bool = true || float::fromhex("1p1024") == float::fromhex("0x.");

    fn main() {
      assert(SKIP && SMALLEST == 5e-324 && TEXT == (-1.0).hex());
      println(TEXT, NEG_ZERO, LIMIT);
      for s in ["1.00000000000008", "1.00000000000018", ".fffffffffffff8p-1022"] {
        let n: Binary64 = Binary64::fromhex(s);
        println(n.hex(), n == float::fromhex(hex(n)));
      }
      for s in ["10", "\t -f. \r", "+iNF", "-inFiniTy", "-NaN"] {
        println(Binary64::fromhex(s).hex());
      }
      let zeros = "0" * 65536;
      println(float::fromhex("-0x1" + zeros + "p-262144").hex());
      println(float::fromhex("1.00000000000008" + zeros + "1").hex());
    }
    type Binary64 = float;
    "#,
    concat!(
      "-0x1.0000000000000p+0 -0x0.0p+0 0x1.fffffffffffffp+1023\n",
      "0x1.0000000000000p+0 true\n",
      "0x1.0000000000002p+0 true\n",
      "0x1.0000000000000p-1022 true\n",
      "0x1.0000000000000p+4\n",
      "-0x1.e000000000000p+3\n",
      "inf\n",
      "-inf\n",
      "nan\n",
      "-0x1.0000000000000p+0\n",
      "0x1.0000000000001p+0\n",
    ),
  );
}

#[test]
fn each_operand_runs_once_and_fields_take_priority() {
  expect(
    r#"
    type Number = float;
    fn raw() -> str { print("s"); "A.B" }
    fn get() -> float { print("v"); -0.5 }
    fn exit() -> i32 { float::fromhex({ return 7; }) }
    fn main() {
      let show_hex = (n: float) => n.hex();
      println(float::fromhex(raw()), Number::fromhex(raw()), get().hex(), hex(get()), get().show_hex());
      let xs = [[], [float::fromhex("a")]];
      let names = [[], [get().hex()]];
      let fields = [Option::None, Option::Some(float::fromhex(raw()))];
      println(xs, names, fields, exit());
      let r = Record { hex: (n: i32) => n + 1 };
      println(r.hex(8), Label::fromhex("ok"));
      let hex = (n: float) => n * 2;
      println(hex(get()));
    }
    struct Record { hex: (i32) => i32 }
    enum Label { fromhex(str) }
    "#,
    concat!(
      "ssvvv10.6875 10.6875 -0x1.0000000000000p-1 -0x1.0000000000000p-1 -0x1.0000000000000p-1\n",
      "vs[[], [10.0]] [[], [\"-0x1.0000000000000p-1\"]] [Option::None, Option::Some(10.6875)] 7\n",
      "9 Label::fromhex(\"ok\")\n",
      "v-1.0\n",
    ),
  );
}

#[test]
fn invalid_text_and_finite_overflow_fail_when_reached() {
  for s in [
    "",
    "0x",
    "1p+",
    "1_0",
    "1 0",
    "NaN(1)",
    r"1\0",
    r"\u{a0}a",
    "４",
    "1.fffffffffffff8p1023",
  ] {
    let src = format!(r#"fn main() {{ println(float::fromhex("{s}")); }}"#);
    for output in run(&src) {
      assert!(!output.status.success(), "{s} should fail");
      assert!(output.stdout.is_empty());
    }
  }
}
