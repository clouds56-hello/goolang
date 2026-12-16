use super::{expect, run};

#[test]
fn extrema_guide() {
  super::expect_guide(include_str!("../../rfcs/0033-extrema.md"));
}

#[test]
fn explicit_extrema_preserve_types_and_first_ties() {
  expect(
    r#"
    const HUGE: int = max(1, 7, 1n << 100);
    const SMALL: int = min(5, HUGE, 4);
    const FIRST: float = max(-0.0, 0.0);
    const SKIP: bool = true || min(float("nan"), 1.0) == 1.0;
    const FLAG: bool = min(false, true);
    const WORD: str = "海".max("z", "晴");
    fn main() {
      let big: int = 1 |> max(7, HUGE);
      let buff: bytearray = b"a".max(b"abc", b"ab");
      println(big, SMALL, WORD, SKIP, FLAG, buff.hex());
      println(FIRST, max(-0.0, 0.0), min(0.0, -0.0), max(false, true), min(None, None));
      println(min(float("-inf"), 0.0), max(10.0, float("inf")));
      let a = memoryview(b"first");
      let b = memoryview(bytearray(b"first"));
      assert(min(a, b).readonly && !max(b, a).readonly);
      println(min(b"z", b"\x00", b"\xff").hex(), min("海", "🍒"), max(1, 2, -1, 0));
    }
    "#,
    concat!(
      "1267650600228229401496703205376 4 海 true false 616263\n",
      "-0.0 -0.0 0.0 true None\n-inf inf\n00 海 2\n",
    ),
  );
}

#[test]
fn optional_extrema_follow_sequence_order_and_context() {
  expect(
    r#"
    fn main() {
      let a: Option<int> = min([]);
      let b: Option<str> | None = [] |> max;
      let c: Option<bytearray> = [b"cat", b"bee", b"dog"].min();
      let vals = [Option::None, min([4, 2]), [1].max_by(n => n)];
      let dicts = [Option::None, {"x": 1, "b": 2}.max()];
      assert(vals == [Option::None, Option::Some(2), Option::Some(1)]);
      assert(dicts == [Option::None, Option::Some("x")]);
      assert(c == Option::Some(bytearray(b"bee")));
      println(a, b, "".min(), max(b""), min(list::<str>()));
      println(min(range(0)), max(range(2147483647)), min(range(2147483647, 0, -5)));
      println(range(-2147483648, 2147483647, 2147483647).max());
      println(min("🦀海月"), max(b"AZ"), bytearray(b"AZ").min(), max(memoryview(b"GoO")));
      println(min({5, 3, 4}), max(frozenset([3, 1])), min({"z": 1, "a": 2}));
      println([None, None].min(), max([false, true]), min([-0.0, 0.0]), max([0.0, -0.0]));
    }
    "#,
    concat!(
      "Option::None Option::None Option::None Option::None Option::None\n",
      "Option::None Option::Some(2147483646) Option::Some(2)\n",
      "Option::Some(2147483646)\n",
      "Option::Some(\"月\") Option::Some(90) Option::Some(65) Option::Some(111)\n",
      "Option::Some(3) Option::Some(3) Option::Some(\"a\")\n",
      "Option::Some(None) Option::Some(true) Option::Some(-0.0) Option::Some(0.0)\n",
    ),
  );
}

#[test]
fn selectors_run_once_per_item_in_order_and_keep_the_original_payload() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { print(n); n }
    fn items() -> [i32] { print("i"); [5, 2, 7, 4] }
    fn key() -> (i32) => i32 { print("k"); x => mark(x) % 2 }
    fn winner<T>(xs: [T], score: (T) => int) -> Option<T> { xs.max_by(score) }
    fn main() {
      println(min(mark(3), mark(2), mark(1)), mark(3) |> max(mark(4)));
      println(items().min_by(key()), items() |> max_by(key()));
      println(min_by(list::<i32>(), key()));
      let labels = ["a", "bb", "cc"];
      let limit = 7;
      println(winner(labels, s => int(s.len() + limit)));
      println("bca".enumerate().min_by(row => row.1));
      println(max_by(zip(range(2147483647), "abc"), row => row.0));
      println(["a", "b", "c"].max_by(s => None));
      let nested = zip(["alpha", "beta", "gamma"], [2, 9, 9]);
      let Option::Some((name, n)) = nested.max_by(x => x.1) else { return; };
      println(name, n);
      let pair = [() => 3, () => 5, () => 2].max_by(f => f());
      if let Option::Some(best) = pair { println(best()); }
    }
    "#,
    concat!(
      "321341 4\nik5274ik5274Option::Some(2) Option::Some(5)\nkOption::None\n",
      "Option::Some(\"bb\")\nOption::Some((2, \"a\"))\nOption::Some((2, \"c\"))\n",
      "Option::Some(\"a\")\nbeta 9\n5\n",
    ),
  );
}

#[test]
fn selection_with_duplicate_names_uses_ordinary_resolution() {
  expect(
    r#"
    struct F { min: (i32) => str, max_by: () => i32 }
    fn make() -> F { print("f"); F { min: n => str(n), max_by: () => 7 } }
    fn main() {
      let min = (s: str) => s + "!";
      println(min("ok"), 4 |> max, make().min(8), make().max_by());
      println([2, 1].min());
    }
    pub fn max(x: i32) -> i32 { x + 10 }
    "#,
    "ffok! 14 8 7\nOption::Some(1)\n",
  );
}

#[test]
fn nan_fails_before_visiting_another_item() {
  for (expr, printed) in [
    (r#"min([float("nan")])"#, ""),
    (r#"max(0.0, float("nan"), log(4))"#, "4"),
    (
      r#"min_by([1, 2, 3], x => if x == 2 { float("nan") } else { log(x) })"#,
      "1",
    ),
  ] {
    let src =
      format!("fn log(n: i32) -> float {{ print(n); float(n) }} fn main() {{ println({expr}); }}");
    for output in run(&src) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(String::from_utf8(output.stdout).unwrap(), printed, "{expr}");
    }
  }
}

#[test]
fn extrema_track_earliest_indexes_across_repeated_traversals() {
  use std::fmt::Write;

  let mut expected = String::new();
  for n in 1..=150 {
    let xs: Vec<_> = (0..n).map(|i| (17 * i + 11 * n) % 23 - 11).collect();
    let (lo, hi) = (xs.iter().min().unwrap(), xs.iter().max().unwrap());
    let first = |value| xs.iter().position(|x| x == value).unwrap();
    writeln!(expected, "{} {lo} {} {hi}", first(lo), first(hi)).unwrap();
  }
  expect(
    r#"
    fn main() {
      for n in 1..=150 {
        let xs = [(17 * i + 11 * n) % 23 - 11 for i in 0..n];
        let Option::Some((i, lo)) = xs.enumerate().min_by(t => t.1) else { return; };
        let Option::Some((j, hi)) = zip(range(n), xs).max_by(t => t.1) else { return; };
        assert(min(xs) == Option::Some(lo) && max(xs) == Option::Some(hi));
        println(i, lo, j, hi);
      }
    }
    "#,
    &expected,
  );
}
