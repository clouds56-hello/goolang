use super::expect;

#[test]
fn flatten_guide() {
  super::expect_guide(include_str!("../../rfcs/0129-flatten.md"));
}

#[test]
fn rows_and_columns_use_different_orders_and_skip_empty_groups() {
  expect(
    r#"
    fn main() {
      let rows = [(1, 2), (3, 4)];
      println(rows.flatten(), rows.unzip().flatten());
      let ranges = [range(3), range(3, 1), range(5, 0, -2)];
      let items = ranges.flatten();
      assert(items == [x for row in ranges for x in row]);
      println(items, [range(0), range(0)].flatten());
      println(["a🌟", "", "é", "Т"].flatten());
    }
    "#,
    "[1, 2, 3, 4] [1, 3, 2, 4]\n[0, 1, 2, 5, 3, 1] []\n[\"a\", \"🌟\", \"e\", \"́\", \"Т\"]\n",
  );
}

#[test]
fn tuple_sources_keep_field_order_across_windows() {
  expect(
    r#"
    fn main() {
      println(((1, 2), (3, 4)).flatten(), flatten([(7,), (8,)]));
      println(zip([1, 2], [3, 4], [5, 6]).flatten());
      println([11, 12, 13].pairwise().reversed().flatten());
      println([8, 3].enumerate(1).flatten());
    }
    "#,
    "[1, 2, 3, 4] [7, 8]\n[1, 3, 5, 2, 4, 6]\n[12, 13, 11, 12]\n[1, 8, 2, 3]\n",
  );
}

#[test]
fn tables_yield_keys_unless_values_or_items_are_selected() {
  expect(
    r#"
    fn main() {
      println([{"j": 7, "a": 3}, {"m": 2}].flatten());
      println([set([2, 3, 1]), set([3, 1])].flatten());
      println({"x": [2], "z": [1, 2]}.values().flatten());
      println({3: 6, 2: 4}.items().flatten());
    }
    "#,
    "[\"j\", \"a\", \"m\"]\n[1, 2, 3, 1, 3]\n[2, 1, 2]\n[3, 6, 2, 4]\n",
  );
}

#[test]
fn annotations_and_matching_fields_type_empty_groups() {
  expect(
    r#"
    type Numbers = [int];

    fn main() {
      let items: Numbers = ([1], [], [2]).flatten();
      let numbers: Numbers = zip([1], [2n]).flatten();
      let empty: [str] = flatten([[], []]);
      let arrays: [bytearray] = ([b"g"], [], [b"oo"]).flatten();
      let octets: [i32] = [b"ab"].flatten();
      let nested: [int] = [[[1]], [[2], [3]]].flatten().flatten();
      println(items, numbers, empty);
      println(arrays, octets, nested);
      println(zip([], [1]).flatten(), [].enumerate().flatten());
      println([[[]].flatten(), [3]]);
    }
    "#,
    concat!(
      "[1, 2] [1, 2] []\n",
      "[bytearray(b'g'), bytearray(b'oo')] [97, 98] [1, 2, 3]\n",
      "[] []\n",
      "[[], [3]]\n",
    ),
  );
}

#[test]
fn octet_snapshots_and_collected_lists_are_independent() {
  expect(
    r#"
    fn main() {
      let mut data: bytearray = b"go";
      let view = data.memoryview();
      let groups = [view, view];
      data[0] = 88;
      println(groups.flatten(), [data, b"o"].flatten());
      let words = [["a"], ["b", "c"]];
      let mut combined = words.flatten();
      combined[0] = "x";
      println(words, combined);
    }
    "#,
    "[103, 111, 103, 111] [88, 111, 111]\n[[\"a\"], [\"b\", \"c\"]] [\"x\", \"b\", \"c\"]\n",
  );
}

#[test]
fn generic_groups_and_function_columns_keep_their_types() {
  expect(
    r#"
    fn merge<T>(groups: [[T]]) -> [T] {
      groups.flatten()
    }

    fn main() {
      let collect: ([[i32]]) => [i32] = flatten;
      let entries = [[(1, true)], [(2, false)]];
      println(collect([[1], [], [2]]), merge(entries));
      println([[[1, 2], [3]], [[4]]].map(flatten));
      let rows: [[(i32) => i32]] = [[x => x + 1], [x => x * 2]];
      let fs = rows.flatten();
      println(fs[0](4), fs[1](4));
    }
    "#,
    "[1, 2] [(1, true), (2, false)]\n[[1, 2, 3], [4]]\n5 8\n",
  );
}

#[test]
fn source_effects_and_early_returns_precede_collection() {
  expect(
    r#"
    fn row(x: i32) -> [i32] { print(x); [x, x] }

    fn stop() -> [i32] {
      [row(3), if true { return [4]; } else { row(7) }, row(5)].flatten()
    }

    fn main() {
      println(range(3).map(row).reversed().flatten());
      println(stop());
      println((0..2147483647).pairwise().reversed().take(2).flatten());
    }
    "#,
    "012[2, 2, 1, 1, 0, 0]\n3[4]\n[2147483645, 2147483646, 2147483644, 2147483645]\n",
  );
}

#[test]
fn receiver_methods_and_callable_fields_keep_their_priority() {
  expect(
    r#"
    struct Box { n: i32 }
    impl Box { fn flatten(self) -> i32 { self.n } }
    struct Factory { flatten: () => str }

    fn main() {
      let value = Box { n: 9 };
      println(Factory { flatten: () => "ok" }.flatten());
      {
        let flatten = (v: Box) => 0;
        println(value.flatten(), flatten(value));
      }
      let flatten = (groups: [[i32]]) => groups.len();
      let rows = [[1], [2], []];
      println(flatten(rows), rows.flatten());
    }
    "#,
    "ok\n9 9\n3 3\n",
  );
}
