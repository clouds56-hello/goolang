use super::{expect, run};

#[test]
fn modular_powers_guide() {
  super::expect_guide(include_str!("../../rfcs/0067-modular-powers.md"));
}

#[test]
fn signed_moduli_inverses_constant_folding_and_arbitrary_exponents() {
  expect(
    r#"
    const SMALL: int = pow(-2147483648, -2147483648, -2147483647);
    const REV: int = (3n).pow(-1, -11);
    const LARGE: int = pow(7n, 1000000000, 1000);
    const DORMANT: bool = true || pow(2, -1, 4) == pow(3, 2, 0);
    fn main() {
      println(SMALL, REV, LARGE, DORMANT);
      println(pow(0, 0, -1), pow(0, -3, 1), pow(0, -123, -1), pow(0, 0, 5));
      println(pow(5, -1, -23), pow(-5, -1, 23), pow(-5, -3, -23));
      println(pow(2, 10), 2 ** 10, 2.pow(10), 2 |> pow(10));
      println(pow(-2147483648, -2147483648, -2147483647), pow(1, 0, -2147483648));
      println(pow(2, 1n << 4096, 97), pow(2, -(1n << 4096), -97));
      let n = (1n << 4096) - 1;
      let inverse = pow(2, -1, n);
      println(inverse == 1n << 4095, pow(2, 4096, -n) == 1 - n);
    }
    "#,
    concat!(
      "-2147483646 -7 1 true\n",
      "0 0 0 1\n",
      "-9 9 -7\n",
      "1024 1024 1024 1024\n",
      "-2147483646 -2147483647\n",
      "61 -62\n",
      "true true\n",
    ),
  );
}

#[test]
fn single_evaluation_early_returns_and_call_precedence() {
  expect(
    r#"
    fn log(n: i32) -> i32 { print(n); n }

    fn first() -> int { pow({ return 21; }, log(1), log(2)) }
    fn second() -> int { pow(log(3), { return 22; }, log(4)) }
    fn third() -> int { pow(log(5), log(6), { return 23; }) }

    fn main() {
      println(pow(log(2), log(3), log(5)));
      println(log(7).pow(log(2), log(3)));
      println(log(4) |> pow(log(3), log(9)));
      println(first(), second(), third());
      let pairs = [[], [pow(2, 3, 5)]];
      let opts = [Option::None, Option::Some(3 |> pow(-1, 11))];
      let plain = [[], [pow(2, 7)]];
      println(pairs, opts, plain);
      println([1, 2, 3].map(n => n.pow(-1, 11)));
      let callback = (a: i32, b: i32) => a - b;
      let r = Wrap { pow: callback };
      println(r.pow(5, 3), Offset { x: 10 }.pow(2, 3));
      let pow = (a: i32, b: i32, c: i32) => a + b + c;
      println(pow(1, 2, 3));
    }
    struct Wrap { pow: (i32, i32) => i32 }
    struct Offset { x: i32 }
    impl Offset { fn pow(self, n: i32, p: i32) -> i32 { self.x + n * p } }
    "#,
    concat!(
      "2353\n",
      "7231\n",
      "4391\n",
      "35621 22 23\n",
      "[[], [3]] [Option::None, Option::Some(4)] [[], [128]]\n",
      "[1, 6, 4]\n",
      "2 16\n",
      "6\n",
    ),
  );
}

#[test]
fn user_defined_powers_shadow_the_builtin() {
  expect(
    r#"
    fn main() {
      println(pow("one", 2, "!"), "go".pow(3, "?"), "up" |> pow(2, "."));
    }

    pub fn pow(text: str, n: i32, end: str) -> str { text * n + end }
    "#,
    "oneone! gogogo? upup.\n",
  );
}

#[test]
fn invalid_moduli_missing_inverses_and_negative_plain_powers_stop_execution() {
  for expr in [
    "pow(1, 2, 0)",
    "pow(1, -1, 0n)",
    "pow(0, -3, 17)",
    "6.pow(-1, -9)",
    "(-8) |> pow(-17n, 4)",
    "pow(0n, -4000, 1n << 4096)",
    "pow(2, -1)",
    "2 ** -1",
  ] {
    for output in run(&format!("fn main() {{ {expr}; println(42); }}")) {
      assert!(!output.status.success(), "{expr}");
      assert!(output.stdout.is_empty(), "{expr}");
    }
  }
}
