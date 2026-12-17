use super::{expect, run};

#[test]
fn divmod_guide() {
  super::expect_guide(include_str!("../../rfcs/0066-divmod.md"));
}

#[test]
fn all_input_types_and_floor_identities() {
  expect(
    r#"
    fn main() {
      let a: (int, int) = divmod(7, 3);
      let b: (int, int) = 7.divmod(3n);
      let c: (int, int) = 7n |> divmod(3);
      let d: (int, int) = divmod(7n, 3n);
      println(a, b, c, d);
      let e: (float, float) = divmod(7, 3.0);
      let f: (float, float) = 7n.divmod(3.0);
      let g: (float, float) = 7.0 |> divmod(3);
      let h: (float, float) = divmod(7.0, 3n);
      let i: (float, float) = 7.0.divmod(3.0);
      println(e, f, g, h, i);
      for n in -127..128 {
        for m in -19..20 {
          if m == 0 { continue; }
          let (q, r) = n.divmod(m);
          assert(n == q * m + r);
          assert(r == 0 || (r < 0) == (m < 0));
          assert(abs(r) < abs(m));
        }
      }
    }
    "#,
    "(2, 1) (2, 1) (2, 1) (2, 1)\n(2.0, 1.0) (2.0, 1.0) (2.0, 1.0) (2.0, 1.0) (2.0, 1.0)\n",
  );
}

#[test]
fn signed_zero_rounding_and_numeric_extremes() {
  expect(
    r#"
    fn main() {
      let big = 2 ** 2000 + 1;
      let (q, r) = divmod(-big, 97);
      println(q * 97 + r == -big, r, q.bit_length());
      println(divmod(-2147483648, -1), divmod(7n, -3), divmod(-7, -3n));
      println(divmod(3, .5), 7n.divmod(-2.5), (-7.5) |> divmod(2n));
      println(divmod(1.0, .1), divmod(-9.0, -2.5), divmod(0.0, -3));
      let z = -0.0;
      let inf = float("inf");
      println(divmod(z, -4.0), divmod(z, 4.0), divmod(-6.0, -3.0));
      println(divmod(5e-324, -1.0), divmod(1.0, 5e-324));
      println(divmod(-3.0, inf), divmod(3.0, -inf), divmod(inf, 3.0));
      println(divmod(float("nan"), 4.0));
    }
    "#,
    concat!(
      "true 61 1994\n",
      "(2147483648, 0) (-3, -2) (2, -1)\n",
      "(6.0, 0.0) (-3.0, -0.5) (-4.0, 0.5)\n",
      "(9.0, 0.09999999999999995) (3.0, -1.5) (-0.0, -0.0)\n",
      "(0.0, -0.0) (-0.0, 0.0) (2.0, -0.0)\n",
      "(-1.0, -1.0) (inf, 0.0)\n",
      "(-1.0, inf) (-1.0, -inf) (nan, nan)\n",
      "(nan, nan)\n",
    ),
  );
}

#[test]
fn evaluation_order_inference_and_local_resolution() {
  expect(
    r#"
    fn note(n: i32) -> i32 { print(n); n }

    fn stop_first() -> i32 { divmod({ return 7; }, note(8)) }
    fn stop_second() -> i32 { divmod(note(3), { return 9; }) }

    fn main() {
      println(divmod(note(6), note(2)), note(7).divmod(note(3)), note(8) |> divmod(note(4)));
      println(stop_first(), stop_second());
      let pairs = [[], [divmod(7, 3)]];
      let fs = [[], [(-7.0).divmod(3)]];
      let opt = [Option::None, Option::Some(15 |> divmod(4))];
      let mapped = [1, 2, 3].map(n => n.divmod(2));
      println(pairs, fs, opt, mapped);
      let f = (v: i32) => v + 10;
      let call = Wrap { divmod: f };
      println(call.divmod(14), Units { n: 7 }.divmod(5));
      let divmod = (a: i32, b: i32) => a - b;
      println(divmod(5, 3));
    }
    struct Wrap { divmod: (i32) => i32 }
    struct Units { n: i32 }
    impl Units { fn divmod(self, n: i32) -> i32 { self.n * n } }
    "#,
    concat!(
      "627384(3, 0) (2, 1) (2, 0)\n",
      "37 9\n",
      "[[], [(2, 1)]] [[], [(-3.0, 2.0)]] [Option::None, Option::Some((3, 3))] [(0, 1), (1, 0), (1, 1)]\n",
      "24 35\n",
      "2\n",
    ),
  );
}

#[test]
fn a_declared_function_takes_precedence_in_each_call_form() {
  expect(
    r#"
    fn main() {
      println(divmod("foo", 2), "bar".divmod(3), "qua" |> divmod(4));
    }

    pub fn divmod(value: str, n: i32) -> str { value * n }
    "#,
    "foofoo barbarbar quaquaquaqua\n",
  );
}

#[test]
fn zero_divisors_and_out_of_range_float_conversions_stop_execution() {
  for expr in [
    "divmod(1, 0)",
    "divmod(-1n, 0n)",
    "1.0.divmod(-0.0)",
    "3 |> divmod(0.0)",
    "divmod(8.0, 0)",
    "divmod(1n << 4096, 1.0)",
    "divmod(0.25, 1n << 4096)",
  ] {
    for output in run(&format!("fn main() {{ {expr}; println(7); }}")) {
      assert!(!output.status.success(), "{expr}");
      assert!(output.stdout.is_empty(), "{expr}");
    }
  }
}
