use super::{expect, run};

#[test]
fn reduction_guide() {
  super::expect_guide(include_str!("../../rfcs/0037-typed-reductions.md"));
}

#[test]
fn unseeded_and_seeded_sums_follow_numeric_addition_for_all_type_pairs() {
  use std::fmt::Write;

  let cases = [
    ("i32", "0", "3", "-2"),
    ("int", "0n", "9n", "-4n"),
    ("float", "0.0", "-6.75", "0.25"),
    ("complex", "0j", "(4 - 1j)", "(2 + 3j)"),
  ];
  let mut body = String::from("fn main() {\n");
  for (i, &(elem, zero, a, b)) in cases.iter().enumerate() {
    writeln!(body, "  let plain{i}: {elem} = sum([{a}, {b}]);").unwrap();
    writeln!(body, "  assert(plain{i} == {a} + {b});").unwrap();
    for (j, &(_, _, seed, _)) in cases.iter().enumerate() {
      let result = cases[i.max(j)].0;
      writeln!(body, "  let s{i}{j}: {result} = sum([{a}, {b}], {seed});").unwrap();
      writeln!(
        body,
        "  let e{i}{j}: {result} = list::<{elem}>().sum({seed});"
      )
      .unwrap();
      writeln!(body, "  assert(s{i}{j} == {seed} + {a} + {b});").unwrap();
      writeln!(body, "  assert(e{i}{j} == {seed} + {zero});").unwrap();
    }
  }
  body.push_str("  println(\"passed\");\n}");
  expect(&body, "passed\n");
}

#[test]
fn sums_keep_the_seed_and_input_snapshots_and_preserve_rounding_order() {
  expect(
    r#"
    fn items() -> [i32] { print("i"); [2147483647, 1, 3] }
    fn seed() -> int { print("s"); 2n }
    fn main() {
      println(items().sum(seed()), sum(items(), seed()));
      let original = 7;
      let mut xs = [1, 3];
      println(xs.sum({ xs = [9]; original }), xs, original);
      println(sum([], -0.0), [].sum(1n << 80), [].sum(3j));
      println([1e16, 1.0, -1e16].sum(), [1e16, -1e16, 1.0].sum());
      println([1e16, -1e16, 1.0].reversed().sum());
      println(range(3).sum(0.5), memoryview(b"AZ").sum(2n));
      println({7: "x", 5: "y"}.sum(1), frozenset([2, 4, 3]).sum(2j));
      println([2147483647].sum(1), [2147483647].sum(1n));
      let groups = [[Option::None], [Option::Some(range(4).sum(1n))]];
      let truth = [Option::None, Option::Some(any(memoryview(b"X")))];
      let wide = [Option::None, Option::Some(sum([], 3j))];
      assert(groups[1][0] == Option::Some(7n));
      assert(truth[1] == Option::Some(true) && wide[1] == Option::Some(3j));
    }
    "#,
    concat!(
      "isis2147483653 2147483653\n11 [9] 7\n-0.0 1208925819614629174706176 3j\n",
      "0.0 1.0\n0.0\n3.5 157\n13 (9+2j)\n-2147483648 2147483648\n",
    ),
  );
}

#[test]
fn truth_reductions_cover_scalar_and_collection_conversions() {
  expect(
    r#"
    fn main() {
      let empty: [complex] = [];
      assert(!empty.any() && empty.all());
      assert(![].any() && [].all());
      assert([true, false].any() && ![true, false].all());
      assert(![0, 0].any() && ![0n, 8n].all());
      assert(![0.0, -0.0].any() && [float("nan"), -0.5].all());
      assert([0j, 1j].any() && ![complex()].any());
      assert(![None].any() && ![None].all());
      assert(["月", "🌙"].all() && !["", "✨"].all());
      assert([b"\0", b"Z"].all() && ![b"\0", b""].all());
      assert(![bytearray(), bytearray(b"a")].all());
      assert([memoryview(b""), memoryview(b"\0")].any());
      assert(!range(0).any() && !range(3).all());
      assert([range(1), range(2)].all() && ![range(0)].any());
      assert(![[], [7]].all() && [[4], [8]].all());
      assert(![dict::<i32, str>(), {1:"x"}].all());
      assert([set::<str>(), {"",}].any());
      assert([frozenset([false])].all());
      assert(!{"": 5}.any() && {"x": 0}.all());
      assert(!memoryview(b"AB\0").all() && bytearray(b"\0Z").any());
      assert("a\0月".all() && !"".any());
      assert(!b"\0\0".any() && b"AB".all());
      assert(!zip().any(x => false) && zip().all(x => false));
      println("passed");
    }
    "#,
    "passed\n",
  );
}

#[test]
fn reduction_call_resolution_is_independent_of_builtin_arity() {
  expect(
    r#"
    struct F { any: () => i32, sum: (i32) => str }
    fn main() {
      let local_any = {
        let any = (s: str) => s + "!";
        any("yes")
      };
      let f = F { any: () => 7, sum: n => str(n + 2) };
      println(local_any, f.any(), f.sum(8), [true].any(), 4.all());
      println([1, 0].any(), [1, 0].sum(5));
    }
    fn all(i: i32) -> i32 { i + 1 }
    "#,
    "yes! 7 10 true 5\ntrue 6\n",
  );
}

#[test]
fn empty_sum_still_checks_conversion_of_its_initial_value() {
  for ty in ["float", "complex"] {
    let src = format!(
      r#"fn huge() -> int {{ print("s"); 1n << 2048 }}
      fn main() {{ println(list::<{ty}>().sum(huge())); }}"#
    );
    for out in run(&src) {
      assert!(!out.status.success());
      assert_eq!(out.stdout, b"s");
    }
  }
}

#[test]
fn range_reductions_agree_with_wide_arithmetic_and_direct_small_sums() {
  use std::fmt::Write;

  let mut src = String::from(
    r#"
    fn show(r: range) {
      let baseline = 1n << 90;
      let fixed = r.sum(31);
      let total = r.sum(baseline);
      assert(fixed == r.reversed().sum(31));
      assert(total == r.reversed().sum(baseline));
      assert(r.all() == r.reversed().all() && r.any() == r.reversed().any());
      println(fixed, total, r.any(), r.all());
    }
    fn main() {
    "#,
  );
  let mut expected = String::new();
  let values = [
    i32::MIN,
    i32::MIN + 1,
    -45,
    -1,
    0,
    1,
    39,
    i32::MAX - 1,
    i32::MAX,
  ];
  for start in values {
    for stop in values {
      for step in [i32::MIN, -i32::MAX, -8, -3, -2, -1, 1, 2, 3, 8, i32::MAX] {
        let (a, b, d) = (i128::from(start), i128::from(stop), i128::from(step));
        let n = if (b - a).signum() == d.signum() {
          ((b - a).abs() - 1) / d.abs() + 1
        } else {
          0
        };
        if n > i128::from(i32::MAX) {
          continue;
        }
        let sum = if n < 100 {
          (0..n).map(|i| a + d * i).sum::<i128>()
        } else {
          (2 * a + (n - 1) * d) * n / 2
        };
        let fixed = (sum + 31) as i32;
        let wide = sum + (1i128 << 90);
        let all = a % d != 0 || !(0..n).contains(&(-a / d));
        let any = n > 1 || n == 1 && a != 0;
        writeln!(src, "  show(range({start}, {stop}, {step}));").unwrap();
        writeln!(expected, "{fixed} {wide} {any} {all}").unwrap();
      }
    }
  }
  src.push('}');
  expect(&src, &expected);
}

#[test]
fn range_sum_checks_intermediate_magnitude_in_traversal_order() {
  let src = r#"
    fn main() {
      let high = 1n << 134217727;
      let max = high + (high - 1n);
      let r = range(1, -2, -1);
      assert(r.reversed().sum(max) == max);
      print("ok");
      r.sum(max);
      print("unreachable");
    }
  "#;
  for output in run(src) {
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"ok");
  }
}

#[test]
fn range_shortcuts_retain_explicit_predicates_and_the_order_of_real_addition() {
  expect(
    r#"
    fn start() -> int { print("s"); 4n }
    fn data() -> range { print("i"); range(-4, 5, 2) }
    fn main() {
      println(data().sum(start()), data().reversed().sum(start()));
      println(range(5).reversed().all(x => { print(x); x > 1 }));
      println(range(5).any(x => { print(x); x == 2 }));
      let big = 9007199254740992.0;
      assert(range(1, 3).sum(big) == (big + 1) + 2);
      assert(range(1, 3).reversed().sum(big) == (big + 2) + 1);
      assert(range(1, 3).sum(big) != range(1, 3).reversed().sum(big));
      assert(range(1, 3).sum(complex(big, 7)) == complex((big + 1) + 2, 7));
      println(range(2147483647).sum(0n), range(2147483647).sum());
    }
    "#,
    "isis4 4\n4321false\n012true\n2305843005992468481 1073741825\n",
  );
}
