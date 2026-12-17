use super::expect;

#[test]
fn range_patterns_guide() {
  super::expect_guide(include_str!("../../rfcs/0073-integer-range-patterns.md"));
}

#[test]
fn open_ends_and_inclusive_extremes_are_exact() {
  expect(
    r#"
    fn scale(n: i32) -> i32 {
      match n {
        ..=-2147483648 => 1,
        -2147483647..-1 => 2,
        -1 | 0 | 1 => 3,
        2..2147483647 => 4,
        2147483647.. => 5,
      }
    }
    fn classify(n: int) -> str {
      match n {
        ..-9223372036854775808n => "under",
        -9223372036854775808..0 => "left",
        0..=0 => "zero",
        1..1000000000000000000000000000000 => "right",
        v @ 1000000000000000000000000000000n.. => f"huge {v}",
      }
    }
    fn main() {
      for n in [-2147483648, -2147483647, -2, -1, 0, 1, 2, 2147483646, 2147483647] {
        println(n, scale(n));
      }
      let limit = 10n ** 30n;
      for n in [-9223372036854775809n, -9223372036854775808n, -1n, 0n, 1n, limit - 1, limit, limit + 1] {
        println(classify(n));
      }
      match 5 { v @ ..=2147483647 => println(v) }
      match -2147483648 { -2147483648.. => println("all") }
    }
    "#,
    concat!(
      "-2147483648 1\n",
      "-2147483647 2\n",
      "-2 2\n",
      "-1 3\n",
      "0 3\n",
      "1 3\n",
      "2 4\n",
      "2147483646 4\n",
      "2147483647 5\n",
      "under\n",
      "left\n",
      "left\n",
      "zero\n",
      "right\n",
      "right\n",
      "huge 1000000000000000000000000000000\n",
      "huge 1000000000000000000000000000001\n",
      "5\n",
      "all\n",
    ),
  );
}

#[test]
fn range_fields_work_in_typed_unions_structs_and_recursive_enums() {
  expect(
    r#"
    type Input = str | i32 | int | None;
    enum Branch { Tip(i32), Node(Branch, Branch) }
    struct Sample { temp: i32, valid: bool }
    fn inspect(input: Input) -> str {
      match input {
        v @ 0..=255: i32 => f"byte {v}",
        (..0: i32) | (256..: i32) => "outside",
        ..0: int => "negative",
        n @ 0..: int => f"natural {n}",
        None => "absent",
        s: str => s,
      }
    }
    fn active(input: Branch) -> bool {
      match input {
        Branch::Tip(..=0) => false,
        Branch::Tip(1..) => true,
        Branch::Node(Branch::Tip(-9..0), _) => false,
        Branch::Node(a, b) => active(a) || active(b),
      }
    }
    fn reading(r: Sample) -> str {
      match r {
        Sample { valid: false, .. } => "bad",
        Sample { temp: ..0, .. } => "ice",
        Sample { temp: n @ 0..100, .. } => f"{n} C",
        Sample { temp: 100.., valid: true } => "steam",
      }
    }
    fn main() {
      let values: [Input] = [-1, 255, 256, -1n, 0n, 23n, None, "hi"];
      for v in values { println(inspect(v)); }
      for n in [-10, -9, -1, 0, 1, 100] {
        let tree = Branch::Node(Branch::Tip(n), Branch::Tip(1));
        println(active(tree), reading(Sample { temp: n, valid: n != -9 }));
      }
    }
    "#,
    concat!(
      "outside\n",
      "byte 255\n",
      "outside\n",
      "negative\n",
      "natural 0\n",
      "natural 23\n",
      "absent\n",
      "hi\n",
      "true ice\n",
      "false bad\n",
      "false ice\n",
      "true 0 C\n",
      "true 1 C\n",
      "true steam\n",
    ),
  );
}

#[test]
fn integer_tests_preserve_rests_suffixes_and_traversal_order() {
  expect(
    r#"
    fn describe(xs: [i32]) -> str {
      match xs {
        [] => "empty",
        [(..0), ..] => "negative",
        [0..=9] => "digit",
        [10..] => "large",
        [.., ..=0] => "end",
        [0.., ..middle, n @ 1..] => f"{middle} and {n}",
      }
    }
    fn main() {
      for xs in [[], [-1], [0], [9], [10], [2, 0], [4, 1], [1, 3, 6, 9]] {
        println(describe(xs));
      }
      if let [(_, 3..=4), ..mid, (0, n @ ..1)] = range(5).enumerate().reversed() {
        println(mid, n);
      }
    }
    "#,
    "empty\nnegative\ndigit\ndigit\nlarge\nend\n[] and 1\n[3, 6] and 9\n[(3, 3), (2, 2), (1, 1)] 0\n",
  );
}

#[test]
fn ranges_short_circuit_with_other_conditions_and_preserve_captures() {
  expect(
    r#"
    fn count(n: i32) -> i32 {
      let mut total = 0;
      let mut j = n;
      while let item @ 1..=8 = j && item % 3 != 0 {
        total += item;
        j -= 1;
      }
      total
    }
    fn gate(x: i32, y: i32) -> str {
      match (x, y) {
        (a @ -2..=2, b) | (b, a @ 0..=5)
          if { print(a); a > 0 } && let n @ 3.. = a + b => f" yes {n}",
        (_, n @ 0..) => f" other {n}",
        (_, ..0) => " negative",
      }
    }
    fn main() {
      let mut seen = 0;
      for n in -1..11 {
        let v @ 0..=8 = { seen += 1; n } else { continue; };
        println(v, count(v));
      }
      println(seen);
      for (x, y) in [(-1, 5), (1, 2), (6, 1), (8, -1)] { println(gate(x, y)); }
      let saved = [() => v for n in -4..8 if let v @ (-3..0 | 4..=6) = n];
      for read in saved { print(read()); }
      println();
    }
    "#,
    concat!(
      "0 0\n",
      "1 1\n",
      "2 3\n",
      "3 0\n",
      "4 4\n",
      "5 9\n",
      "6 0\n",
      "7 7\n",
      "8 15\n",
      "12\n",
      "-1 other 5\n",
      "1 yes 3\n",
      "1 yes 7\n",
      " negative\n",
      "-3-2-1456\n",
    ),
  );
}

#[test]
fn guard_failure_restores_values_to_later_arms() {
  expect(
    r#"
    fn select(x: i32) -> str {
      match x {
        ..-7 => "low",
        -3..0 => "cold",
        3..6 => "warm",
        9.. => "high",
        n @ (-7..1 | 1..=8) if n == 6 => "six",
        -7..0 => "below",
        0 => "zero",
        1..9 => "above",
      }
    }
    fn main() {
      for n in [-8, -7, -3, -1, 0, 1, 2, 3, 5, 6, 7, 8, 9] {
        println(n, select(n));
      }
      let mut mark = 0;
      match { mark += 1; 0xFF } {
        mut n @ (0b11..=0o12 | 0xff..=0xFF) => { n -= 1; println(n, mark); },
        _ => (),
      }
    }
    "#,
    concat!(
      "-8 low\n",
      "-7 below\n",
      "-3 cold\n",
      "-1 cold\n",
      "0 zero\n",
      "1 above\n",
      "2 above\n",
      "3 warm\n",
      "5 warm\n",
      "6 six\n",
      "7 above\n",
      "8 above\n",
      "9 high\n",
      "254 1\n",
    ),
  );
}
