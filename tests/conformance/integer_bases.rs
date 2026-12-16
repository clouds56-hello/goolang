use super::{expect, run};

#[test]
fn integer_bases_guide() {
  super::expect_guide(include_str!("../../rfcs/0063-integer-bases.md"));
}

#[test]
fn bases_and_signs_apply_to_constants_and_every_buffer_kind() {
  expect(
    r#"
    const LIMIT: i32 = i32("-0x8000_0000", 0);
    const HIGH: int = int(LABEL, RADIX);
    const LABEL: str = hex((1n << 512) + 99);
    const RADIX: int = 16;
    const N: int = int(b"0b10", RADIX);
    const LONG: int = int("z" * 3073, 36);
    const OK: bool = true || i32("2147483648", 10) == int("", 1);
    const MSG: str = (-42).bin() + " " + oct(-42n) + " " + hex(-42);

    fn main() {
      assert(OK && int(HIGH.bin(), 0) == HIGH && int(HIGH.oct(), 8) == HIGH);
      assert(LONG == 36n ** 3073 - 1 && LONG == int(b"Z" * 3073, 36n));
      println(LIMIT, LIMIT.hex(), N, MSG);
      println("010".int(), "010".i32(8), b" -0B_101 ".int(0), "0_0".int(0));
      println("\u{3000}+０X_４f".int(0), "१_२".int(3n), "0x_z".int(36));
      println((0).hex(), 0n.oct(), bin(0), 0.0.hex(), b"\x00".hex());
      let mut data: bytearray = b"!3_f?";
      let view = memoryview(data)[1..4];
      data[1] = 52;
      println(int(view, 16), int(data[1..4], 16), "z" |> int(36));
      let large = 1n << 5000;
      println(int(large.hex(), 0) == large, int((-large).bin(), 2) == -large);
    }
    "#,
    concat!(
      "-2147483648 -0x80000000 2832 -0b101010 -0o52 -0x2a\n",
      "10 8 -5 0\n",
      "79 5 1223\n",
      "0x0 0o0 0b0 0x0.0p+0 00\n",
      "63 79 35\n",
      "true true\n",
    ),
  );
}

#[test]
fn calls_preserve_effects_type_inference_and_member_priority() {
  expect(
    r#"
    fn input() -> str { print("s"); "101" }
    fn base() -> int { print("b"); 2n }
    fn value() -> int { print("v"); -9n }
    fn exit() -> i32 { i32("bad", { return 7; }) }
    fn early() -> int { int({ return 6n; }, 1) }
    fn main() {
      println(int(input(), base()), input().i32(base()), input() |> int(base()));
      println(bin(value()), value().oct(), value() |> hex);
      let groups = [[], [bin(3), 2.oct(), 1n.hex()]];
      let words = [[], [b"1".int(2), memoryview(b"2").int(3)]];
      let nums = [[], ["12".i32(3)]];
      println(groups, words, nums, exit(), early());
      let r = Record { bin: (n: i32) => n + 1 };
      let oct = (n: i32) => n * n;
      println(r.bin(4), r.hex(), oct(3));
    }
    struct Record { bin: (i32) => i32 }
    impl Record { fn hex(self) -> i32 { self.bin(10) } }
    "#,
    concat!(
      "sbsbsb5 5 5\n",
      "vvv-0b1001 -0o11 -0x9\n",
      "[[], [\"0b11\", \"0o2\", \"0x1\"]] [[], [1, 2]] [[], [5]] 7 6\n",
      "5 11 9\n",
    ),
  );
}

#[test]
fn prefixes_scalars_and_separators_cross_input_blocks() {
  expect(
    r#"
    fn main() {
      for n in [8189, 8190, 8191, 8192, 8193, 16383] {
        let padding = " " * n;
        assert(int(padding + "0x_ff", 0) == 255n);
        assert(int(padding + "-\u{10d41}_१", 12) == -13n);
        assert(int(padding + "\u{2003}0o_７", 0) == 7n);
        let text = b"!" + b"0" * n + b"_11!";
        assert(int(memoryview(text)[1..n+4], 2) == 3n);
      }
      println("ok");
    }
    "#,
    "ok\n",
  );
}

#[test]
fn sign_and_prefix_count_toward_the_formatted_limit() {
  expect(
    r#"
    fn main() {
      println(bin(1n << 16777213).len());
      println(bin(-(1n << 16777212)).len());
      println(oct(1n << 50331641).len());
      println(oct(-(1n << 50331638)).len());
      println(hex(1n << 67108855).len());
      println(hex(-(1n << 67108851)).len());
    }
    "#,
    "16777216\n16777216\n16777216\n16777216\n16777216\n16777216\n",
  );
}

#[test]
fn invalid_digits_bases_and_overflows_fail_at_runtime() {
  for expr in [
    r#"bin(1n << 16777214)"#,
    r#"bin(-(1n << 16777213))"#,
    r#"oct(1n << 50331642)"#,
    r#"oct(-(1n << 50331639))"#,
    r#"hex(1n << 67108856)"#,
    r#"hex(-(1n << 67108852))"#,
    r#"int("00_1",0)"#,
    r#"int("0x_1_",16)"#,
    r#"int("0", 1n << 200)"#,
    r#"i32("80000000",16)"#,
    r#"i32("-80000001",16)"#,
    r#"int(b"\xff",32)"#,
    r#"int("a\0", 12)"#,
    r#"int("１.０", 10)"#,
  ] {
    for output in run(&format!("fn main() {{ println({expr}); }}")) {
      assert!(!output.status.success(), "{expr} should fail");
      assert!(output.stdout.is_empty());
    }
  }
}
