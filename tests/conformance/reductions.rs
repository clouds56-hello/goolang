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
      println(items().sum(seed()), items() |> sum(seed()));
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
      assert(![].any() && ([] |> all));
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
      let any = (s: str) => s + "!";
      let f = F { any: () => 7, sum: n => str(n + 2) };
      println(any("yes"), f.any(), f.sum(8), [true].any(), 4 |> all);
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
