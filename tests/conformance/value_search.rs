use super::{expect, run};

#[test]
fn value_search_guide() {
  super::expect_guide(include_str!("../../rfcs/0085_value_search.md"));
}

#[test]
fn compare_whole_items_and_preserve_union_tags() {
  expect(
    r#"
    struct Ticket { name: str, seats: [i32] }
    enum Entry { Row(Ticket), Exit }
    fn main() {
      let t = Ticket { name: "bay", seats: [1, 2] };
      let entries = [Entry::Row(t), Entry::Exit, Entry::Row(t)];
      let key = Entry::Row(Ticket { seats: [1, 2], name: "bay" });
      println(entries.count(key), index(entries, key, 1), entries.index(Entry::Exit));
      let keys: [i32 | int | str] = [1, "1", 1n, 1];
      let narrow: i32 | str = "1";
      println(keys.count(1), keys.count(1n), keys.index(narrow));
      let nan = float("nan");
      let item = [nan];
      println([nan, nan].count(nan), [item, item].count(item), [-0.0, 0.0].count(0));
      let data: [bytearray] = [b"one", b"two", b"one"];
      println(data.index(b"two"), data.count(memoryview(b"!one!")[1..4]));
      let scores = [{"a": 3, "b": 7}, {"b": 7, "a": 3}];
      println(scores.count({"a": 3, "b": 7}), [range(1,6,2)].count(range(1,7,2)));
      println("aaaa".count("aa"), ["aaaa"].count("aa"), [b"aa"].count(b"a"));
    }
    "#,
    "2 2 1\n2 1 1\n0 0 2\n1 2\n2 1\n2 0 0\n",
  );
}

#[test]
fn missing_literal_types_can_come_from_either_side() {
  expect(
    r#"
    fn echo<T>(x: T) -> T { x }
    fn main() {
      let empty: [i32] = [];
      let x = "outside";
      let rows: [i32 | str] = ["other", 3];
      println([].count("bay"), list().count(1), echo([]).count(2));
      println([[], [1]].index([]), [[], []].count(empty));
      println([Option::Some(1), Option::None].index(Option::None));
      println([].zip([1]).count(("x", 1)), [].enumerate().count((0, b"two")));
      println(zip([], [1n]).count(("x", 1)), count(zip([], [bytearray()]), ("x", b"y")));
      println([([], 1n)].count(([3], 1)), [([], bytearray(b"y"))].index((empty, b"y")));
      println([[] for _ in range(3)].index(empty), [[] for _ in range(2)].count([1]));
      println([].count([x for x in rows if x is i32]), x);
      println([[]].count([x for (x, _) in [(4, "4")]]));
      println({ let _ = 1; [] }.count(7), (if true { [] } else { [] }).count(4));
    }
    "#,
    "0 0 0\n0 2\n1\n0 0\n0 0\n0 0\n0 0\n0 outside\n0\n0 0\n",
  );
}

#[test]
fn huge_progressions_find_the_original_or_projected_position() {
  expect(
    r#"
    fn main() {
      let up = range(-2147483648, 2147483646, 2);
      let down = range(2147483647, -2147483648, -3);
      println(up.len(), up.index(2147483644), down.index(-2147483645));
      println(up.count(-2147483648), up.count(2147483646), up.count(2147483643));
      println(down.reversed().index(-2147483645), up.reversed().index(-2147483648));
      let edge = range(2147483647, -2147483648, -2147483648);
      println(edge.index(-1), edge.count(0), edge.index(2147483647, None, -1));
      let p = range(2147483647);
      println(p.step_by(2).reversed().index(0, -1), p.reversed().step_by(2).index(10));
      println(p.drop(2147483646).step_by(2147483647).reversed().count(0));
      println(p.step_by(2).step_by(2147483647).count(0), p.step_by(2).index(8, 4, 5));
      println(p.reversed().step_by(3).drop(10).index(2147483616), p.count(7, 8));
      println(p[2147483640..].reversed().index(2147483643), p[0..0].count(0));
      println(p.enumerate().index((2147483646, 2147483646), -1));
      println(zip(p, p.reversed()).count((2147483646, 0), -1));
    }
    "#,
    concat!(
      "2147483647 2147483646 1431655764\n1 0 0\n0 2147483646\n1 0 0\n",
      "1073741823 1073741818\n0\n1 4\n0 0\n3 0\n2147483646\n1\n",
    ),
  );
}

#[test]
fn compact_ranges_and_materialized_values_compare_the_same_numbers() {
  expect(
    r#"
    fn main() {
      let r = range(-4, 5, 2);
      let saved = r.reversed();
      let i: int | i32 = 2;
      let n: int | i32 = 2n;
      println(r.count(i), r.count(n), saved.index(i), saved.count(n));
      for x in [-2147483649n, -4n, 0n, 2n, 3n, 2147483648n, 1n << 400] {
        assert(r.count(x) == saved.count(x));
      }
      for x in [float("nan"), float("inf"), -0.0, 2.0, -1.5, -4.5, 1.0e90] {
        assert(r.reversed().count(x) == saved.count(x));
      }
      for x in [complex(2, 0), complex(0, 2), complex(-4.5, 0), complex(0, -0.0)] {
        assert(r.reversed().count(x) == saved.count(x));
      }
      println(r.index(-4n), r.reversed().index(2.0), r.step_by(2).index(complex(0, 0)));
      println(r.count(-0.0), r.count(2.5), r.count(complex(2, 1)), r.count(1n << 400));
    }
    "#,
    "1 0 1 0\n0 1 1\n1 0 0 0\n",
  );
}

#[test]
fn required_search_reports_absence_after_evaluating_every_argument() {
  for input in ["[1, 2, 3]", "range(4)", "range(4).reversed()", "[]"] {
    let source = format!(
      r#"
      fn note(n: i32) -> i32 {{ print(n); n }}
      fn main() {{
        println({input}.index(note(2), note(3), note(1)));
      }}
      "#
    );
    for output in run(&source) {
      assert!(!output.status.success(), "{input}");
      assert_eq!(output.stdout, b"231", "{input}");
    }
  }
}

#[test]
fn arguments_keep_order_and_earlier_mutable_reads_are_snapshots() {
  expect(
    r#"
    fn note(n: i32) -> i32 { print(n); n }
    fn data() -> [i32] { print("s"); [7, 4, 7] }
    fn skip() -> i32 { data().index({ return 6; }, note(1), note(2)) }
    fn early() -> i32 { data().count(note(4), { return 5; }, note(2)) }
    fn stop(n: Option<i32>) -> Option<i32> {
      Option::Some(index(data(), note(7), n?, note(3)))
    }
    fn main() {
      println(data().index(note(7), note(1), note(3)));
      println(count(data(), note(7), note(0), note(2)));
      println([].count(note(7), note(1), note(3)));
      println(skip(), early(), stop(Option::None), stop(Option::Some(1)));
      let mut items = [1, 2, 1];
      let mut key = 1;
      let mut start = -1;
      let found = items.index(key, { items = [9]; key = 2; start }, { start = 0; 3 });
      println(items, key, start, found);
      let mut r = range(3, 11, 2);
      let hits = r.count({ r = range(0); 7 });
      println(hits, r.len());
    }
    "#,
    "s7132\ns7021\n7130\nss4s7s736 5 Option::None Option::Some(2)\n[9] 2 0 2\n1 0\n",
  );
}

#[test]
fn search_names_obey_receiver_and_lexical_priority() {
  expect(
    r#"
    struct Counter { base: i32 }
    impl Counter {
      fn index(self) -> i32 { self.base }
      fn count(self, by: i32 = 1) -> i32 { self.base + by }
    }
    struct Other { index: (i32) => i32 }
    fn count(items: [i32], n: i32) -> i32 { items.len() + n }
    fn main() {
      let c = Counter { base: 12 };
      println(c.index(), index(c), c.count(), count(c, by: 4));
      println(count([8], 8), [8].count(8), main::count([], 9));
      let other = Other { index: x => x * 2 };
      println(other.index(5), [8].index(8));
      let index = (xs: [bytearray], n: i32) => xs.len() + n;
      let count = (xs: [i32], n: i32) => xs.len() * n;
      println([b"a"].index(6), index([], 7), count([8, 9], 3), [8, 9].count(3));
      println(index(c), c.index(), count(c, 3), c.count(3));
    }
    "#,
    "12 12 13 16\n9 9 9\n10 0\n7 7 6 6\n12 12 15 15\n",
  );
}

#[test]
fn bounds_follow_logical_positions_on_shortened_or_reversed_text_rows() {
  expect(
    r#"
    fn main() {
      let text = "海a海🌙海a海";
      let rows = zip(text, [1, 3, 1, 7, 1, 9]).reversed().drop(1);
      let limits = [-2147483648, -8, -5, -2, -1, 0, 1, 2, 4, 5, 7, 2147483647];
      for start in limits {
        for end in limits {
          let a = rows.count(("海", 1), start, end);
          let b = zip(text, [1, 3, 1, 7, 1, 9]).reversed().drop(1).count(("海", 1), start, end);
          assert(a == b);
          if a > 0 {
            let found = rows.index(("海", 1), start, end);
            let pos = zip(text, [1, 3, 1, 7, 1, 9]).reversed().drop(1).index(("海", 1), start, end);
            assert(pos == found);
          }
        }
      }
      println(rows.count(("海", 1)), rows.index(("海", 1), -2));
      println(text.reversed().step_by(2).count("海", -3), text.reversed().index("海", 1));
      println(text.enumerate(2147483647).index((-2147483648, "a")));
    }
    "#,
    "3 4\n3 2\n1\n",
  );
}

#[test]
fn computed_keys_supply_empty_list_context_after_the_receiver_runs() {
  expect(
    r#"
    multi fn event(n: i32) -> i32 { print("n"); print(n); n }
    multi fn event(s: str) -> str { print("s"); print(s); s }
    struct Marker {}
    impl Marker { fn count(self) -> i32 { 9 } }

    fn stop(skip: bool) -> i32 {
      { print("z"); if skip { return 7; }; [] }.count(2.event())
    }

    fn main() {
      let mut n = 3;
      println([].count(event(3)), count([], "x".event()));
      println({ print("a"); n = 6; [] }.count(event(n)));
      println(zip([1], []).count((1, event(2))));
      println(count(zip([], [1n], [[2]], [bytearray()]), (event("a"), 1, [], b"x")));
      println(zip([], zip([], [1n])).count((event("a"), (event(3), 2))));
      println([[] for _ in { print("c"); range(3) }].count([event(4)]));
      println(stop(true), Marker {}.count());
      let call = (n: i32) => { print("f"); n };
      println({ print("k"); [] }.count(call(7)));
    }
    "#,
    "n3sx0 0\nan60\nn20\nsa0\nsan30\ncn40\nz7 9\nkf0\n",
  );
}
