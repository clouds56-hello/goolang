use super::expect;

#[test]
fn range_expressions_guide() {
  super::expect_guide(include_str!("../../rfcs/0113-range-expressions.md"));
}

#[test]
fn ranges_group_between_shifts_and_membership() {
  expect(
    r#"
    fn main() {
      let start = 2;
      let stop = 4;
      println(2 in 1..3, 3 in 1..3, 3 in 1..=3);
      println(1..3 == 1..=2, 3..3 != 6..=2);
      println(list(start + 1..stop * 2 - 1));
      println(list(1 << 1..=12 >> 1));
      println(list(-3..=-1), list((7 & 1)..(2 | 5)));
      println([n in 2..=3 for n in 0..=4]);
      if 5 in start..stop+2 && false || 2 in 2..=stop { println("yes"); }
      println(f"{3..6=} {(1..=4).sum():04}");
    }
    "#,
    concat!(
      "true false true\n",
      "true false\n",
      "[3, 4, 5, 6]\n",
      "[2, 3, 4, 5, 6]\n",
      "[-3, -2, -1] [1, 2, 3, 4, 5, 6]\n",
      "[false, false, true, true, false]\n",
      "yes\n",
      "3..6=range(3, 6) 0010\n",
    ),
  );
}

#[test]
fn bounds_flow_through_defaults_callbacks_and_captures() {
  expect(
    r#"
    fn select<T>(fallback: Option<T>, value: T) -> T { fallback.unwrap_or(value) }
    fn schedule(start: i32, stop: i32, span: range = start..stop) -> [i32] {
      span.list()
    }
    fn run<T>(xs: [T], f: (T) => range) -> [[i32]] { xs.map(f).map(list) }

    fn main() {
      println(schedule(4, 7), schedule(stop: 4, start: 1), schedule(1, 2, 8..=10));
      println(run([2, 3], n => n..n + 2));
      let r = select(Option::None, 2..=4);
      println(r, r[0], r.get(3), r[1..], r[..=1]);
      let items = [1..=n for n in 1..5 if n in 1..4];
      println(items.map(sum));
      let mut left = 2;
      let mut end = 6;
      let original = () => left..end;
      left = 3;
      end = 9;
      println(original(), left..end);
    }
    "#,
    concat!(
      "[4, 5, 6] [1, 2, 3] [8, 9, 10]\n",
      "[[2, 3], [3, 4]]\n",
      "range(2, 5) 2 Option::None range(3, 5) range(2, 4)\n",
      "[1, 3, 6]\n",
      "range(2, 6) range(3, 9)\n",
    ),
  );
}

#[test]
fn patterns_and_field_values_use_separate_range_rules() {
  expect(
    r#"
    struct Event { title: str, hours: range }
    fn choose(day: i32) -> range {
      match day {
        1..=5 => 8..17,
        6 => 10..=13,
        _ => 0..0,
      }
    }
    fn main() {
      let desk = Event { title: "Desk", hours: choose(2) };
      let tour = Event { hours: 12..=14, ..desk };
      println(desk.hours, tour.hours, choose(6), choose(7));
      let selected: range | bool = if 4 in 1..=5 { 0..=2 } else { false };
      if selected is range { println(selected.len()); }
      let slots = {"morning": 7..12, "afternoon": 12..17};
      println(slots["morning"], slots["afternoon"].sum());
      println([n for n in 0..8 if let 2..=6 = n && n in 3..6]);
    }
    "#,
    concat!(
      "range(8, 17) range(12, 15) range(10, 14) range(0, 0)\n",
      "3\n",
      "range(7, 12) 70\n",
      "[3, 4, 5]\n",
    ),
  );
}

#[test]
fn direct_iteration_and_slice_bounds_keep_their_existing_grammar() {
  expect(
    r#"
    fn main() {
      println([n for n in 5 & 1..2 | 4], [n for n in (2..=5)]);
      let mut data = [0, 1, 2, 3, 4, 5];
      println(data[2 & 1..2 | 1], data[1..=2 & 3]);
      data[1..=2] = list(7..=8);
      println(data, (1..=5)[0..=2]);
      let mut count = 0;
      for n in 2147483646..=2147483647 { count += 1; continue; }
      for n in -2147483648..2147483647 { count += 1; break; }
      println(count, [i for i in 2147483646..=2147483647]);
      let mut k = 0;
      for i in 0..4 {
        for j in (i..=3).reversed() { k += j; }
      }
      println(k);
    }
    "#,
    concat!(
      "[1, 2, 3, 4, 5] [2, 3, 4, 5]\n",
      "[0, 1, 2] [1, 2]\n",
      "[0, 7, 8, 3, 4, 5] range(1, 4)\n",
      "3 [2147483646, 2147483647]\n",
      "20\n",
    ),
  );
}

#[test]
fn large_intervals_support_constant_work_without_materialization() {
  expect(
    r#"
    fn main() {
      let full = 0..2147483647;
      let low = -2147483648..=-2;
      let top = 2147483646..=2147483646;
      println(full.len(), full.sum(0n), full.get(2147483646));
      println(low.len(), low[0], low.last(), low.sum(0n));
      println(top, top.stop, top.sum(), top.get(1));
      println((2..=1).len(), (1..1).len(), (7..=2).start, (7..=2).stop);
      println(full.reversed().take(3), low.step_by(1000000000).take(3));
      println(2147483646 in full, -2147483648 in low, 0 in low);
    }
    "#,
    concat!(
      "2147483647 2305843005992468481 Option::Some(2147483646)\n",
      "2147483647 -2147483648 Option::Some(-2) -2305843010287435775\n",
      "range(2147483646, 2147483647) 2147483647 2147483646 Option::None\n",
      "0 0 7 3\n",
      "[2147483646, 2147483645, 2147483644] [-2147483648, -1147483648, -147483648]\n",
      "true true false\n",
    ),
  );
}

#[test]
fn bounds_run_once_in_order_with_ordinary_control_flow() {
  expect(
    r#"
    fn note(x: i32) -> i32 { print(x); x }
    fn ahead(first: bool) -> i32 {
      let numbers = { if first { return 10; } note(1) }..={ if !first { return 12; } note(3) };
      numbers.sum()
    }
    fn read(lower: Option<i32>, upper: Option<i32>) -> Option<range> {
      Option::Some(note(lower!)..=note(upper!))
    }
    fn main() {
      println(note(1)..note(6));
      println(note(3) in note(1)..=note(4));
      println(ahead(true), ahead(false));
      println(read(Option::None, Option::Some(4)), read(Option::Some(2), Option::None));
      println(read(Option::Some(1), Option::Some(3)));
      println(false && 1 in 0..=2147483647, true || 1 in -2147483648..1);
      let mut base = 1;
      let numbers = base..{ base = 2; base + 2 };
      println(numbers, base);
    }
    "#,
    concat!(
      "16range(1, 6)\n",
      "314true\n",
      "110 12\n",
      "2Option::None Option::None\n",
      "13Option::Some(range(1, 4))\n",
      "false true\n",
      "range(1, 4) 2\n",
    ),
  );
}

#[test]
fn early_exits_in_either_bound_can_supply_the_enclosing_result() {
  expect(
    r#"
    fn fail_start() -> i32 {
      let stored = { return 13; }..=2147483647;
      stored.len()
    }
    fn fail_end() -> i32 {
      let stored = 1..={ return 14; };
      stored.len()
    }
    fn main() {
      println(fail_start(), fail_end());
      let lo = loop { let values = { break [4]; }..9; break []; };
      let hi = loop { let values = 4..={ break [5]; }; break []; };
      println(lo, hi);
      let result = loop { break 3..=7; };
      println(result, result.step);
      let changed = loop {
        for inner in 1..=2 {
          let value = inner..{ if inner == 1 { continue; } 4 };
          println(value);
        }
        break true;
      };
      println(changed);
    }
    "#,
    concat!(
      "13 14\n",
      "[4] [5]\n",
      "range(3, 8) 1\n",
      "range(2, 4)\n",
      "true\n",
    ),
  );
}

#[test]
fn local_bindings_affect_calls_and_leave_range_values_intact() {
  expect(
    r#"
    struct Other { n: i32 }
    impl Other {
      fn sum(self) -> i32 { self.n }
      fn range(self) -> range { 10..12 }
    }
    fn main() {
      let range = (n: i32) => n * 2;
      let step = Other { n: 8 };
      println(range(2), range(step), step.range());
      let sum = (xs: range) => xs.len();
      println((3..7).sum(), sum(3..=7), sum(step), step.sum());
      println([2..5, 7..7].map(sum), (10..15).step_by(2));
    }
    "#,
    concat!(
      "4 range(10, 12) range(10, 12)\n",
      "4 5 8 8\n",
      "[3, 0] [10, 12, 14]\n",
    ),
  );
}

#[test]
fn record_updates_can_build_ranges_in_fields_and_in_the_base() {
  expect(
    r#"
    struct Event { name: str, hours: range }
    fn saved(hours: range) -> Event { Event { name: "saved", hours } }
    fn main() {
      let first = Event { hours: 1..4, ..saved(8..17) };
      let second = Event { name: "new", ..saved(10..=12) };
      let Event { hours, .. } = second;
      println(first, hours, second.name);
      let rows = [first, second];
      match rows { [Event { hours, .. }, ..left] => println(hours, left.len()), _ => () };
    }
    "#,
    concat!(
      "Event { name: \"saved\", hours: range(1, 4) } range(10, 13) new\n",
      "range(1, 4) 1\n",
    ),
  );
}

#[test]
fn invalid_stops_and_lengths_fail_after_evaluating_both_bounds() {
  for expr in [
    "value(-2147483648)..value(0)",
    "value(-1)..=value(2147483646)",
    "value(2147483647)..=value(2147483647)",
    "value(2147483646)..=value(2147483647)",
    "(value(0)..=value(2147483647)).len()",
    "0 in value(-2)..value(2147483647)",
  ] {
    let source = format!(
      r#"fn value(n: i32) -> i32 {{ print("x"); n }}
      fn main() {{
        let result = {expr};
        print("finished");
      }}"#
    );
    for output in super::run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, b"xx", "{expr}");
    }
  }
}
