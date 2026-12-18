use super::expect;

#[test]
fn exhaustive_bindings_guide() {
  super::expect_guide(include_str!("../../rfcs/0138-exhaustive-bindings.md"));
}

#[test]
fn live_and_estimated_values_supply_one_immutable_name() {
  expect(
    r#"
    enum Sample<T> { Live(T), Estimate(str, T) }

    fn value<T>(
      sample @ (Sample::Live(x) | Sample::Estimate(_, x)): Sample<T>,
      read: () => T = () => x
    ) -> T { read() }

    fn main() {
      let rows = [Sample::Live(7), Sample::Estimate("manual", 9)];
      let get = (Sample::Live(n) | Sample::Estimate(_, n): Sample<i32>) => n;
      let change = rows.map((Sample::Live(n) | Sample::Estimate(_, n)) => n + 1);
      let keep = [() => x for Sample::Live(x) | Sample::Estimate(_, x) in rows];
      println(value(sample: rows[0]), rows.map(get), change, keep.map(f => f()));
    }
    "#,
    "7 [7, 9] [8, 10] [7, 9]\n",
  );
}

#[test]
fn nested_tests_determine_the_first_matching_field() {
  expect(
    r#"
    fn main() {
      let rows = [(0, 2), (1, 4), (7, 5)];
      for (0 | 1, n) | (n, _) in rows {
        println(n);
      }
      let chosen = [n for (n @ (0 | 1), _) | (_, n) in rows];
      println(chosen);
      let (0, mut x) | (mut x, _) = rows[0];
      let before = () => x;
      x += 2;
      println(before(), x, rows[0]);
    }
    "#,
    "2\n4\n7\n[0, 1, 5]\n2 4 (0, 2)\n",
  );
}

#[test]
fn lists_select_an_empty_fallback_or_a_partial_rest() {
  expect(
    r#"
    fn main() {
      let lists = [[], [4], [5, 6], [0, 8, 9]];
      let tails = [tail for [_, ..tail] | tail @ [] in lists];
      let heads = lists.map(xs => {
        let ([0, n, ..], _) | ([n, ..], _) | ([], n) = (xs, -1);
        n
      });
      println(tails, heads);
    }
    "#,
    "[[], [], [6], [8, 9]] [-1, 4, 5, 8]\n",
  );
}

#[test]
fn a_binding_annotation_applies_to_the_entire_choice() {
  expect(
    r#"
    fn take<T>(Result::Ok(x) | Result::Err(x): Result<T, T>) -> T { x }

    fn main() {
      let Result::Ok(n) | Result::Err(n): Result<int, int> = Result::Ok(1 << 68);
      let read: (Result<str, str>) => str = take::<_>;
      let ids = [Result::<_, i32>::Ok(7), Result::<i32, _>::Err(9)];
      println(n >> 67, read(Result::Err("done")), ids.map(take));
    }
    "#,
    "2 done [7, 9]\n",
  );
}

#[test]
fn a_conditional_binding_retains_its_per_branch_type_tests() {
  expect(
    r#"
    fn classify(x: i32 | str | None) -> str {
      let None | _: str = x else { return "number"; };
      "text or missing"
    }

    fn low(x: i32 | str) -> bool {
      let (0 | 1): i32 = x else { return false; };
      true
    }

    fn main() {
      println(classify(3), classify(None), classify("hi"));
      println(low(0), low(1), low(2), low("no"));
    }
    "#,
    "number text or missing text or missing\ntrue true false false\n",
  );
}

#[test]
fn typed_alternatives_can_project_different_union_members() {
  expect(
    r#"
    struct North { x: i32 }
    struct South { name: str, y: i32 }
    type Point = North | South;

    fn coordinate((North { x: n }: North) | (South { y: n, .. }: South): Point) -> i32 {
      n
    }

    fn main() {
      let points: [Point] = [North { x: 4 }, South { name: "S", y: -3 }];
      println(points.map(coordinate));
    }
    "#,
    "[4, -3]\n",
  );
}

#[test]
fn shared_bindings_do_not_repeat_initializers_or_loop_inputs() {
  expect(
    r#"
    enum Data<T> { Row(T) }
    type Item = Data<(i32, i32)>;

    fn source() -> [Item] {
      println("read");
      [Item::Row((1, 7)), Item::Row((0, 8))]
    }

    fn main() {
      for (i, Item::Row((0, n) | (n, _))) in source().enumerate() {
        println(i, n);
      }
      let Item::Row((key, value)) = source()[0];
      println(key, value);
    }
    "#,
    "read\n0 1\n1 8\nread\n1 7\n",
  );
}

#[test]
fn full_ranges_and_singletons_need_no_conditional() {
  expect(
    r#"
    enum Start { Here }
    enum Hint<T> { Marker(T) }

    fn keep(Start::Here: Start, n @ ..=2147483647: i32) -> i32 { n }

    fn main() {
      let Hint::Marker(None) = Hint::Marker(None);
      let whole @ (true | false) = true;
      let v @ ..0 | v @ 0.. = 1n << 70;
      println(keep(Start::Here, -2147483648), whole, v >> 68);
    }
    "#,
    "-2147483648 true 4\n",
  );
}

#[test]
fn independent_groups_can_bind_and_capture_different_columns() {
  expect(
    r#"
    fn main() {
      let rows = [((0, 2), (true, 8, 9)), ((7, 5), (false, 2, 4))];
      let fs = [() => x + y for ((0, x) | (x, _), (true, y, _) | (false, _, y)) in rows];
      println(fs.map(f => f()));
    }
    "#,
    "[10, 11]\n",
  );
}
