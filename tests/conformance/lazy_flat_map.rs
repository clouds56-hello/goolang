use super::expect;

#[test]
fn flat_map_guide() {
  super::expect_guide(include_str!("../../rfcs/0177-lazy-flat-map.md"));
}

#[test]
fn only_requested_groups_run_and_each_group_drains_before_the_next() {
  expect(
    r#"
    use std::iter::{cursor, flat_map, unfold, Iter};

    fn start() -> Iter<i32, i32> {
      print("s");
      unfold(0, (n) -> Option<(i32, i32)> {
        assert(n <= 3);
        print(f"o{n}");
        Option::Some((n, n + 1))
      })
    }

    fn rows() -> (i32) => range {
      print("r");
      (n: i32) => { print(f"f{n}"); range(n) }
    }

    fn adapt() -> (range) => Iter<i32, i32> {
      print("a");
      (group: range) => {
        print("c");
        group.cursor().map(n => { print("i"); n })
      }
    }

    fn main() {
      let values = flat_map(start(), rows(), cursor: adapt());
      println([x for x in values.take(0)]);
      for x in values.take(3) { print(x); }
      println();
      for x in values { print(x); break; }
      println();
      let infinite = [1, 2].cursor().flat_map(n => {
        assert(n == 1);
        unfold(n, v => Option::Some((v, v + 1)))
      });
      println([x for x in infinite.take(3)]);
    }
    "#,
    concat!(
      "sra[]\n",
      "o0f0co1f1ci0o2f2ci0i1\n",
      "o0f0co1f1ci0\n",
      "[1, 2, 3]\n",
    ),
  );
}

#[test]
fn group_types_come_from_result_callbacks_methods_and_explicit_adapters() {
  expect(
    r#"
    use std::iter::{cursor, flat_map, Iter, GroupState};
    type Pair<T> = (T, T);
    struct Copies<T> { value: T, count: i32 }

    impl<T> Copies<T> {
      fn cursor(self) -> Iter<i32, T> {
        range(self.count).cursor().map(_ => self.value)
      }
    }

    fn join<S, G, I, U>(groups: Iter<S, G>, using cursor: (G) => Iter<I, U>) -> [U] {
      [x for x in groups.flat_map(group => group)]
    }

    fn repeat<T>(value: T) -> [T] { [value, value] }
    fn main() {
      let pairs: [Pair<i32>] = [(1,2), (3,4)];
      let entries = pairs.enumerate().cursor();
      let values = entries.flat_map(((i, (v, n))) => Copies { value: v + i, count: n });
      println([x for x in values]);
      let same: Iter<GroupState<i32, i32, i32>, i32> = flat_map([1,2].cursor(), repeat);
      println([n for n in same], join(["a", "", "海"].cursor()));
      let adapted = pairs.cursor().flat_map(pair => pair, cursor: row => list(row).cursor());
      println([x for x in adapted]);
      let to_bytes: (str) => bytes = (word: str) => word.encode();
      let nested = ["a", "bc"].cursor().flat_map(to_bytes).flat_map(repeat);
      println([x for x in nested]);
      let empty: [i32] = [];
      println([n for n in empty.cursor().flat_map(repeat)]);
    }
    "#,
    concat!(
      "[1, 1, 4, 4, 4, 4]\n",
      "[1, 1, 2, 2] [\"a\", \"海\"]\n",
      "[1, 2, 3, 4]\n",
      "[97, 97, 98, 98, 99, 99]\n",
      "[]\n",
    ),
  );
}

#[test]
fn prefixes_compact_traversals_and_saved_closures() {
  expect(
    r#"
    use std::iter::cursor;

    fn main() {
      let last = range(2147483647).pairwise().reversed().take(2).cursor();
      let ids = last.flat_map(((a, b)) => [a, b]);
      println([x for x in ids]);
      let active = range(65537).cursor().flat_map(n => range(n / 65536));
      println([x for x in active]);
      let saved = [f for f in range(129).cursor().flat_map(n => [() => n, () => n + 1])];
      let mut total = 0;
      for x in range(65536).cursor().flat_map(n => [str(n)]) {
        total += x.len();
      }
      println(total, saved[0](), saved[127](), saved[257]());
    }
    "#,
    "[2147483645, 2147483646, 2147483644, 2147483645]\n[0]\n316570 0 64 129\n",
  );
}

#[test]
fn failures_in_a_group_obey_the_consumer_budget() {
  let source = r#"
    use std::iter::cursor;
    fn group(n: i32) -> [i32] {
      print(n);
      if n == 2 { [n] * 4194305 } else { [n] }
    }
    fn main() {
      let groups = [1, 2, 3].cursor().flat_map(group);
      println([x for x in groups.take(1)]);
      for x in groups.take(2) { print("v"); }
      print("end");
    }
  "#;
  for output in super::run(source) {
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"1[1]\n1v2");
  }
}

#[test]
fn eager_collections_finish_all_callbacks_while_a_cursor_can_stop_early() {
  expect(
    r#"
    use std::iter::{cursor, flat_map};

    fn group(n: i32) -> [i32] { print(n); [n] * n }
    fn main() {
      let sizes = [1, 0, 2, 1];
      println(sizes.flat_map(group));
      println(sizes.map(group).flatten());
      println([x for n in sizes for x in group(n)]);
      println([x for x in sizes.cursor().flat_map(group).take(2)]);
      println([x for x in sizes.cursor().flat_map(group)]);
    }
    "#,
    "1021[1, 2, 2, 1]\n1021[1, 2, 2, 1]\n1021[1, 2, 2, 1]\n102[1, 2]\n1021[1, 2, 2, 1]\n",
  );
}
