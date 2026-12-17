use super::expect;

#[test]
fn list_guide() {
  super::expect_guide(include_str!("../../rfcs/0038_list_patterns.md"));
}

#[test]
fn exact_lengths_prefixes_suffixes_and_rest_slices_keep_the_input() {
  expect(
    r#"
    type Batch<T> = [T];
    fn ends<T>(items: Batch<T>) -> Option<(T, Batch<T>, T)> {
      let [first, ..middle, last,] = items else { return Option::None; };
      Option::Some((first, middle, last))
    }
    fn main() {
      let [..mut xs]: [int] = [];
      xs = xs.append(7);
      println(xs, ends(xs), ends([2, 3]), ends(["a", "b", "c", "d"]));
      let items = [5, 6, 7, 8];
      let [mut a, ..mut mid, mut b] = items else { return; };
      a += 2;
      b += 1;
      mid = mid.append(a + b);
      println(a, mid, b, items);
      if let [..front, 7, 8] = items { println(front); }
      if let [5, 6, ..back] = items { println(back); }
      if let [5, .._, 8] = items { println("ok"); }
      if let [5, 6, 7, 8] = items { println("exact"); }
      for [..all] in [[], [3], [1, 2]] { print(all.len()); }
      println([list for [..list] in [[1], [], [2]]]);
    }
    "#,
    concat!(
      "[7] Option::None Option::Some((2, [], 3)) ",
      "Option::Some((\"a\", [\"b\", \"c\"], \"d\"))\n",
      "7 [6, 7, 16] 9 [5, 6, 7, 8]\n[5, 6]\n[7, 8]\nok\nexact\n",
      "012[[1], [], [2]]\n",
    ),
  );
}

#[test]
fn list_tests_precede_element_access_and_preserve_short_circuit_guards() {
  expect(
    r#"
    fn read(v: [i32]) -> [i32] { print("i"); v }
    fn mark(xs: [i32]) -> bool { print(xs); xs.len() == 1 }
    fn classify(xs: [i32]) -> i32 {
      match read(xs) {
        [0, ..rest, 4] | [4, ..rest, 0] if mark(rest) => rest[0],
        [_, x] => x,
        [x] => x,
        _ => -1,
      }
    }
    fn class(xs: [bool]) -> i32 {
      match xs {
        [] => 0,
        [true, ..] => 1,
        [.., false] => 2,
        [false, .., true] => 3,
      }
    }
    fn main() {
      for row in [[], [0], [0, 4], [4, 9, 0], [0, 1, 2, 4], [7, 2, 4]] {
        println(classify(row));
      }
      for row in [[], [true], [false], [false, false], [true, false], [false, false, true]] {
        print(class(row));
      }
      println();
      if let [[true, ..], .., [.., false]] = [[true]] { println("bad"); }
    }
    "#,
    "i-1\ni0\ni[]4\ni[9]9\ni[1, 2]-1\ni-1\n012213\n",
  );
}

#[test]
fn list_pattern_bindings_work_in_while_let_comprehensions_and_captures() {
  expect(
    r#"
    fn main() {
      let rows = [[], [4], [1, 2], [1, 2, 3], [9, 8, 7, 6]];
      let pairs = [(first, last) for row in rows if let [first, .., last] = row];
      let captures = [() => rest for xs in rows if let [_, ..rest] = xs];
      println(pairs, captures[0](), captures[1](), captures[3]());
      let mut todo = [0, 1, 2, 3, 4];
      let original = todo;
      let mut sum = 0;
      while let [item, ..tail] = todo {
        todo = tail;
        if item == 1 { continue; }
        if item == 3 { break; }
        sum += item;
      }
      println(original, todo, sum);
      let order = [last for (_, row) in rows.enumerate() if let [.., last] = row];
      println(order);
    }
    "#,
    "[(1, 2), (1, 3), (9, 6)] [] [2] [8, 7, 6]\n[0, 1, 2, 3, 4] [4] 2\n[4, 2, 3, 6]\n",
  );
}

#[test]
fn nested_lists_in_union_members_generic_records_and_enum_payloads() {
  expect(
    r#"
    struct Row<T> { values: [T] }
    enum Feed<T> { Batch(Row<T>), Missing }
    type Source = [str] | i32 | None;

    fn summarize(source: Source) -> str {
      match source {
        []: [str] => "empty",
        [first, ..rest]: [str] => f"{first}/{rest.len()}",
        n: i32 => str(n),
        None => "?",
      }
    }

    fn main() {
      let values: [Source] = [list::<str>(), ["x", "y"], 7, None];
      println(values.map(summarize));
      let feeds: [Feed<Option<i32>>] = [
        Feed::Missing,
        Feed::Batch(Row { values: [Option::Some(5), Option::None] }),
      ];
      if let [Feed::Missing, .., Feed::Batch(Row { values: [Option::Some(x), ..rest] })] = feeds {
        println(x, rest);
      }
      let rows = [[1, 2], [4, 5, 6]];
      match rows {
        [[1 | 2, x], .., [..ys, 5 | 6]] => println(x, ys),
        _ => println("missing"),
      };
      let xs = [[1, 2], [2, 3, 4]];
      let result = match xs {
        [[], ..] => Option::None,
        [_, .., [first, ..]] => Option::Some(first),
        _ => Option::None,
      };
      println(result);
    }
    "#,
    "[\"empty\", \"x/1\", \"7\", \"?\"]\n5 [Option::None]\n2 [4, 5]\nOption::Some(2)\n",
  );
}

#[test]
fn only_the_first_matching_alternative_reaches_the_guard() {
  expect(
    r#"
    fn accept(rest: [i32]) -> bool { print(rest); rest == [1, 2] }
    fn main() {
      for xs in [[1, 2, 3], [1, 2, 1], [1, 1, 2]] {
        match xs {
          [1, ..tail] | [..tail, 1] if accept(tail) => println("yes"),
          _ => println("no"),
        };
      }
    }
    "#,
    "[2, 3]no\n[2, 1]no\n[1, 2]yes\n",
  );
}

#[test]
fn direct_patterns_use_the_logical_length_and_hold_snapshots_through_guards() {
  expect(
    r#"
    fn mark(n: i32) -> range { print(n); range(n) }
    fn main() {
      let full = range(2147483647);
      match full.enumerate(1).reversed() {
        [(2147483647, first), .., (1, last)] => println(first, last),
        _ => println("failed"),
      };
      let [(a, b), .., (x, y)] = full.zip(full.reversed()) else { return; };
      println(a, b, x, y);
      if let [_] = full.reversed() { println("bad"); }
      if let [_] = zip(mark(0), mark(3)) { println("bad"); }
      println();
      let mut xs = [1, 2, 3];
      match xs.enumerate().reversed() {
        [(_, 3), ..] if { xs = [9]; false } => println("wrong"),
        [(i, first), .., (_, last)] => println(i, first, last, xs),
        _ => println("missing"),
      };
      let mut index = 0;
      while let [(_, i), ..] = range(3 - index).enumerate().reversed() {
        index += 1;
        print(i);
      }
      println();
    }
    "#,
    "2147483646 0\n0 2147483646 2147483646 0\n03\n2 3 1 [9]\n210\n",
  );
}

#[test]
fn captured_traversal_windows_keep_original_positions_scalars_and_subtuples() {
  expect(
    r#"
    fn main() {
      for n in 0..9 {
        let s = "aé海🌙ßb";
        let expected = zip(s.reversed(), range(n)).enumerate(-1).reversed();
        match zip(s.reversed(), range(n)).enumerate(-1).reversed() {
          [a, ..middle, b] => {
            assert(a == expected[0] && b == expected[expected.len() - 1]);
            assert(middle == expected[1..expected.len() - 1]);
          },
          remaining => assert(remaining == expected),
        };
        if let [..prefix, _] = range(n).zip(s).reversed() {
          let rows = range(n).zip(s).reversed();
          assert(prefix == rows[..rows.len() - 1]);
        }
        if let [_, ..suffix] = range(n).zip(s).reversed() {
          let rows = range(n).zip(s).reversed();
          assert(suffix == rows[1..]);
        }
      }
      let xs = [[1], [2, 3], [4, 5, 6]];
      if let [(2, [4, ..rest]), .., (0, [last])] = xs.enumerate().reversed() {
        println(rest, last);
      }
      let tail = match "aé海🌙z".reversed() {
        ["a", ..xs] | [..xs, "a"] => xs,
        _ => [],
      };
      println(tail);
      let captures = [() => middle for n in 2..6 if let [_, ..middle, _] = range(n).reversed()];
      println(captures[0](), captures[1](), captures[3]());
      let full = match "ab".enumerate() { [..all] => all };
      println(full);
    }
    "#,
    "[5, 6] 1\n[\"z\", \"🌙\", \"海\", \"é\"]\n[] [1] [3, 2, 1]\n[(0, \"a\"), (1, \"b\")]\n",
  );
}
