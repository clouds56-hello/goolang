use super::{expect, run};

#[test]
fn integer_bytes_guide() {
  super::expect_guide(include_str!("../../rfcs/0060-integer-bytes.md"));
}

#[test]
fn aliases_constants_zero_width_and_integer_sequences() {
  expect(
    r#"
    const MASK: int = Number::from_bytes(DATA, "little", true);
    const DATA: bytes = (-129).to_bytes(2, "little", true);
    const BIG: int = 1n << 100;
    const MINS: i32 = bit_length(-2147483648);
    const POWER: i32 = (BIG + 7).bit_count();
    const OK: bool = true || 256.to_bytes() == b"";
    const SKIP: bool = false && int::from_bytes(b"", "bad") == 1;

    fn main() {
      println(MASK, DATA.hex(), MINS, POWER, OK, SKIP);
      assert(0.to_bytes(0) == b"" && (-1n).to_bytes(3, "big", true) == b"\xff\xff\xff");
      assert(int::from_bytes([]) == 0 && ([] |> int::from_bytes) == 0);
      assert(int::from_bytes(b"", "little", true) == 0 && int::from_bytes(b"42") == 0x3432);
      assert(255.to_bytes() == b"\xff" && int::from_bytes(b"\xff") == 255);
      let buf: bytearray = b"\x01\x80";
      let signed = Number::from_bytes(buf, "little", true);
      let a = [[], [buf |> Number::from_bytes("big")]];
      let b = [Option::None, Option::Some(MASK.to_bytes(2, "big", true))];
      println(signed, a, b);
      println(int::from_bytes([252n, 0n], "big", true), int::from_bytes(range(3)), int::from_bytes({2, 1, 0}));
      println(bit_length(0), (-2147483648).bit_count(), (-2147483648).to_bytes(4, "big", true).hex());
      let bytes_be = (BIG - 1).to_bytes(13);
      println(bytes_be.hex(), int::from_bytes(bytes_be).bit_count());
    }

    type Number = int;
    "#,
    concat!(
      "-129 7fff 32 4 true false\n",
      "-32767 [[], [384]] [Option::None, Option::Some(b'\\xff\\x7f')]\n",
      "-1024 258 258\n",
      "0 1 80000000\n",
      "0fffffffffffffffffffffffff 100\n",
    ),
  );
}

#[test]
fn evaluation_order_works_with_both_byte_orders_and_declared_methods() {
  expect(
    r#"
    fn data() -> memoryview { print("d"); memoryview(b"?\xd4\xfe?")[1..3] }
    fn order() -> str { print("o"); "little" }
    fn flag() -> bool { print("s"); true }
    fn width() -> i32 { print("w"); 2 }
    fn n() -> int { print("n"); -300n }
    fn main() {
      println(data() |> int::from_bytes(order(), flag()));
      println(int::from_bytes(data(), order(), flag()));
      println(n().to_bytes(width(), order(), flag()).hex());
      println(to_bytes(n(), width(), order(), flag()).hex());
      println((n() |> to_bytes(width(), order(), flag())).hex());
      println(n().bit_count(), bit_length(n()), n() |> bit_count);
      let d = Digit::from_bytes(42);
      println(d.to_bytes(), d.bit_count(), Flag::from_bytes(1));
    }
    struct Digit { value: i32 }
    impl Digit {
      fn from_bytes(value: i32) -> Self { Self { value } }
      fn to_bytes(self) -> i32 { self.value }
      fn bit_count(self) -> i32 { 2 }
    }
    enum Flag { from_bytes(i32) }
    "#,
    "dos-300\ndos-300\nnwosd4fe\nnwosd4fe\nnwosd4fe\nnnn4 9 4\n42 2 Flag::from_bytes(1)\n",
  );
}

#[test]
fn integer_magnitudes_include_the_high_bit_at_the_scalar_limit() {
  expect(
    r#"
    fn main() {
      let upper = 16_777_216;
      let near = (1n << 134217727) + 1;
      let bytes_be = near.to_bytes(upper);
      println(bytes_be.len(), bytes_be[0], bytes_be[upper-1]);
      let restored = int::from_bytes(bytes_be);
      println(restored.bit_length(), restored.bit_count(), restored == near);
      let negative = -(1n << 134217727);
      let bytes_le = negative.to_bytes(upper, "little", true);
      println(bytes_le.len(), bytes_le[0], bytes_le[upper-1]);
      let round = int::from_bytes(memoryview(bytes_le), "little", true);
      println(round.bit_length(), round.bit_count(), round == negative);
    }
    "#,
    "16777216 128 1\n134217728 2 true\n16777216 0 128\n134217728 1 true\n",
  );
}

#[test]
fn invalid_widths_orders_ranges_and_overflows_fail() {
  for expr in [
    r#"(-1).to_bytes(0, "little", true)"#,
    r#"1.to_bytes(0)"#,
    r#"0.to_bytes(-1)"#,
    r#"0.to_bytes(16_777_217)"#,
    r#"(1n << 64).to_bytes(8)"#,
    r#"128.to_bytes(1, "big", true)"#,
    r#"(-129).to_bytes(1, "little", true)"#,
    r#"(-1n).to_bytes(9)"#,
    r#"0n.to_bytes(0, "Big")"#,
    r#"int::from_bytes(b"", "little\x00")"#,
    r#"int::from_bytes([-1])"#,
    r#"int::from_bytes([1n << 64])"#,
    r#"int::from_bytes(range(1_000_000_000))"#,
  ] {
    for output in run(&format!(
      "fn main() {{ let value = {expr}; println(true); }}"
    )) {
      assert!(!output.status.success(), "{expr} should fail");
      assert!(output.stdout.is_empty());
    }
  }
}
