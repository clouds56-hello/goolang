use super::expect;

#[test]
fn real_formats_guide() {
  super::expect_guide(include_str!("../../rfcs/0078-real-formats.md"));
}

#[test]
fn round_once_and_choose_the_sign_after_rounding() {
  expect(
    r#"
    fn row(x: float) -> str {
      f"{x:.2f} {x:z.2f} {x: .0f} {x:+z.0f} {x:.1%}"
    }
    fn main() {
      for x in [-0.0, -0.0005, -0.125, 0.375, 1.125, 1.375, 2.5, 3.5, 2.675] {
        println(row(x));
      }
      println(f"{1.0:#.0f} {1.0:#.0E} {1.0:#.0g} {0.125:#.0%}");
      println(f"{-0.0:z} {-0.0:+z#} {0.0:.0} {0.0:#.0} {0.0:.2}");
    }
    "#,
    concat!(
      "-0.00 0.00 -0 +0 -0.0%\n",
      "-0.00 0.00 -0 +0 -0.1%\n",
      "-0.12 -0.12 -0 +0 -12.5%\n",
      "0.38 0.38  0 +0 37.5%\n",
      "1.12 1.12  1 +1 112.5%\n",
      "1.38 1.38  1 +1 137.5%\n",
      "2.50 2.50  2 +2 250.0%\n",
      "3.50 3.50  4 +4 350.0%\n",
      "2.67 2.67  3 +3 267.5%\n",
      "1. 1.E+00 1. 12.%\n",
      "0.0 +0.0 0e+00 0.e+00 0.0\n",
    ),
  );
}

#[test]
fn rounded_exponents_control_general_and_implicit_notation() {
  expect(
    r#"
    fn main() {
      for x in [5e-324, 0.00000999, 0.00009999, 0.0001, 0.1234, 9.99, 99.99, 999.99, 1e16, 1e100] {
        println(f"{x:.3g} {x:#.3g} {x:.3} {x:#.3} {x:.2E} {x:.0G}");
      }
      let x = 12345.678;
      println(f"{x:0=+14,.2f} {x:🌙^12.4g} {x:*>14_.1f}");
      println(f"{1e16:#} {10000.0:+012,} {1e-9:z#013_}");
    }
    "#,
    concat!(
      "4.94e-324 4.94e-324 4.94e-324 4.94e-324 4.94E-324 5E-324\n",
      "9.99e-06 9.99e-06 9.99e-06 9.99e-06 9.99E-06 1E-05\n",
      "0.0001 0.000100 0.0001 0.000100 1.00E-04 0.0001\n",
      "0.0001 0.000100 0.0001 0.000100 1.00E-04 0.0001\n",
      "0.123 0.123 0.123 0.123 1.23E-01 0.1\n",
      "9.99 9.99 9.99 9.99 9.99E+00 1E+01\n",
      "100 100. 1e+02 1.00e+02 1.00E+02 1E+02\n",
      "1e+03 1.00e+03 1e+03 1.00e+03 1.00E+03 1E+03\n",
      "1e+16 1.00e+16 1e+16 1.00e+16 1.00E+16 1E+16\n",
      "1e+100 1.00e+100 1e+100 1.00e+100 1.00E+100 1E+100\n",
      "+00,012,345.68 🌙1.235e+04🌙🌙 ******12_345.7\n",
      "1.e+16 +0,010,000.0 0_000_001.e-09\n",
    ),
  );
}

#[test]
fn conversion_and_bounds_match_folded_and_live_fields() {
  expect(
    r#"
    const DATA: str = f"{PRICE:+z09,.2f} {RATE:.0%} {COUNT:.0f}";
    const PRICE: float = -0.001;
    const RATE: float = 0.125;
    const COUNT: int = (1n << 53) + 1n;
    const SKIP: bool = true || f"{0.0:.16777216f}" == "";
    const SHORT: str = f"{1.5:.16777216g}";
    fn main() {
      assert(SKIP);
      let price = PRICE;
      let rate = RATE;
      let count = COUNT;
      assert(f"{price:+z09,.2f} {rate:.0%} {count:.0f}" == DATA);
      println(DATA, SHORT, f"{COUNT:d}");
      println(f"{2147483647:+.4e} {-1:.3f} {(1n << 100):.5g}");
    }
    "#,
    "+0,000.00 12% 9007199254740992 1.5 9007199254740993\n+2.1475e+09 -1.000 1.2677e+30\n",
  );
}

#[test]
fn extreme_values_handle_overflow_and_subnormal_digits() {
  expect(
    r#"
    fn tail(s: str, n: i32) -> str { s[s.len() - n..] }
    fn main() {
      for x in [float("inf"), float("-inf"), float("-nan"), 1.7976931348623157e308] {
        println(f"{x:+z#09,.1G} {x:.2e} {x: .3%}");
      }
      let tiny = 5e-324;
      let fixed = f"{tiny:.1074f}";
      println(fixed.len(), tail(fixed, 8), tail(f"{tiny:.323f}", 5), tail(f"{tiny:.324f}", 5));
      println(f"{tiny:.1300g}" == f"{tiny:.1075g}");
    }
    "#,
    concat!(
      "+00000INF inf  inf%\n",
      "-00000INF -inf -inf%\n",
      "+00000NAN nan  nan%\n",
      "+02.E+308 1.80e+308  inf%\n",
      "1076 47265625 00000 00005\n",
      "true\n",
    ),
  );
}

#[test]
fn formatted_numbers_respect_effects_conversions_and_shadowing() {
  expect(
    r#"
    fn mark(x: float) -> float { print(x); x }
    fn sample(x: Option<float>) -> Option<str> {
      Option::Some(f"{mark(2.0):.0%} {x!:.1f} {mark(3.0):.0e}")
    }
    fn main() {
      let float = (x: i32) => x * 2;
      let round = (x: i32) => x * 3;
      println(sample(Option::None), sample(Option::Some(1.25)));
      println(f"{9:.1f} {float(9):.2e} {round(9):.1%}");
      let labels = [() => f"{x:+z.1f} {x!s:>7.4}" for x in [-0.0, -1.25, 2.75]];
      println([label() for label in labels]);
    }
    "#,
    concat!(
      "2.02.03.0Option::None Option::Some(\"200% 1.2 3e+00\")\n",
      "9.0 1.80e+01 2700.0%\n",
      "[\"+0.0    -0.0\", \"-1.2    -1.2\", \"+2.8    2.75\"]\n",
    ),
  );
}
