use super::expect;

#[test]
fn round_guide() {
  super::expect_guide(include_str!("../../rfcs/0074-round.md"));
}

#[test]
fn folded_and_live_results_agree_on_signed_zero_and_widening() {
  expect(
    r#"
    const HALF: int = round(2.5);
    const LARGE: int = 2147483647.round(-1);
    const DECIMAL: float = round(2.675, 2);
    const WITH_NONE: int = (-3.5).round(None);
    const SMALL: float = round(-5e-324, 323);
    const ZERO: int = round(5, -(1n << 100));
    const BYPASS: bool = true || round(float("nan")) == 0;
    fn main() {
      println(HALF, LARGE, DECIMAL, WITH_NONE);
      println(SMALL.hex(), ZERO, BYPASS);
      println(round(2147483647, -1) == LARGE, round(2.675, 2) == DECIMAL);
    }
    "#,
    "2 2147483650 2.67 -4\n-0x0.0p+0 0 true\ntrue true\n",
  );
}

#[test]
fn rounding_types_flow_through_lists_lambdas_and_default_parameters() {
  expect(
    r#"
    fn choose(n: i32) -> float { round(2.675, n) }
    fn identity<T>(value: T) -> T { value }
    fn precision(x: float, n: int = -1) -> float { x.round(n) }
    fn main() {
      let xs = [[], [round(2.5), (-3.5).round(), round(1, None)]];
      let ys = [[], [2.5.round(0), 2.675 |> round(2), identity(round(-1.5, 0n))]];
      let zs = [Option::None, Option::Some(2.5.round(None))];
      let calls = [[], [choose(2)]];
      println(xs, ys, zs, calls);
      println(precision(15.0), precision(25.0), precision(-35.0, -1));
      let sizes: [int] = [round(3), round(7n, 5), round(15, -1)];
      println(sizes);
      let f = (x: float) => x |> round;
      println(f(1.5), f(2.5), f(-3.5));
    }
    "#,
    concat!(
      "[[], [2, -4, 1]] [[], [2.0, 2.67, -2.0]] [Option::None, Option::Some(2)] [[], [2.67]]\n",
      "20.0 20.0 -40.0\n",
      "[3, 7, 20]\n",
      "2 2 -4\n",
    ),
  );
}

#[test]
fn value_and_precision_run_once_in_source_order() {
  expect(
    r#"
    fn step(x: float) -> float {
      print("x");
      x
    }
    fn places(n: i32) -> i32 {
      print("n");
      n
    }
    fn main() {
      println(round(step(1.25), places(1)));
      println(step(-1.75).round(places(1)));
      println(step(-2.5) |> round(places(0)));
      let mut k = 0;
      let n = round({ k += 1; 145n }, { k *= 2; -1 });
      println(k, n);
      let snap = [() => round(2.675, i) for i in 0..4];
      println(snap[0](), snap[1](), snap[2](), snap[3]());
      let round = (n: i32) => n + 10;
      println(round(2));
    }
    "#,
    "xn1.2\nxn-1.8\nxn-2.0\n2 140\n3.0 2.7 2.67 2.675\n12\n",
  );
}

#[test]
fn signed_midpoints_extreme_precisions_and_nonfinite_floats() {
  expect(
    r#"
    fn main() {
      let places = 1n << 100;
      println(round(4, places), round(-42n, -places));
      println(round(-2.675, -places).hex(), round(2.675, places).hex());
      let small = float::fromhex("0x1p-1074");
      println(round(-small, 323).hex(), round(small, 324).hex());
      let big = float::fromhex("0x1.fffffffffffffp1023");
      println(round(big).bit_length(), round(-big, -309).hex());
      println(round(float("inf"), 2), round(float("-inf"), 2), round(float("nan"), 0));
      for n in [-1500, -500, 500, 1500, 2500] { println(n, round(n, -3)); }
      println(round(-2147483648, -1), round(2147483647, -1));
      println(round(123456789012345678905n, -1), round(123456789012345678915n, -1));
    }
    "#,
    concat!(
      "4 0\n",
      "-0x0.0p+0 0x1.5666666666666p+1\n",
      "-0x0.0p+0 0x0.0000000000001p-1022\n",
      "1024 -0x0.0p+0\n",
      "inf -inf nan\n",
      "-1500 -2000\n",
      "-500 0\n",
      "500 0\n",
      "1500 2000\n",
      "2500 2000\n",
      "-2147483650 2147483650\n",
      "123456789012345678900 123456789012345678920\n",
    ),
  );
}

#[test]
fn early_return_and_optional_inputs_stop_before_rounding() {
  expect(
    r#"
    fn extract(x: Option<float>, d: Option<i32>) -> Option<float> {
      Option::Some(round(x?, d?))
    }
    fn always(n: float) -> int {
      round(n, { return 42n; })
    }
    fn main() {
      println(extract(Option::Some(1.25), Option::Some(1)));
      println(extract(Option::None, Option::Some(1)));
      println(extract(Option::Some(1.25), Option::None));
      println(always(1.234));
      let values = [[], [round(8.5, None), 2n]];
      let kinds = [[], [2.15.round(1)]];
      println(values, kinds);
    }
    "#,
    "Option::Some(1.2)\nOption::None\nOption::None\n42\n[[], [8, 2]] [[], [2.1]]\n",
  );
}

#[test]
fn package_function_named_round_takes_precedence() {
  expect(
    r#"
    fn main() {
      println(round(3), 4 |> round);
    }
    fn round(x: i32) -> i32 { x * 2 }
    "#,
    "6 8\n",
  );
}

#[test]
fn invalid_integral_conversions_and_float_overflow_stop_execution() {
  for expr in [
    r#"round(float("inf"))"#,
    r#"round(float("-inf"), None)"#,
    r#"float("nan").round()"#,
    "round(1.7976931348623157e308, -308)",
    "round(-1.7976931348623157e308, -308)",
  ] {
    for output in super::run(&format!("fn main() {{ {expr}; println(42); }}")) {
      assert!(!output.status.success(), "{expr}");
      assert!(output.stdout.is_empty(), "{expr}");
    }
  }
}
