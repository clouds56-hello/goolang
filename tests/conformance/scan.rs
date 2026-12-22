use super::{expect, run};

#[test]
fn scan_guide() {
  super::expect_guide(include_str!("../../rfcs/0123-scan.md"));
}

#[test]
fn scan_evaluates_arguments_once_then_completes_the_history_in_order() {
  expect(
    r#"
    fn input(n: i32) -> [i32] { print("I"); list(1..=n) }
    fn seed() -> i32 { print("Z"); 10 }
    fn step() -> (i32, i32) => i32 {
      print("F");
      (a, b) => { print(f"({a},{b})"); a - b }
    }

    fn main() {
      println(input(0).scan(seed(), step()));
      println(scan(input(1), seed(), step()));
      println(input(4).scan(seed(), step()).first());
      let mut xs = [1, 2, 3];
      let mut initial = 0;
      let values = xs.scan(initial, { initial = 99; xs[0] = 10; (a, b) => a + b });
      println(values, xs, initial);
    }
    "#,
    concat!(
      "IZF[10]\n",
      "IZF(10,1)[10, 9]\n",
      "IZF(10,1)(9,2)(7,3)(4,4)Option::Some(10)\n",
      "[0, 1, 3, 6] [10, 2, 3] 99\n",
    ),
  );
}

#[test]
fn item_and_accumulator_types_can_differ_and_come_from_the_step_or_output() {
  expect(
    r#"
    fn add(a: int, b: i32) -> int { a + int(b) }
    fn history<A, T>(xs: [T], start: A, step: (A, T) => A) -> [A] {
      xs.scan(start, step)
    }

    fn main() {
      println([].scan(0, add), scan([], 1, (a: int, b: int) => a * b));
      let totals: [int] = [5n].scan(0, (a, b) => a + b);
      let rows: [[int]] = (0..3).scan([], (acc, x) => acc + [int(x)]);
      let results: [Option<i32>] = [3, 4].scan(Option::None, (a, b) => Option::Some(a.unwrap_or(0) + b));
      println(totals, rows, results);
      println([[], [1].scan(0, add)]);
      let f: ([int], int, (int, int) => int) => [int] = scan;
      println(f([1, 7, 2], 0, max));
      println(history(["a", "b"], "", (a, b) => a + b));
    }
    "#,
    concat!(
      "[0] [1]\n",
      "[0, 5] [[], [0], [0, 1], [0, 1, 2]] [Option::None, Option::Some(3), Option::Some(7)]\n",
      "[[], [0, 1]]\n",
      "[0, 1, 7, 7]\n",
      "[\"\", \"a\", \"ab\"]\n",
    ),
  );
}

#[test]
fn direct_and_saved_traversals_build_the_same_running_values() {
  expect(
    r#"
    fn main() {
      let seq = range(7, 19, 3).enumerate(2).reversed().drop(1);
      let f = ((x, y): (i32, i32), (a, b): (i32, i32)) => (x - a, y - b);
      println(seq.scan((0, 0), f), range(7, 19, 3).enumerate(2).reversed().drop(1).scan((0, 0), f));
      println("a雪🍵bx𝄞文".drop(1).step_by(2).reversed().scan("", (a, b) => a + b));
      let view = b"abcde".memoryview()[1..=3];
      println(view.scan(0, (a, b) => a - b), view.reversed().scan(0, (a, b) => a - b));
      let pair = ((a, b): (i32, str), (c, d): (i32, str)) => (a - c, b + d);
      let saved = zip(0..7, "é漢E").reversed();
      println(saved.scan((0, ""), pair), zip(0..7, "é漢E").reversed().scan((0, ""), pair));
      println({"one": 1, "two": 2}.scan("", (a, b) => a + b), {5, 2, 3}.scan(1, (a, b) => a * b));
      println(((1, 2) * 2).scan(4, (a, b) => a + b));
    }
    "#,
    concat!(
      "[(0, 0), (-4, -13), (-7, -23), (-9, -30)] [(0, 0), (-4, -13), (-7, -23), (-9, -30)]\n",
      "[\"\", \"𝄞\", \"𝄞b\", \"𝄞b雪\"]\n",
      "[0, -98, -197, -297] [0, -100, -199, -297]\n",
      "[(0, \"\"), (-2, \"E\"), (-3, \"E漢\"), (-3, \"E漢é\")] [(0, \"\"), (-2, \"E\"), (-3, \"E漢\"), (-3, \"E漢é\")]\n",
      "[\"\", \"one\", \"onetwo\"] [1, 2, 6, 30]\n",
      "[4, 5, 7, 8, 10]\n",
    ),
  );
}

#[test]
fn retained_lists_views_and_closures_keep_their_earlier_values() {
  expect(
    r#"
    fn main() {
      let start: [i32] = [];
      let mut history = [1, 2, 3].scan(start, append);
      let snap = history;
      history[2] = [9];
      println(start, snap, history);
      let mut origin: bytearray = b"x";
      let bytes = [0, 255, 66].scan(origin, append);
      let views = bytes.map(x => x.memoryview());
      origin[0] = 81;
      println(origin, views.map(v => v.hex()));
      let init = (a: i32) => a + 1;
      let fs = [2, 3, 4].scan(init, (prev, i) => x => prev(x) + i);
      println(fs.map(f => f(5)));
    }
    "#,
    concat!(
      "[] [[], [1], [1, 2], [1, 2, 3]] [[], [1], [9], [1, 2, 3]]\n",
      "bytearray(b'Q') [\"78\", \"7800\", \"7800ff\", \"7800ff42\"]\n",
      "[6, 8, 11, 15]\n",
    ),
  );
}

#[test]
fn each_position_matches_a_prefix_fold_including_the_empty_prefix() {
  expect(
    r#"
    fn main() {
      let step = (a: i32, b: i32) => a * 31 + b;
      for n in 0..24 {
        let xs = (0..n).reversed().step_by(2);
        let path = xs.scan(1, step);
        assert(path.len() == xs.len() + 1);
        for (count, value) in path.enumerate() {
          assert(value == xs.take(count).fold(1, step));
        }
      }
      println([2147483647, 1, -1].scan(0, (a, b) => a + b));
      println([0.5, 1.25, -2.75].scan(1.0, (a, b) => a + b));
      println([1j, -2j, 3j].scan(0j, (a, b) => a + b));
      println([(), ()].scan((), (a, b) => a));
    }
    "#,
    concat!(
      "[0, 2147483647, -2147483648, 2147483647]\n",
      "[1.0, 1.5, 2.75, 0.0]\n",
      "[0j, 1j, -1j, 2j]\n",
      "[None, None, None]\n",
    ),
  );
}

#[test]
fn methods_fields_and_lexical_bindings_keep_priority() {
  expect(
    r#"
    struct Card { price: i32 }
    impl Card { fn scan(self) -> i32 { self.price } }
    struct Device { scan: (i32) => i32 }
    multi fn combine(a: i32, b: i32) -> i32 { a + b }
    multi fn combine(a: str, b: str) -> str { a + b }

    fn main() {
      let card = Card { price: 4 };
      println(scan(card), card.scan(), Device { scan: x => x + 1 }.scan(7));
      {
        let scan = (xs: [i32]) => xs.len();
        println([1, 2].scan(), scan([3]), scan(card));
      }
      println([2, 3].scan(1, combine), ["a", "b"].scan("", combine));
    }
    "#,
    "4 4 8\n2 1 4\n[1, 3, 6] [\"\", \"a\", \"ab\"]\n",
  );
}

#[test]
fn limits_and_step_failures_preserve_argument_order() {
  for n in [4194304, 2147483647] {
    let src = format!(
      r#"
      fn main() {{
        let xs = {{ print("I"); 0..{n} }};
        xs.scan({{ print("S"); 0 }}, {{ print("F"); (a, b) => {{ print("B"); a + b }} }});
        print("after");
      }}
      "#
    );
    for output in run(&src) {
      assert!(!output.status.success());
      assert_eq!(output.stdout, b"ISF");
    }
  }
  for output in run(
    r#"
    fn main() {
      [2, 0, 3].scan(8, (a, b) => { print(f"{a}/{b} "); a / b }).first();
    }
    "#,
  ) {
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"8/2 4/0 ");
  }
}

#[test]
fn the_capacity_limit_includes_the_seed_and_applies_after_projection() {
  expect(
    r#"
    fn main() {
      let xs = (0..4194303).scan(7, (a, b) => b);
      println(xs.len(), xs[0], xs[4194303]);
      println((0..2147483647).reversed().take(3).scan(1, (a, b) => b));
    }
    "#,
    "4194304 7 4194302\n[1, 2147483646, 2147483645, 2147483644]\n",
  );
}
