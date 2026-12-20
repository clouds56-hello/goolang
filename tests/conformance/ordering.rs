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
      let big: int = 1.max(7, HUGE);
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
      let b: Option<str> | None = [].max();
      let c: Option<bytearray> = [b"cat", b"bee", b"dog"].min();
      let vals = [Option::None, min([4, 2]), [1].max_by(n => n)];
      let dicts = [Option::None, {"x": 1, "b": 2}.max()];
      assert(vals == [Option::None, Option::Some(2), Option::Some(1)]);
      assert(dicts == [Option::None, Option::Some("x")]);
      assert(c == Option::Some(bytearray(b"bee")));
      println(a, b, "".min(), max(b""), min(list::<str>()));
      println(min(range(0)), max(range(2147483647)), min(range(2147483647, 0, -5)));
      assert(range(0).reversed().max() == Option::None);
      assert(max(reversed(range(2147483647))) == Option::Some(2147483646));
      assert(range(2147483647, 0, -5).reversed().min() == Option::Some(2));
      assert(range(4).reversed().max_by(n => 0) == Option::Some(3));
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
      println(min(mark(3), mark(2), mark(1)), mark(3).max(mark(4)));
      println(items().min_by(key()), items().max_by(key()));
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
      let local_min = {
        let min = (s: str) => s + "!";
        min("ok")
      };
      println(local_min, 4.max(), make().min(8), make().max_by());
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

#[test]
fn sorting_guide() {
  super::expect_guide(include_str!("../../rfcs/0034-stable-sorting.md"));
}

#[test]
fn stable_sorting_handles_signed_zeros_unicode_and_large_keys() {
  expect(
    r#"
    fn main() {
      let floats = [-0.0, 0.0, -0.0, float("-inf"), float("inf"), 0.0, 3.0, -3.0];
      println(floats.sorted());
      println(floats.sorted(true));
      println([true, false, true].sorted(), sorted([None, None]), b"ZAABA".sorted());
      let huge = 1n << 110;
      let big = [huge, -4, 0, (huge / 2.0).int(), -huge];
      assert(big.sorted() == [-huge, -4, 0, huge >> 1, huge]);
      assert(big.sorted(true) == [huge, huge >> 1, 0, -4, -huge]);
      let words = ["海", "🍒", "B", "aa", "A", "a", ""];
      println(words.sorted(), words.sorted_by(s => s.lower(), true));
      let arrays: [bytearray] = sorted([b"high", b"low", b"abc"]);
      let views = [memoryview(b"Z"), memoryview(bytearray(b"A")), memoryview(b"A")].sorted();
      println(arrays, views.map(m => m.readonly));
      println({"B": 20, "A": 10}.sorted(), {2, 3, 4}.sorted(true));
      println(zip("xyz", range(2147483647)).sorted_by(p => p.1, true));
      println(memoryview(b"Hello").sorted(), bytearray(b"NaN").sorted(true));
    }
    "#,
    concat!(
      "[-inf, -3.0, -0.0, 0.0, -0.0, 0.0, 3.0, inf]\n",
      "[inf, 3.0, -0.0, 0.0, -0.0, 0.0, -3.0, -inf]\n",
      "[false, true, true] [None, None] [65, 65, 65, 66, 90]\n",
      "[\"\", \"A\", \"B\", \"a\", \"aa\", \"海\", \"🍒\"] [\"🍒\", \"海\", \"B\", \"aa\", \"A\", \"a\", \"\"]\n",
      "[bytearray(b'abc'), bytearray(b'high'), bytearray(b'low')] [false, true, true]\n",
      "[\"A\", \"B\"] [4, 3, 2]\n[(\"z\", 2), (\"y\", 1), (\"x\", 0)]\n",
      "[72, 101, 108, 108, 111] [97, 78, 78]\n",
    ),
  );
}

#[test]
fn sorting_evaluates_all_arguments_then_each_key_once() {
  expect(
    r#"
    fn source(xs: [i32]) -> [i32] { print("source"); xs }
    fn selector() -> (i32) => i32 {
      print("key");
      x => { print(x); x % 2 }
    }
    fn direction() -> bool { print("rev"); true }
    fn ranking<T>(xs: [T], key: (T) => str) -> [T] { xs.sorted_by(key) }
    fn main() {
      let hand = [3, 5, 2, 1, 4];
      let win = source(hand).sorted_by(selector(), direction());
      println("=", win, hand);
      let empty: [i32] = sorted_by([], selector(), direction());
      let typed: [int] | None = [].sorted();
      println("=", empty, typed);
      let groups = [[], sorted("茶b")];
      println(groups);
      let funcs = [() => 3, () => 4, () => 2].sorted_by(f => f());
      println(funcs[0](), funcs[1](), funcs[2]());
      let marks = ["z", "A", "Z", "b"];
      println(ranking(marks, s => s.lower()));
      println(marks.sorted_by(s => None, true));
      let mut source = [1, 3, 2];
      let result = source.sorted({ source = [9]; true });
      println(result, source);
    }
    "#,
    concat!(
      "sourcekeyrev35214= [3, 5, 1, 2, 4] [3, 5, 2, 1, 4]\n",
      "keyrev= [] []\n[[], [\"b\", \"茶\"]]\n2 3 4\n",
      "[\"A\", \"b\", \"z\", \"Z\"]\n[\"z\", \"A\", \"Z\", \"b\"]\n[3, 2, 1] [9]\n",
    ),
  );
}

#[test]
fn sorting_preserves_shadowed_names() {
  expect(
    r#"
    struct Actions { sorted_by: (str) => str }
    fn main() {
      let actions = Actions { sorted_by: s => s + "!" };
      let local_sorted_by = {
        let sorted_by = (x: i32) => x * 3;
        sorted_by(5)
      };
      println([1, 2].sorted(), local_sorted_by, actions.sorted_by("ok"));
      println([4, 1, 3].sorted_by(n => n));
    }
    pub fn sorted(xs: [i32]) -> i32 { xs.sum() }
    pub fn map(n: i32) -> i32 { 1 - n }
    "#,
    "3 15 ok!\n[1, 3, 4]\n",
  );
}

#[test]
fn sorted_rejects_nan_in_singletons_and_before_later_effects() {
  for (expr, output) in [
    (r#"[float("nan")].sorted()"#, ""),
    (r#"sorted([1.0, float("nan")], true)"#, ""),
    (
      r#"[3, 2, 1].sorted_by(n => { print(n); float("nan") })"#,
      "3",
    ),
  ] {
    for result in run(&format!("fn main() {{ println({expr}); }}")) {
      assert!(!result.status.success(), "{expr}");
      assert_eq!(String::from_utf8(result.stdout).unwrap(), output, "{expr}");
    }
  }
}

#[test]
fn integer_sorts_keep_full_signed_order_and_stable_keyed_rows() {
  let mut input: Vec<i32> = (0..1024_i32).map(|x| x.wrapping_mul(836_912_511)).collect();
  input.extend([0, i32::MIN, i32::MAX, i32::MIN, 0, -1, i32::MAX]);
  let program = format!(
    r#"
    fn main() {{
      let xs = {input:?};
      for descending in [false, true] {{
        println(xs.sorted(descending));
        println(xs.sorted_by(x => x >> 27, descending));
        println(xs.sorted_by(x => x < 0, descending));
        let empty: [i32] = [];
        assert(empty.sorted(descending) == empty);
        assert(empty.sorted_by(x => x, descending) == empty);
      }}
      println(xs);
    }}
    "#
  );
  let mut output = String::new();
  for descending in [false, true] {
    for key in [|x: i32| x, |x| x >> 27, |x| i32::from(x < 0)] {
      let mut xs = input.clone();
      xs.sort_by_key(|&x| if descending { !key(x) } else { key(x) });
      output.push_str(&format!("{xs:?}\n"));
    }
  }
  output.push_str(&format!("{input:?}\n"));
  expect(&program, &output);
}

#[test]
fn stable_ties_and_wide_keyword_constant_indexes() {
  let numbers: Vec<_> = (0..512).rev().collect();
  let program = format!(
    r#"
    fn main() {{
      let values = {numbers:?};
      let xs = values.sorted(true);
      let small = xs.sorted_by(n => n % 13);
      let large = xs.sorted_by(n => str(n % 5), true);
      let binary = xs.sorted_by(n => bytes([n % 7]));
      println(small);
      println(large);
      println(binary);
      assert(values == xs);
    }}
    "#
  );
  let mut small = numbers.clone();
  let mut large = numbers.clone();
  let mut binary = numbers;
  small.sort_by_key(|&n| n % 13);
  large.sort_by_key(|&n| std::cmp::Reverse(n % 5));
  binary.sort_by_key(|&n| n % 7);
  expect(&program, &format!("{small:?}\n{large:?}\n{binary:?}\n"));
}

#[test]
fn reversed_guide() {
  super::expect_guide(include_str!("../../rfcs/0035-reversed.md"));
}

#[test]
fn reversed_inputs_use_snapshot_order_and_native_elements() {
  expect(
    r#"
    fn main() {
      let e: [str] = [].reversed();
      let a: [int] | None = [].reversed();
      let b: [bytearray] = reversed([b"a", b"b"]);
      let groups = [[], "ab".reversed(), reversed("c")];
      println(e, a, b, groups, zip().reversed());
      let mut buf: bytearray = b"\x00\xffZ";
      let view = memoryview(buf);
      let saved = reversed(buf);
      buf[0] = 1;
      println(saved, buf.reversed(), view.reversed(), reversed(b"\x01\x02"));
      println(reversed({"b": 3, "y": 5, "a": 2}), {7, 2, 9}.reversed());
      println(frozenset([9, 5, 8]).reversed(), range(6, -4, -3).reversed());
      println("".join(reversed("é月")), reversed("abc".enumerate(2147483647)));
      println("aba".reversed().enumerate(4), "aba".enumerate().reversed().min_by(t => t.1));
      println(reversed([1, 2, 3].sorted_by(n => 0)), [1, 2, 3].sorted_by(n => 0, true));
      let mut s = "cd";
      let pairs = zip(s, { s = "fg"; s }).reversed();
      println(pairs, s);
    }
    "#,
    concat!(
      "[] [] [bytearray(b'b'), bytearray(b'a')] [[], [\"b\", \"a\"], [\"c\"]] []\n",
      "[90, 255, 0] [90, 255, 1] [90, 255, 0] [2, 1]\n",
      "[\"a\", \"y\", \"b\"] [9, 7, 2]\n[9, 8, 5] [-3, 0, 3, 6]\n",
      "月\u{301}e [(-2147483647, \"c\"), (-2147483648, \"b\"), (2147483647, \"a\")]\n",
      "[(4, \"a\"), (5, \"b\"), (6, \"a\")] Option::Some((2, \"a\"))\n",
      "[3, 2, 1] [1, 2, 3]\n[(\"d\", \"g\"), (\"c\", \"f\")] fg\n",
    ),
  );
}

#[test]
fn reversed_traversals_match_saved_rows_at_all_utf8_boundaries() {
  expect(
    r#"
    fn main() {
      let s = "aé海🌙z🙂β";
      let back = s.reversed();
      for i in 0..=9 {
        let a = zip(back, range(i), s);
        let saved = a.reversed();
        let fused = zip(s.reversed(), range(i), s).reversed();
        assert(saved == fused);
        for j in 0..=9 {
          let prefix = saved.enumerate(10).zip(range(j));
          let expected = prefix.reversed();
          let actual = zip(s.reversed(), range(i), s).reversed().enumerate(10).zip(range(j)).reversed();
          assert(expected == actual);
          let twice = actual.reversed().reversed();
          assert(twice == actual);
        }
      }
      let acc = [() => ch for (_, ch) in s.enumerate().reversed()];
      println(acc[0](), acc[4](), acc[6]());
      for (n, c) in s.enumerate().reversed() {
        if n % 2 == 1 { continue; }
        print(c);
        if n == 2 { break; }
      }
      println();
    }
    "#,
    "β 海 a\nβz海\n",
  );
}

#[test]
fn reversed_composition_evaluates_once_and_respects_user_names() {
  expect(
    r#"
    struct Actions { reversed: (i32) => str }
    fn actions() -> Actions { print("!"); Actions { reversed: n => str(n + 4) } }
    fn mark(s: str) -> str { print(s); s }
    fn backwards<T>(xs: [T]) -> [T] { reversed(xs) }
    fn main() {
      println(zip(mark("abc").reversed(), mark("de")).reversed());
      let local_reversed = {
        let reversed = (x: i32) => x + 8;
        reversed(2)
      };
      println(actions().reversed(1), local_reversed, backwards([3, 4]));
    }
    "#,
    "abcde[(\"b\", \"e\"), (\"c\", \"d\")]\n!5 10 [4, 3]\n",
  );
  expect(
    "fn main() { println(reversed(4), 5.reversed()); } fn reversed(x: i32) -> i32 { x + 1 }",
    "5 6\n",
  );
}

#[test]
fn byte_extrema_respect_views_snapshots_and_selector_calls() {
  expect(
    r#"
    fn input() -> bytes { print("i"); b"zay" }
    fn score(n: i32) -> i32 { print(n); n }
    fn main() {
      assert(input().min() == Option::Some(97));
      assert(max(input()) == Option::Some(122));
      let mut data: bytearray = b"\x00\x80\xff\x02\x01\x7f";
      let view = data.memoryview()[1..6][1..4];
      data[2] = 3;
      assert(view.max() == Option::Some(255));
      assert(view.min() == Option::Some(1));
      assert(max(data) == Option::Some(128));
      assert(data.min() == Option::Some(0));
      assert(view[1..1].min() == Option::None);
      assert(bytes(0).max() == Option::None);
      assert(bytearray(b"").min() == Option::None);
      assert(b"\x03\x02\x01".max_by(score) == Option::Some(3));
      assert(b"\x00\x01\x02".min_by(score) == Option::Some(0));
      assert(data[2..5].max() == Option::Some(3));
      assert(data.reversed().min() == Option::Some(0));
      let copy = b"abc".min(b"a");
      assert(copy == b"a");
      println("ok");
    }
    "#,
    "ii321012ok\n",
  );
}
