use super::expect;

#[test]
fn pairwise_guide() {
  super::expect_guide(include_str!("../../rfcs/0126-pairwise.md"));
}

#[test]
fn a_computed_source_runs_once_even_when_no_pair_is_read() {
  expect(
    r#"
    fn readings(n: i32) -> range {
      print(f"<{n}>");
      0..n
    }

    fn main() {
      println(readings(0).pairwise());
      println(pairwise(readings(1)));
      println(readings(4).pairwise());
      println(readings(5).pairwise().take(0));
      println(readings(6).pairwise().len());
      for (left, right) in readings(7).pairwise() {
        println(left, right);
        break;
      }
    }
    "#,
    "<0>[]\n<1>[]\n<4>[(0, 1), (1, 2), (2, 3)]\n<5>[]\n<6>5\n<7>0 1\n",
  );
}

#[test]
fn order_steps_and_pair_positions_are_independent() {
  expect(
    r#"
    fn main() {
      let values = [1, 2, 3, 4, 5];
      println(values.reversed().pairwise().take(2));
      println(values.pairwise().reversed().take(2));
      println(values.step_by(2).pairwise());
      println(values.pairwise().step_by(2));
      println(values.drop(1).take(3).pairwise().reversed()[0]);
      println(values.pairwise()[1..=2], values.pairwise().get(4));
      println(values.pairwise().pairwise().first());
    }
    "#,
    concat!(
      "[(5, 4), (4, 3)]\n",
      "[(4, 5), (3, 4)]\n",
      "[(1, 3), (3, 5)]\n",
      "[(1, 2), (3, 4)]\n",
      "(3, 4)\n",
      "[(2, 3), (3, 4)] Option::None\n",
      "Option::Some(((1, 2), (2, 3)))\n",
    ),
  );
}

#[test]
fn text_cursors_stay_aligned_across_reversal_sampling_and_zip() {
  expect(
    r#"
    fn main() {
      let s = "A雪🌎b☕";
      println(s.pairwise().reversed());
      println(s.reversed().step_by(2).pairwise());
      println(s.drop(1).pairwise().step_by(2));
      println(s.enumerate(7).pairwise().drop(1).first());
      println(zip(s, 1..4).pairwise().last());
      println(s.pairwise().zip([2, 3]).reversed());
    }
    "#,
    concat!(
      "[(\"b\", \"☕\"), (\"🌎\", \"b\"), (\"雪\", \"🌎\"), (\"A\", \"雪\")]\n",
      "[(\"☕\", \"🌎\"), (\"🌎\", \"A\")]\n",
      "[(\"雪\", \"🌎\"), (\"b\", \"☕\")]\n",
      "Option::Some(((8, \"雪\"), (9, \"🌎\")))\n",
      "Option::Some(((\"雪\", 2), (\"🌎\", 3)))\n",
      "[((\"雪\", \"🌎\"), 3), ((\"A\", \"雪\"), 2)]\n",
    ),
  );
}

#[test]
fn binary_entries_and_tuples_keep_their_source_element_types() {
  expect(
    r#"
    fn main() {
      let data: bytearray = b"ABC";
      let table = {"c": 2, "a": 4, "b": 6};
      println(pairwise(data), b"x".pairwise(), data.memoryview().reversed().pairwise());
      println(table.pairwise(), table.values().pairwise());
      println(table.items().pairwise().first());
      let unique = {1, 3, 2};
      println(unique.pairwise() == unique.zip(unique.drop(1)));
      println((1, 2, 2, 1).pairwise(), (1,).pairwise());
      let mixed: [int | str] = [1n, "two", 3n];
      println(pairwise(mixed));
    }
    "#,
    concat!(
      "[(65, 66), (66, 67)] [] [(67, 66), (66, 65)]\n",
      "[(\"c\", \"a\"), (\"a\", \"b\")] [(2, 4), (4, 6)]\n",
      "Option::Some(((\"c\", 2), (\"a\", 4)))\n",
      "true\n",
      "[(1, 2), (2, 2), (2, 1)] []\n",
      "[(1, \"two\"), (\"two\", 3)]\n",
    ),
  );
}

#[test]
fn typed_callbacks_and_expected_pairs_supply_literal_context() {
  expect(
    r#"
    type Pairs<T> = [(T, T)];

    fn neighbors<T>(xs: [T]) -> Pairs<T> { pairwise(xs) }

    fn main() {
      let blank: Pairs<int> = [].pairwise();
      let binary: Pairs<bytearray> = [b"a", b"b"].pairwise();
      let none: Option<(int, int)> = pairwise([]).first();
      let f: (str) => Pairs<str> = pairwise;
      let sums = [1, 2, 3].pairwise().map(((a, b): (int, int)) => a + b);
      println(blank, binary, none);
      println(f("ab"), ["xy", "z"].map(pairwise));
      println(sums, neighbors([3, 4, 5]), [[], [1, 2].pairwise()]);
    }
    "#,
    concat!(
      "[] [(bytearray(b'a'), bytearray(b'b'))] Option::None\n",
      "[(\"a\", \"b\")] [[(\"x\", \"y\")], []]\n",
      "[3, 5] [(3, 4), (4, 5)] [[], [(1, 2)]]\n",
    ),
  );
}

#[test]
fn windows_keep_the_original_snapshot_and_respect_control_flow() {
  expect(
    r#"
    fn main() {
      let mut xs = [4, 5, 6, 7, 8];
      let pairs = xs.pairwise();
      for (a, b) in xs.pairwise() {
        xs = [9];
        if a == 5 { continue; }
        println(a, b);
        if b == 7 { break; }
      }
      println(xs.pairwise(), pairs);
      let values = [5, 4, 4, 7, 8];
      let count = values.pairwise().take_while(((a,b)) => b <= a).len();
      println(count, values.pairwise().drop_while(((a,b)) => b <= a));
    }
    "#,
    "4 5\n6 7\n[] [(4, 5), (5, 6), (6, 7), (7, 8)]\n2 [(4, 7), (7, 8)]\n",
  );
}

#[test]
fn compact_ranges_answer_direct_queries_at_both_integer_boundaries() {
  expect(
    r#"
    fn main() {
      let huge = 0..2147483647;
      println(huge.pairwise().len(), huge.pairwise().last());
      println(huge.reversed().pairwise().get(0));
      println(huge.step_by(32768).step_by(32768).pairwise());
      println(huge.step_by(2147483647).pairwise());
      println(range(2147483647, -2147483648, -2147483648).pairwise());
      println([(a,b) for (a,b) in huge.pairwise().take(3)]);
    }
    "#,
    concat!(
      "2147483646 Option::Some((2147483645, 2147483646))\n",
      "Option::Some((2147483646, 2147483645))\n",
      "[(0, 1073741824)]\n",
      "[]\n",
      "[(2147483647, -1)]\n",
      "[(0, 1), (1, 2), (2, 3)]\n",
    ),
  );
}

#[test]
fn receiver_and_local_bindings_still_have_priority() {
  expect(
    r#"
    struct Sample { n: i32 }
    struct Tool { pairwise: () => str }
    impl Sample { fn pairwise(self) -> i32 { self.n } }

    fn main() {
      let t = Tool { pairwise: () => "field" };
      let s = Sample { n: 4 };
      println(t.pairwise(), s.pairwise(), pairwise(s));
      let pairwise = (xs: [i32]) => xs.sum();
      println([1, 2].pairwise(), pairwise([4, 5]), pairwise(s), s.pairwise());
    }
    "#,
    "field 4 4\n3 9 4 4\n",
  );
}
