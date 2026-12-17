use super::{expect, run};

#[test]
fn sequence_window_guide() {
  super::expect_guide(include_str!("../../rfcs/0039-sequence-windows.md"));
}

#[test]
fn slices_preserve_range_fields_and_compact_extreme_values() {
  expect(
    r#"
    fn show(r: range) {
      println(r.start, r.stop, r.step, list(r));
    }
    fn main() {
      let descending = range(8, 0, -3);
      show(descending[..]);
      show(descending[1..]);
      show(descending[1..2]);
      show(descending[3..]);
      show(descending[0..0]);
      show(range(9, 5, 3)[0..0]);
      show(range(2147483646, 2147483647, 3)[0..1]);
      show(range(-2147483647, -2147483648, -3)[..1]);
      show(range(-2147483648, 2147483647, 2147483647)[1..3]);
      show(range(2147483647, -2147483648, -2147483648)[1..2]);
      let big = range(2147483647);
      println(big.reversed()[2..5], big[2147483644..].sum(0n));
      println(big.reversed()[..2147483646].sum(0n), big[1..].sum());
      let a = range(-5, 8).reversed()[4..12].reversed()[2..7];
      println(a, a.any(), a.all());
      println(range(-5, 8).reversed()[4..12].reversed()[2..7].sum(0n));
      let from = 1;
      let end = 5;
      let items = zip("Aé海🌙ß🍒", range(9)).enumerate(3).reversed()[from..end];
      println(items);
      println(zip("Aé海🌙ß🍒", range(9)).enumerate(3).reversed()[from..end].reversed().get(2));
      println("Aé海🌙ß🍒".reversed()[1..4].zip("xΩ").reversed()[1..]);
    }
    "#,
    concat!(
      "8 0 -3 [8, 5, 2]\n",
      "5 0 -3 [5, 2]\n",
      "5 2 -3 [5]\n",
      "0 0 -3 []\n",
      "8 8 -3 []\n",
      "9 5 3 []\n",
      "2147483646 2147483647 3 [2147483646]\n",
      "-2147483647 -2147483648 -3 [-2147483647]\n",
      "-1 2147483647 2147483647 [-1, 2147483646]\n",
      "-1 -2147483648 -2147483648 [-1]\n",
      "[2147483644, 2147483643, 2147483642] 6442450935\n",
      "2305843005992468481 1073741825\n",
      "[-2, -1, 0, 1, 2] true false\n",
      "0\n",
      "[(7, (\"ß\", 4)), (6, (\"🌙\", 3)), (5, (\"海\", 2)), (4, (\"é\", 1))]\n",
      "Option::Some((6, (\"🌙\", 3)))\n",
      "[(\"ß\", \"x\")]\n",
    ),
  );
}

#[test]
fn every_text_window_has_its_own_scalar_boundaries() {
  expect(
    r#"
    fn main() {
      let text = "é海🌙ab𝄞́";
      let chars = list(text);
      let n = chars.len();
      let mut checked = 0;
      for a in 0..=n {
        for b in a..=n {
          let saved = chars[a..b];
          let width = b - a;
          let back = saved.reversed();
          assert(text.take(b).drop(a).reversed() == back);
          assert(text.take(b).reversed().take(width) == back);
          assert(text.drop(a).take(width).reversed() == back);
          assert(text.reversed().drop(n - b).take(width).reversed() == saved);
          assert(text.reversed()[n-b..n-a] == back);
          assert(text.take(b).reversed()[..width] == back);
          assert(text.take(b).drop(a).first() == saved.get(0));
          assert(text.drop(a).take(width).last() == saved.get(width - 1));
          let numbered = chars.enumerate(7);
          assert(text.enumerate(7).take(b).reversed()[..width] == numbered[a..b].reversed());
          assert(text.drop(a).zip(range(width)).reversed() == saved.zip(range(width)).reversed());
          if let [_, ..rest] = text.take(b).drop(a).reversed() {
            assert(rest == back[1..]);
          }
          checked += 1;
        }
      }
      println(checked);
    }
    "#,
    "36\n",
  );
}

#[test]
fn counts_and_bounds_are_evaluated_once_after_the_input() {
  expect(
    r#"
    fn label(s: str, n: i32) -> i32 { print(s); n }
    fn values() -> [i32] { print("v"); [1, 2, 3] }
    fn main() {
      let mut xs = [3, 4, 5, 6];
      let keep = 100;
      let page = xs.enumerate(7).drop({ xs = [9]; 1 }).take(keep);
      println(xs, page, keep);
      println(values().take(label("n", 2)).drop(label("d", 1)).first());
      println(values().drop(label("x", 7)).take(label("y", 5)).last());
      println(values().reversed()[label("l", 1)..label("h", 3)]);
      println(range(5).map(i => { print(i); i }).take(1));
      println(range(5).filter(i => { print(i); i > 1 }).first());
      let mut nums = [2, 4, 6];
      println(nums.reversed()[{ nums = []; 1 }..], nums);
      let views = [() => row for row in "海🌙abc".enumerate(10).drop(1).take(3)];
      println(views[0](), views[2]());
      for (i, x) in xs.take(1).enumerate() {
        println(i, x);
      }
    }
    "#,
    concat!(
      "[9] [(8, 4), (9, 5), (10, 6)] 100\n",
      "vndOption::Some(2)\n",
      "vxyOption::None\n",
      "vlh[2, 1]\n",
      "01234[0]\n",
      "01234Option::Some(2)\n",
      "[4, 2] []\n",
      "(11, \"🌙\") (13, \"b\")\n",
      "0 9\n",
    ),
  );
}

#[test]
fn endpoint_and_window_types_follow_iteration_order_and_context() {
  expect(
    r#"
    fn pick<T>(values: [T]) -> Option<T> { values.last() }
    fn main() {
      let missing: Option<int> = first([]);
      let none: Option<str> | None = [].last();
      let bytes_list: [bytearray] = [b"abc"].take(12);
      let slice: [int] = [][..];
      let adjacent = [Option::None, last([20n])];
      let partial = [[], range(4).drop(2)];
      let pairs = zip("xy", [1, 2, 3]);
      let remembered: Option<(str, i32)> = zip([], [3, 4]).first();
      println(missing, none, bytes_list, slice, adjacent, partial, remembered);
      println(first([None]), last([Option::Some(3)]), list::<str>().last());
      println("ε海🌙".first(), "ε海🌙".last(), b"\0\xff".take(9), bytearray(b"ABC").drop(2));
      println(memoryview(b"xyz").first(), memoryview(b"xyz").last());
      println(pairs.first(), pairs.last(), zip("ab", range(3)).last());
      println(pick([("a", 8)]), range(4).take(0).first());
      let d = {"z": 7, "b": 3, "a": 1};
      println(first(d), d.last(), d.drop(1), d.take(2));
      println({4, 2, 1}.take(2), frozenset([2, 8, -2]).last());
    }
    "#,
    concat!(
      "Option::None Option::None [bytearray(b'abc')] [] [Option::None, Option::Some(20)] [[], [2, 3]] Option::None\n",
      "Option::Some(None) Option::Some(Option::Some(3)) Option::None\n",
      "Option::Some(\"ε\") Option::Some(\"🌙\") [0, 255] [67]\n",
      "Option::Some(120) Option::Some(122)\n",
      "Option::Some((\"x\", 1)) Option::Some((\"y\", 2)) Option::Some((\"b\", 1))\n",
      "Option::Some((\"a\", 8)) Option::None\n",
      "Option::Some(\"z\") Option::Some(\"a\") [\"b\", \"a\"] [\"z\", \"b\"]\n",
      "[1, 2] Option::Some(8)\n",
    ),
  );
}

#[test]
fn new_queries_preserve_function_and_callable_field_resolution() {
  expect(
    r#"
    struct Methods {
      first: (str) => str,
      drop: () => i32,
    }
    fn fields() -> Methods {
      print("f");
      Methods { first: x => x + "!", drop: () => 9 }
    }
    fn main() {
      let local_take = {
        let take = (x: i32) => x * 2;
        3.take()
      };
      println(local_take, [1, 2, 3].take(1), fields().first("ok"), fields().drop());
      println("user".last(), last(5), "text".last(), [4].first());
    }
    multi fn last(x: i32) -> i32 { x + 3 }
    multi fn last(x: str) -> str { x.upper() }
    "#,
    "ff6 [1] ok! 9\nUSER 8 TEXT Option::Some(4)\n",
  );
}

#[test]
fn negative_counts_and_invalid_exact_slices_run_bounds_then_fail() {
  for (expression, printed) in [
    ("range(0).take(mark(-1))", "-1"),
    ("range(3).drop(mark(-1))", "-1"),
    ("zip(range(0)).reversed().take(mark(-2)).first()", "-2"),
    ("range(3)[mark(-1)..mark(5)]", "-15"),
    ("range(3).reversed()[mark(2)..mark(1)]", "21"),
    ("range(1).enumerate()[..mark(2)].last()", "2"),
    ("zip(range(1), range(4))[mark(2)..]", "2"),
    ("range(1).drop(7)[..mark(1)].len()", "1"),
    ("range(8).take(2)[mark(2)]", "2"),
    ("range(3).take(2)[..mark(3)].get(mark(0))", "3"),
  ] {
    let src = format!(
      "fn mark(n: i32) -> i32 {{ print(n); n }}
      fn main() {{ let item = {expression}; }}"
    );
    for (name, out) in ["CPython", "Wasm"].into_iter().zip(run(&src)) {
      assert!(!out.status.success(), "{name} accepted {expression}");
      assert_eq!(out.stdout, printed.as_bytes(), "{name}: {expression}");
    }
  }
}
