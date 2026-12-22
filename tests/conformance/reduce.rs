use super::{expect, run};

#[test]
fn reduce_guide() {
  super::expect_guide(include_str!("../../rfcs/0122-reduce.md"));
}

#[test]
fn empty_singleton_and_nested_options_keep_presence_separate_from_truth() {
  expect(
    r#"
    fn main() {
      let empty: [i32] = [];
      println(empty.reduce((x, y) => x / y), [0].reduce((x, y) => x / y));
      println([false, true].reduce((a, b) => a && b));
      println([0, 3, 2].reduce((a, b) => a - b));
      println(["", "y"].reduce((a, b) => a + "." + b));
      println([(), ()].reduce((a, b) => { print("step "); a }));
      let options: [Option<int>] = [Option::None, Option::Some(2)];
      println(options.reduce((a, b) => a), options.take(0).reduce((a, b) => b));
    }
    "#,
    concat!(
      "None 0\n",
      "false\n",
      "-5\n",
      ".y\n",
      "step None\n",
      "None None\n",
    ),
  );
}

#[test]
fn the_input_and_step_run_once_even_when_no_step_is_called() {
  expect(
    r#"
    fn source(n: i32) -> [i32] {
      print("input ");
      list(range(n))
    }

    fn step() -> (i32, i32) => i32 {
      print("step ");
      (a, b) => { print(f"({a},{b}) "); a - b }
    }

    fn main() {
      println(source(0).reduce(step()));
      println(reduce(source(1), step()));
      println(source(4).reduce(step()));
      let f: ([i32], (i32, i32) => i32) => Option<i32> = reduce;
      println(f(source(3), step()));
    }
    "#,
    concat!(
      "input step None\n",
      "input step 0\n",
      "input step (0,1) (-1,2) (-3,3) -6\n",
      "input step (0,1) (-1,2) -3\n",
    ),
  );
}

#[test]
fn either_parameter_or_the_result_can_type_an_empty_traversal() {
  expect(
    r#"
    fn add(a: int, b: int) -> int { a + b }
    fn keep<T>(a: T, b: T) -> T { a }

    fn main() {
      println([].reduce(add), reduce([], (a: int, b) => a), [].reduce((a, b: int) => b));
      let combine = (a: i32, b: i32) => a + b;
      let none: Option<(int, str)> = zip([], []).reduce(keep);
      println([].reduce(combine), none);
      let rows: Option<[(int, str)]> = [[], [(1, "a")]].reduce((a, b) => a + b);
      let totals: Option<dict<str, int>> = [{}, {"one": 1}].reduce((x, y) => x | y);
      println(rows, totals);
      let opt: Option<i32> | str = list::<i32>().reduce(max);
      let values: [int | str] = [1n, "x"];
      println(opt, values.reduce((a, b) => b));
      println([Option::None, [3n, 4n].reduce(max)]);
      println([[[], [2n]].reduce((a, b) => a + b), Option::Some([])]);
    }
    "#,
    concat!(
      "None None None\n",
      "None None\n",
      "[(1, \"a\")] {\"one\": 1}\n",
      "None x\n",
      "[None, 4]\n",
      "[[2], []]\n",
    ),
  );
}

#[test]
fn direct_and_saved_rows_use_logical_order_for_every_item() {
  expect(
    r#"
    fn main() {
      println("á中👋xy🍇".drop(1).step_by(2).reversed().reduce((a, b) => a + b));
      let v = b"abcde".memoryview()[1..=3];
      println(v.reduce((a, b) => a - b), v.reversed().reduce((a, b) => a - b));
      println(b"abc".reduce((a, b) => a ^ b), bytearray(b"AB").reduce((a, b) => a - b));
      let rows = "b🌟ĸ".enumerate().reversed();
      println(rows.reduce(((n, s), (k, t)) => (n - k, s + t)));
      let pair = ((a, b): (i32, str), (c, d): (i32, str)) => (a - c, b + d);
      let saved = zip(1..9, "Ä글x").reversed();
      println(saved.reduce(pair), zip(1..9, "Ä글x").reversed().reduce(pair));
      println(zip(1..9, "Ä글x").take(0).reduce(pair));
      println({"one": 1, "two": 2}.reduce((a, b) => a + b), {5, 2, 3}.reduce((a, b) => a - b));
      println(((1, 2, 3) * 3).reduce((a, b) => a - b));
      println([(1, 2, 3), (4, 5, 6)].reduce(((a, ..bs), (x, ..ys)) => (a + x, bs.0, ys.1)));
    }
    "#,
    concat!(
      "🍇x中\n",
      "-101 -97\n",
      "96 -1\n",
      "(1, \"ĸ🌟b\")\n",
      "(0, \"x글Ä\") (0, \"x글Ä\")\n",
      "None\n",
      "onetwo -6\n",
      "-16\n",
      "(5, 2, 6)\n",
    ),
  );
}

#[test]
fn step_functions_include_generic_overloaded_and_prelude_values() {
  expect(
    r#"
    multi fn combine(a: i32, b: i32) -> i32 { a + b }
    multi fn combine(a: str, b: str) -> str { a + "/" + b }

    fn collect<T>(xs: [T], f: (T, T) => T) -> Option<T> {
      reduce(xs, f)
    }

    fn main() {
      println([2147483647, 1].reduce(combine), collect(["a", "b"], combine));
      println([2n, 3n, 2n].reduce(pow), [7, 2, 3].reduce(max), [2, 1, 4].reduce(min));
      println([[1, 2], [3]].reduce(extend));
      println([1.0, 2.25, 3.0].reduce((a, b) => a + b), [1j, 2j].reduce((a, b) => a + b));
      println([1, 2, 3].fold(10, (a, b) => a - b));
    }
    "#,
    concat!(
      "-2147483648 a/b\n",
      "64 7 1\n",
      "[1, 2, 3]\n",
      "6.25 3j\n",
      "4\n",
    ),
  );
}

#[test]
fn retained_results_observe_the_original_input_and_capture_snapshots() {
  expect(
    r#"
    fn main() {
      let mut buf: bytearray = b"abc";
      let first = buf.memoryview();
      let result = [first, b"def".memoryview()].reduce((a, b) => a);
      buf[0] = 88;
      println(result.unwrap_or(first).tobytes(), buf);
      let mut xs = [1, 2];
      let pair = [xs, xs].reduce((a, b) => a + b);
      xs[0] = 9;
      println(pair, xs);
      let diff = xs.reduce({ xs[0] = 4; (a, b) => a - b });
      println(diff, xs);
      let mut start = 10;
      let add = (a: i32, b: i32) => a + b + start;
      start = 20;
      println([1, 2, 3].reduce(add), start);
    }
    "#,
    concat!(
      "b'abc' bytearray(b'Xbc')\n",
      "[1, 2, 1, 2] [9, 2]\n",
      "7 [4, 2]\n",
      "26 20\n",
    ),
  );
}

#[test]
fn methods_fields_and_nearer_bindings_keep_their_own_arity() {
  expect(
    r#"
    struct Card { value: i32 }
    impl Card { fn reduce(self) -> i32 { self.value } }
    struct Op { reduce: (i32) => i32 }

    fn main() {
      let card = Card { value: 3 };
      let op = Op { reduce: x => x + 1 };
      println(reduce(card), card.reduce(), op.reduce(4));
      {
        let reduce = (xs: [i32]) => xs.len();
        println([1, 2].reduce(), reduce([3]), reduce(card), card.reduce());
      }
      println([4, 1].reduce(min));
    }
    "#,
    "3 3 5\n2 1 3 3\n1\n",
  );
}

#[test]
fn a_failing_step_stops_at_the_first_bad_pair() {
  for src in [
    r#"
    fn main() {
      [8, 2, 0, 3].reduce((a, b) => { print(f"{a}/{b} "); a / b });
    }
    "#,
    r#"
    fn main() {
      reduce([8, 2, 0, 3], (a, b) => { print(f"{a}/{b} "); a / b });
    }
    "#,
  ] {
    for output in run(src) {
      assert!(!output.status.success());
      assert_eq!(output.stdout, b"8/2 4/0 ");
    }
  }
}

#[test]
fn a_later_reduction_can_complete_a_missing_type_in_an_earlier_value() {
  expect(
    r#"
    fn add(a: int, b: int) -> int { a + b }
    fn keep(a: (int, str), b: (int, str)) -> (int, str) { a }

    fn main() {
      println([Option::None, [].reduce(add), [1].reduce(add)]);
      println([].reduce(add).unwrap_or(0), reduce([], (a, b: int) => b).unwrap_or(1));
      println(if true { [].reduce(max) } else { [].reduce((a: int, b) => a + b) });
      println([Option::None, reduce([], (a, b: int) => b)]);
      println([Option::None, zip([], []).reduce(keep)]);
      println([Option::None, [].reduce({
        let step: (int, int) => int = (x, y) => x - y;
        step
      })]);
      println([Option::None, [b"hi"].reduce((a: bytearray, b) => a)]);
    }
    "#,
    concat!(
      "[None, None, 1]\n",
      "0 1\n",
      "None\n",
      "[None, None]\n",
      "[None, None]\n",
      "[None, None]\n",
      "[None, bytearray(b'hi')]\n",
    ),
  );
}
