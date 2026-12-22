use super::expect;

#[test]
fn tuple_rest_guide() {
  super::expect_guide(include_str!("../../rfcs/0121-tuple-rest-patterns.md"));
}

#[test]
fn middle_fields_keep_their_static_types() {
  expect(
    r#"
    fn middle<A, B>(row: (str, A, B, bool)) -> (A, B) {
      let (_, ..result, _) = row;
      result
    }

    fn main() {
      let row = ("key", 3, (true, 9), false);
      let (..all) = row;
      let (head, ..tail) = all;
      let (..front, end) = tail;
      println(head, front, end, middle(row));
      let (x, ..single, y) = (1, "tea", 2);
      let (..empty, z) = single;
      let (..unit,) = ();
      println(x + y, single, z, empty, unit);
    }
    "#,
    "key (3, (true, 9)) false (3, (true, 9))\n3 (\"tea\",) tea None None\n",
  );
}

#[test]
fn whole_alias_and_mutable_rest_preserve_captures() {
  expect(
    r#"
    fn input() -> (str, i32, bool) {
      print("read ");
      ("batch", 7, true)
    }

    fn main() {
      let original @ (name, ..mut tail) = input();
      let show = (n: i32) => tail.0 + n;
      tail = (20, false);
      println(name, original, show(1), tail);
      let (mut first, .., last) = original;
      first = "fresh";
      println(first, last, original.0);
    }
    "#,
    "read batch (\"batch\", 7, true) 8 (20, false)\nfresh true batch\n",
  );
}

#[test]
fn lambdas_and_direct_rows_unpack_only_needed_fields() {
  expect(
    r#"
    fn main() {
      let names = ["tea", "milk"];
      let prices = [7, 9];
      for (id, ..order) in zip([1, 2], names, prices) {
        println(id, order);
      }
      println(zip(names, prices).map(((..item, cost)) => (item.0, cost * 2)));
      let pairs = [middle for (_, ..middle, _) in zip(prices, names, prices, names)];
      println(pairs);
      for (i, (..label, n)) in pairs.enumerate() {
        println(i, label.0, n);
      }
    }
    "#,
    concat!(
      "1 (\"tea\", 7)\n",
      "2 (\"milk\", 9)\n",
      "[(\"tea\", 14), (\"milk\", 18)]\n",
      "[(\"tea\", 7), (\"milk\", 9)]\n",
      "0 tea 7\n",
      "1 milk 9\n",
    ),
  );
}

#[test]
fn nested_list_and_tuple_rests_can_bind_together() {
  expect(
    r#"
    fn main() {
      let rows = [(1, 2, 3), (3, 4, 5), (5, 6, 7)];
      let [(_, ..left), ..inside, (..right, _)] = rows else { return; };
      println(left, inside, right);
      if let [((1, ..numbers), ..tag), ..] = zip(
        zip([1, 2], [3, 4], [5, 6]), [true, false], ["x", "y"],
      ) && tag.0 {
        println(numbers, tag);
      }
    }
    "#,
    "(2, 3) [(3, 4, 5)] (5, 6)\n(3, 5) (true, \"x\")\n",
  );
}

#[test]
fn integer_ranges_and_parentheses_keep_their_meaning() {
  expect(
    r#"
    fn describe(row: (i32, str, i32)) -> str {
      match row {
        (..0, .., end) => str(end),
        (0..=2, ..tail) => tail.0,
        (3.., ..) => "large",
      }
    }

    fn main() {
      println(describe((-1, "low", 7)), describe((1, "ok", 2)), describe((8, "hi", 9)));
      println(match 2 { (..4) => true, (4..) => false });
      if let [(..4), ..rest] = [1, 2, 3] { println(rest); }
      if let (..=3, ..rest) = (2, 3n, "ok") { println(rest); }
    }
    "#,
    "7 ok large\ntrue\n[2, 3]\n(3, \"ok\")\n",
  );
}

#[test]
fn alternatives_select_the_first_matching_offset_before_the_guard() {
  expect(
    r#"
    fn pair(row: (i32, i32, i32, i32)) -> (i32, i32) {
      match row {
        (0, ..p, _) | (_, 0, ..p) if p.0 > 0 => p,
        (..p, _, _) => p,
      }
    }

    fn main() {
      println(pair((0, 0, 4, 5)), pair((0, 3, 2, 1)), pair((1, 0, 4, 5)));
    }
    "#,
    "(0, 0) (3, 2) (4, 5)\n",
  );
}

#[test]
fn typed_bindings_and_union_arms_retain_field_context() {
  expect(
    r#"
    type Entry = (int, [str], bytearray);

    fn show(value: Entry | str) -> str {
      match value {
        (id, ..data): Entry => str(id) + data.1.decode(),
        text: str => text,
      }
    }

    fn main() {
      let (..row): Entry = (1, [], b"ok");
      let f = ((id, ..part): Entry) => part.0.len() + i32(id);
      println(show(row), f(row), show("other"));
    }
    "#,
    "1ok 1 other\n",
  );
}

#[test]
fn conditional_bindings_cover_guards_loops_and_filters() {
  expect(
    r#"
    fn main() {
      let mut rows = [(true, "a", 1), (true, "b", 2), (false, "c", 3)];
      while let [(true, ..data), ..remaining] = rows {
        println(data);
        rows = remaining;
      }
      let items = [(1, 3, 9), (2, 4, 8), (1, 5, 7)];
      println([part for row in items if let (1, ..part) = row]);
      let (2, ..last) = items[1] else { return; };
      println(last);
    }
    "#,
    "(\"a\", 1)\n(\"b\", 2)\n[(3, 9), (5, 7)]\n(4, 8)\n",
  );
}

#[test]
fn discarded_fields_keep_subject_effects_in_source_order() {
  expect(
    r#"
    fn mark(n: i32) -> i32 {
      print(n);
      n
    }

    fn main() {
      let (first, .., last) = (mark(1), mark(2), mark(3), mark(4));
      println(first + last);
      let (_, .._, n) = (mark(5), mark(6), mark(7));
      println(n);
    }
    "#,
    "12345\n5677\n",
  );
}

#[test]
fn largest_tuple_can_supply_a_middle_without_per_field_code() {
  expect(
    r#"
    fn main() {
      let (a, ..middle, b) = (10, 20, 30) * 5461;
      println(a, middle.len(), middle[0], middle[16380], b);
    }
    "#,
    "10 16381 20 20 30\n",
  );
}
