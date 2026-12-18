use super::{expect, run};

#[test]
fn predicate_window_guide() {
  super::expect_guide(include_str!("../../rfcs/0124-predicate-windows.md"));
}

#[test]
fn the_first_false_item_starts_the_suffix_even_if_later_items_pass() {
  expect(
    r#"
    fn main() {
      for xs in [list::<i32>(), [0], [1], [0, 1, 2], [1, 0, 2], [1, 2, 0], [1, 2, 3]] {
        let prefix = xs.take_while(bool);
        let suffix = drop_while(xs, bool);
        assert(prefix + suffix == xs);
        assert(prefix.len() == xs.position(x => x == 0).unwrap_or(xs.len()));
        println(prefix, suffix);
      }
    }
    "#,
    "[] []\n[] [0]\n[1] []\n[] [0, 1, 2]\n[1] [0, 2]\n[1, 2] [0]\n[1, 2, 3] []\n",
  );
}

#[test]
fn arguments_run_once_and_the_entire_boundary_is_known_before_consumption() {
  expect(
    r#"
    fn source(n: i32) -> [i32] { print("I"); list(1..=n) }
    fn test(stop: i32) -> (i32) => bool {
      print("P");
      x => { print(x); x != stop }
    }

    fn main() {
      println(source(0).take_while(test(1)));
      println(drop_while(source(0), test(1)));
      println(source(5).take_while(test(1)));
      println(drop_while(source(5), test(1)));
      println(source(5).take_while(test(3)).first());
      println(drop_while(source(5), test(3)).take(0));
      println(source(3).take_while(test(7)).len());
      println(drop_while(source(3), test(7)));
    }
    "#,
    "IP[]\nIP[]\nIP1[]\nIP1[1, 2, 3, 4, 5]\nIP123Option::Some(1)\nIP123[]\nIP1233\nIP123[]\n",
  );
}

#[test]
fn callbacks_and_expected_lists_supply_missing_item_types() {
  expect(
    r#"
    fn positive(n: int) -> bool { n > 0n }
    multi fn keep(s: str) -> bool { s.len() > 0 }
    multi fn keep(n: i32) -> bool { n > 0 }

    fn main() {
      let ids: [int] = [].take_while(bool);
      let pairs: [(int, str)] = zip([], []).drop_while(((x, s)) => x > 0n);
      println(ids, pairs, [].drop_while(positive), [].take_while((s: str) => true));
      let blocks: [bytearray] = [b"abc", b""].take_while(bool);
      println(blocks, [[], [1].take_while(positive)]);
      println(if false { [] } else { [].drop_while((x: int) => x > 0n) });
      println(["a", "", "x"].take_while(keep), [1, 0, 2].drop_while(keep));
      let a: (str, (str) => bool) => [str] = take_while;
      let b: ([i32], (i32) => bool) => [i32] = drop_while;
      println(a("123abc", c => c.isdigit()), b([1, 2, 0, 3], bool));
    }
    "#,
    concat!(
      "[] [] [] []\n",
      "[bytearray(b'abc')] [[], [1]]\n",
      "[]\n",
      "[\"a\"] [0, 2]\n",
      "[\"1\", \"2\", \"3\"] [0, 3]\n",
    ),
  );
}

#[test]
fn reversal_and_sampling_use_the_logical_row_and_a_fresh_text_cursor() {
  expect(
    r#"
    fn main() {
      let s = "α🍇β🚲γ";
      println("".join(s.take_while(x => x != "β")), "".join(s.drop_while(x => x != "β")));
      println(s.reversed().take_while(x => x != "β"), s.reversed().drop_while(x => x != "β"));
      let rows = zip("xß文é🌟A".reversed(), (0..8).step_by(2)).enumerate(3).reversed();
      let f = ((i, (s, j)): (i32, (str, i32))) => i > 4;
      let tail = zip("xß文é🌟A".reversed(), (0..8).step_by(2)).enumerate(3)
        .reversed().drop_while(f);
      assert(tail == rows.drop_while(f));
      println(rows.take_while(f), tail);
      println("a雪🍵bx𝄞文".drop(1).step_by(2).reversed().drop_while(c => c != "b"));
    }
    "#,
    concat!(
      "α🍇 β🚲γ\n",
      "[\"γ\", \"🚲\"] [\"β\", \"🍇\", \"α\"]\n",
      "[(6, (\"文\", 6)), (5, (\"é\", 4))] [(4, (\"🌟\", 2)), (3, (\"A\", 0))]\n",
      "[\"b\", \"雪\"]\n",
    ),
  );
}

#[test]
fn input_snapshots_survive_edits_in_the_predicate_expression() {
  expect(
    r#"
    fn main() {
      let mut xs = [3, 4, 0, 5];
      let prefix = xs.take_while({ xs[0] = 9; bool });
      println(prefix, xs);
      let tail = xs.drop_while({ xs = [1]; n => n > 0 });
      println(tail, xs);
      let mut data: bytearray = b"xy.Z";
      let view = data.memoryview()[1..];
      let before = view.take_while({ data[1] = 90; x => x != 46 });
      println(before, view.drop_while(x => x != 46), data);
      println(b"goo\x00hi".take_while(bool), bytearray(b"xy").drop_while(x => x == 120));
    }
    "#,
    concat!(
      "[3, 4] [9, 4, 0, 5]\n",
      "[0, 5] [1]\n",
      "[121] [46, 90] bytearray(b'xZ.Z')\n",
      "[103, 111, 111] [121]\n",
    ),
  );
}

#[test]
fn predicate_windows_keep_collection_and_compact_range_order() {
  expect(
    r#"
    fn main() {
      let counts = {"tea": 1, "coffee": 2, "cake": 3};
      println(counts.take_while(s => s.len() < 5), counts.items().drop_while(((s, n)) => n < 2));
      println({4, 2, 7, 1}.take_while(n => n <= 2), (3, 2, 1, 4).drop_while(n => n > 1));
      let r = range(30, -6, -3);
      println(r.drop_while(x => x > 6).sum(), r.take_while(x => x > 6).sum());
      println(r.step_by(3).reversed().drop_while(x => x < 15).sum());
      let large = 0..2147483647;
      println(large.drop_while(n => n < 4).take(3), large.drop_while(n => n < 3).len());
      println(large.reversed().take_while(x => x >= 2147483644));
      println(large.step_by(536870911).drop_while(x => x == 0));
    }
    "#,
    concat!(
      "[\"tea\"] [(\"coffee\", 2), (\"cake\", 3)]\n",
      "[1, 2] [1, 4]\n",
      "6 156\n",
      "51\n",
      "[4, 5, 6] 2147483644\n",
      "[2147483646, 2147483645, 2147483644]\n",
      "[536870911, 1073741822, 1610612733, 2147483644]\n",
    ),
  );
}

#[test]
fn methods_and_nearer_names_keep_priority_in_both_forms() {
  expect(
    r#"
    struct Card { v: i32 }
    impl Card { fn take_while(self) -> i32 { self.v } }
    struct Op { drop_while: (i32) => i32 }

    fn main() {
      let c = Card { v: 3 };
      let op = Op { drop_while: x => x + 1 };
      println(take_while(c), c.take_while(), op.drop_while(4));
      {
        let take_while = (xs: [i32]) => xs.len();
        println([1, 2].take_while(), take_while([3]), take_while(c));
      }
      println([1, 0, 3].take_while(bool), [1, 0, 3].drop_while(bool));
    }
    "#,
    "3 3 5\n2 1 3\n[1] [0, 3]\n",
  );
}

#[test]
fn failures_propagate_only_while_the_predicate_is_still_called() {
  expect(
    r#"
    fn main() {
      let test = (x: i32) => { print(x); assert(x < 2); x > 0 };
      let a = [1, 0, 2].take_while(test);
      let b = [1, 0, 2].drop_while(test);
      println(a, b);
    }
    "#,
    "1010[1] [0, 2]\n",
  );
  for name in ["take_while", "drop_while"] {
    let src = format!("fn main() {{ [1, 2, 0, 3].{name}(x => {{ print(x); 10 / x > 1 }}); }}");
    for output in run(&src) {
      assert!(!output.status.success());
      assert_eq!(output.stdout, b"120");
    }
  }
}
