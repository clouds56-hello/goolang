use super::expect;

#[test]
fn unzip_guide() {
  super::expect_guide(include_str!("../../rfcs/0128-unzip.md"));
}

#[test]
fn direct_sources_supply_only_complete_rows_in_order() {
  expect(
    r#"
    fn main() {
      let columns = unzip(zip([1, 2, 3], "a雪", b"xyz"));
      println(columns, zip(...columns));
      println("a雪".enumerate(8).reversed().unzip());
      println((0..4).pairwise().unzip());
      println({"a": 1, "b": 2}.items().unzip());
      println((0..2147483647).pairwise().reversed().take(2).unzip());
    }
    "#,
    concat!(
      "([1, 2], [\"a\", \"雪\"], [120, 121]) [(1, \"a\", 120), (2, \"雪\", 121)]\n",
      "([9, 8], [\"雪\", \"a\"])\n",
      "([0, 1, 2], [1, 2, 3])\n",
      "([\"a\", \"b\"], [1, 2])\n",
      "([2147483645, 2147483644], [2147483646, 2147483645])\n",
    ),
  );
}

#[test]
fn the_element_type_determines_the_width_even_for_empty_sources() {
  expect(
    r#"
    fn main() {
      println(unzip(((1, 2), (3, 4))));
      println([((), false), ((), true)].unzip(), [(1,)].unzip(), zip([()]).unzip());
      let columns = [((1, 3), [1]), ((2, 5), [2, 3])].unzip();
      println(columns, columns.0.unzip());
      let rows: [(str, float)] = [];
      println(rows.unzip(), zip([1], range(0)).unzip());
    }
    "#,
    concat!(
      "([1, 3], [2, 4])\n",
      "([None, None], [false, true]) ([1],) ([None],)\n",
      "([(1, 3), (2, 5)], [[1], [2, 3]]) ([1, 2], [3, 5])\n",
      "([], []) ([], [])\n",
    ),
  );
}

#[test]
fn column_types_reach_literals_and_nested_sources() {
  expect(
    r#"
    type Columns = ([int], [bytearray]);

    fn main() {
      let wide: Columns = unzip([(1, b"goo")]);
      let singleton: ([str],) = unzip([]);
      let positions: ([int], [str]) = zip([], []).unzip();
      let pairs: ([int], [int]) = [].pairwise().unzip();
      let nested: ([int], [(int, bytearray)]) = zip([], zip([], [])).unzip();
      let groups = [zip([], []).unzip(), ([3], ["ok"])];
      println(wide, singleton);
      println(positions, pairs, nested);
      println(groups);
    }
    "#,
    concat!(
      "([1], [bytearray(b'goo')]) ([],)\n",
      "([], []) ([], []) ([], [])\n",
      "[([], []), ([3], [\"ok\"])]\n",
    ),
  );
}

#[test]
fn generic_rows_functions_and_typed_prelude_callbacks_keep_each_field_type() {
  expect(
    r#"
    fn fields<T, U>(xs: [(T, U)]) -> ([T], [U]) {
      xs.unzip()
    }

    fn main() {
      let split: ([(i32, str)]) => ([i32], [str]) = unzip;
      let xs = [(0, "")];
      println(split(xs), [xs].map(unzip));
      println(fields([(1, 2n), (3, 4n)]));
      let rows: [(i32, (i32) => i32)] = [(3, x => x + 7), (4, x => x * 2)];
      let (numbers, apply) = rows.unzip();
      println(apply[0](numbers[0]), apply[1](numbers[1]));
    }
    "#,
    "([0], [\"\"]) [([0], [\"\"])]\n([1, 3], [2, 4])\n10 8\n",
  );
}

#[test]
fn sources_and_bounds_run_once_in_order_even_when_a_column_is_empty() {
  expect(
    r#"
    fn mark(n: i32) -> i32 {
      print(n);
      n
    }

    fn rows() -> [(i32, i32)] {
      print("r");
      range(3).map(i => (mark(i), 2 * i))
    }

    fn main() {
      println(rows().reversed().unzip());
      println(zip(0..mark(4), 0..mark(2)).drop(mark(1)).unzip());
      println(zip(0..mark(0), 0..mark(7)).unzip());
    }
    "#,
    "r012([2, 1, 0], [4, 2, 0])\n421([1], [1])\n07([], [])\n",
  );
}

#[test]
fn unzip_preserves_receiver_lexical_and_callable_field_priority() {
  expect(
    r#"
    struct Counter { n: i32 }
    impl Counter {
      fn unzip(self) -> i32 { self.n }
    }
    struct Factory { unzip: () => str }

    fn main() {
      let value = Counter { n: 9 };
      let factory = Factory { unzip: () => "field" };
      println(factory.unzip());
      {
        let unzip = (x: Factory) => "local";
        println(factory.unzip());
      }
      {
        let unzip = (x: Counter) => 0;
        println(unzip(value), value.unzip());
      }
      {
        let unzip = (xs: [(i32, i32)]) => xs.len();
        println(unzip([(1, 2)]), [(3, 4)].unzip());
      }
    }
    "#,
    "field\nlocal\n9 9\n1 1\n",
  );
}
