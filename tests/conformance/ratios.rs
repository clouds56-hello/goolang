use super::{expect, run};

#[test]
fn integer_ratios_guide() {
  super::expect_guide(include_str!("../../rfcs/0061-integer-ratios.md"));
}

#[test]
fn exact_fractions_cover_subnormals_infinities_and_signed_zero() {
  expect(
    r#"
    const T: bool = 42n.is_integer() && is_integer(-0.0) && !0.5.is_integer();
    const BIG: int = ((1n << 4096) + 1).conjugate().real;
    const IM: int = BIG.imag;
    const Z: float = (-0.0).real.conjugate();
    const MIN: i32 = (-2147483648).real.conjugate();

    fn main() {
      let nan = float("nan");
      let inf = float("inf");
      println(T, IM, Z, Z.imag, MIN, MIN.imag);
      println(nan.is_integer(), is_integer(inf), is_integer(-inf), inf.conjugate(), nan.imag);
      let (n, d) = as_integer_ratio(BIG);
      println(n == BIG, n.bit_count(), d, 0.0.as_integer_ratio() == Z.as_integer_ratio());
      assert((-0.0).imag == 0.0 && 0.1.imag == 0.0 && BIG.real == BIG);
      let x = 5e-324;
      let (a, b) = x.as_integer_ratio();
      println(a, b.bit_length(), a / b == x, x.is_integer());
      let y = 1.7976931348623157e308;
      let (c, e) = y.as_integer_ratio();
      println(c.bit_length(), e, c / e == y, y.is_integer());
      let complex_value = complex(-3, 0.25);
      println(complex_value.real, complex_value.imag, complex_value.conjugate());
    }
    "#,
    concat!(
      "true 0 -0.0 0.0 -2147483648 0\n",
      "false false false inf 0.0\n",
      "true 2 1 true\n",
      "1 1075 true false\n",
      "1024 1 true true\n",
      "-3.0 0.25 (-3-0.25j)\n",
    ),
  );
}

#[test]
fn shared_fields_and_calls_evaluate_the_operand_once() {
  expect(
    r#"
    fn next() -> i32 { print("n"); -5 }
    fn big() -> int { print("b"); 1n << 80 }
    fn fraction() -> float { print("f"); -0.5 }
    fn exit() -> bool { is_integer({ return true; }) }
    fn main() {
      println(next().real, next().imag, conjugate(next()), next().is_integer());
      println(big().imag, is_integer(big()), big().real.bit_count());
      println(as_integer_ratio(next()), fraction() |> as_integer_ratio, fraction().real);
      let fractions = [[], [fraction().as_integer_ratio()]];
      let integers = [Option::None, Option::Some(next() |> as_integer_ratio)];
      let parts = [[], [big().imag, fraction().as_integer_ratio().1]];
      let starts = [[], [range(2).start]];
      let checks = [[], [memoryview(b"ok").readonly, fraction().is_integer()]];
      println(fractions, integers, parts, starts, checks, exit());
      let data = Reading { real: "red", imag: -2 };
      println(data.real, data.imag, data.conjugate(), data.is_integer(), data.as_integer_ratio());
    }
    struct Reading { real: str, imag: i32 }
    impl Reading {
      fn is_integer(self) -> str { self.real }
      fn as_integer_ratio(self) -> i32 { self.imag }
      fn conjugate(self) -> str { self.real.upper() }
    }
    "#,
    concat!(
      "nnnn-5 0 -5 true\n",
      "bbb0 true 1\n",
      "nff(-5, 1) (-1, 2) -0.5\n",
      "fnbff[[], [(-1, 2)]] [Option::None, Option::Some((-5, 1))] [[], [0, 2]] [[], [0]] [[], [true, false]] true\n",
      "red -2 RED red -2\n",
    ),
  );
}

#[test]
fn integer_fields_work_in_constants_and_preserve_precision() {
  expect(
    r#"
    const UNIT: int = (-4).denominator;
    const BIG: int = ((1n << 200) + 1).numerator;
    const MIN: int = (-2147483648).numerator;
    fn main() {
      for value in [-BIG, MIN, UNIT, 0n, BIG] {
        let (num, den) = value.as_integer_ratio();
        assert(num == value.numerator && den == value.denominator);
      }
      let fields = [[], [3.numerator, (-9n).denominator]];
      println(MIN, UNIT, BIG.bit_length(), fields);
    }
    "#,
    "-2147483648 1 201 [[], [3, 1]]\n",
  );
}

#[test]
fn package_functions_and_record_fields_keep_priority() {
  expect(
    r#"
    fn main() {
      println("abcd".is_integer(), true |> as_integer_ratio, 2.conjugate());
      let data = Item { numerator: "top", denominator: "bottom" };
      println(data.numerator, data.denominator);
    }
    fn is_integer(s: str) -> i32 { s.len() }
    fn as_integer_ratio(flag: bool) -> str { if flag { "yes" } else { "no" } }
    fn conjugate(n: i32) -> i32 { n * n }
    struct Item { numerator: str, denominator: str }
    "#,
    "4 yes 4\ntop bottom\n",
  );
}

#[test]
fn nonfinite_ratios_fail_when_evaluated() {
  for value in ["nan", "inf", "-inf"] {
    let src = format!(
      r#"fn main() {{ let n = float("{value}"); let p = n.as_integer_ratio(); println(p); }}"#
    );
    for output in run(&src) {
      assert!(!output.status.success(), "{value} has no integer ratio");
      assert!(output.stdout.is_empty());
    }
  }
}
