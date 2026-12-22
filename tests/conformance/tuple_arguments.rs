use super::expect;

#[test]
fn tuple_argument_guide() {
  super::expect_guide(include_str!("../../rfcs/0125-tuple-arguments.md"));
}

#[test]
fn literals_supply_context_and_constants_keep_dependencies() {
  expect(
    r#"
    fn edits(data: bytearray, n: int, xs: [int], f: (int) => int) {
      println(data, f(n), xs);
    }

    fn main() {
      edits(...(b"ok", 3, [], n => n * 2));
      println(format(...(15, "04x")), NUMBER);
      let saved = (b"ok",);
      println(...saved, ...((1, 2),), ...("hi",));
    }

    const NUMBER: int = abs(...(DELTA,));
    const DELTA: i32 = -6;
    "#,
    "bytearray(b'ok') 6 []\n000f 6\nb'ok' (1, 2) hi\n",
  );
}

#[test]
fn each_spread_runs_once_between_adjacent_expressions_and_before_defaults() {
  expect(
    r#"
    fn tap(n: i32) -> i32 { print(f"[{n}]"); n }

    fn pair(n: i32) -> (i32, i32) {
      print(f"<{n}>");
      (n, n + 1)
    }

    fn digits(a: i32, b: i32, c: i32, d: i32, e: i32 = tap(5)) -> i32 {
      a * 10000 + b * 1000 + c * 100 + d * 10 + e
    }

    fn get_fn() -> (i32, i32) => i32 {
      print("F");
      (a, b) => a * b
    }

    fn main() {
      println(digits(tap(1), ...pair(2), tap(4)));
      println(digits(...pair(1), ...pair(3), e: tap(6)));
      println(tap(1).digits(...pair(2), e: tap(6), d: tap(4)));
      println(get_fn()(...pair(3)));
      let mut f = (x: i32, y: i32) => x + y;
      println(f(...{ f = (x: i32, y: i32) => x * y; pair(3) }), f(5, 6));
      let mut t = (1, 2);
      println(...t, { t = (3, 4); 5 }, ...t);
    }
    "#,
    "[1]<2>[4][5]12345\n<1><3>[6]12346\n[1]<2>[6][4]12346\nF<3>12\n<3>7 30\n1 2 5 3 4\n",
  );
}

#[test]
fn receiver_priority_and_qualified_associated_and_callable_fields() {
  expect(
    r#"
    struct Point { n: i32 }
    struct Op { run: (i32, i32) => i32 }

    impl Point {
      fn sum(self, value: i32, extra: i32 = 0) -> i32 { self.n + value + extra }
      fn product(a: i32, b: i32) -> i32 { a * b }
    }

    fn sum(point: Point, value: i32) -> i32 { -1 }

    fn main() {
      let point = Point { n: 6 };
      let full = (point, 7);
      let part = (7,);
      let slot = (3, 4);
      println(sum(...full), point.sum(...part), sum(...full, extra: 5));
      let sum = (p: Point, x: i32) => 0;
      println(sum(...full), point.sum(...part, extra: 4));
      let op = Op { run: (x, y) => x - y };
      let bound = point.sum;
      println(bound(...slot), Point::product(...slot), op.run(...slot));
    }
    "#,
    "13 13 18\n13 17\n13 12 -1\n",
  );
}

#[test]
fn overloads_generic_context_callbacks_and_enum_fields() {
  expect(
    r#"
    enum Duo<T> { Both(T, T) }
    multi fn group(a: i32, b: i32) -> i32 { a + b }
    multi fn group(a: str, b: str) -> str { a + b }

    fn add<T>(xs: [T], item: T) -> [T] { xs + [item] }
    fn use_pair<T>(op: (T, T) => T, pair: (T, T)) -> T { op(...pair) }
    fn main() {
      let p = ("a", "b");
      let n = (1, 2);
      let more = (3n,);
      let last = ([1, 2],);
      let values = [[], add([], ...more)];
      println(group(...p), use_pair(group, n), group(...n));
      println(values, Duo::Both([], ...last), Duo::<i32>::Both(...n));
      println(add::<int>([], ...more), use_pair(...(group, p)));
    }
    "#,
    "ab 3 3\n[[], [3]] Duo::Both([], [1, 2]) Duo::Both(1, 2)\n[3] ab\n",
  );
}

#[test]
fn tuple_rest_addition_and_repetition_forward_one_level() {
  expect(
    r#"
    fn apply(a: i32, b: str, c: i32, d: str) {
      println(a, b, c, d);
    }
    fn main() {
      let pairs = (1, "a", 2, "b");
      let (first, ..middle, last) = pairs;
      apply(first, ...middle, last);
      let x = (1, "a");
      let y = (2, "b");
      apply(...x + y);
      apply(...x * 2);
      let (_, ..tail) = y;
      println(...(x, y), ...tail);
    }
    "#,
    "1 a 2 b\n1 a 2 b\n1 a 1 a\n(1, \"a\") (2, \"b\") b\n",
  );
}

#[test]
fn narrowing_crosses_arguments_and_receivers_only_in_written_order() {
  expect(
    r#"
    type Pair = (i32, i32);
    fn digits(a: i32, b: i32, c: i32) -> i32 { a * 100 + b * 10 + c }
    multi fn next(n: i32) -> Pair { (n, n + 1) }
    multi fn next(s: str) -> (str, str) { (s, s) }

    fn test(p: Pair | None, n: i32 | None) -> i32 {
      let a = (if p is None { return 0; } else { 1 }).digits(...p);
      let b = digits(1 + (if n is None { return a; } else { 0 }), ...next(n));
      a + b
    }

    fn forward(n: i32 | None) -> i32 {
      digits(...if n is None { return 9; } else { (1, 2) }, n)
    }

    fn main() {
      println(test(None, 2), test((2, 3), None), test((2, 3), 4));
      println(forward(3), forward(None));
    }
    "#,
    "0 123 268\n123 9\n",
  );
}

#[test]
fn propagation_and_early_returns_skip_only_later_arguments() {
  expect(
    r#"
    fn tap(n: i32) -> i32 { print(n); n }

    fn pair(n: i32) -> Option<(i32, i32)> {
      print("P");
      if n == 0 { Option::None } else { Option::Some((n, n + 1)) }
    }

    fn sum4(a: i32, b: i32, c: i32, d: i32) -> i32 { a + b + c + d }

    fn visit(n: i32) -> Option<i32> {
      Option::Some(sum4(tap(1), ...pair(n)!, tap(4)))
    }

    fn early(n: i32) -> i32 {
      sum4({ if n == 0 { return 8; } tap(1) }, ...{ print("P"); if n == 1 { return 9; }; (2, 3) }, tap(4))
    }

    fn main() {
      println(visit(0));
      println(visit(2));
      println(early(0));
      println(early(1));
      println(early(2));
    }
    "#,
    "1POption::None\n1P4Option::Some(10)\n8\n1P9\n1P410\n",
  );
}

#[test]
fn loop_exits_keep_the_context_from_the_first_written_break() {
  expect(
    r#"
    fn count(a: i32, b: i32, c: i32) -> i32 { a + b + c }

    fn test(n: i32) -> int {
      let mut visits = 0;
      let total = 'outer: loop {
        visits += 1;
        let value = count(
          { if n == 0 { break 1n; } 1 },
          ...{
            if visits == 1 { continue; }
            if n == 1 { break 'outer 2; }
            let pair = (2, 3);
            pair
          }
        );
        break int(value);
      };
      total
    }

    fn main() { println(test(0), test(1), test(2)); }
    "#,
    "1 2 6\n",
  );
}

#[test]
fn defaults_closures_and_lexical_callbacks_see_the_tuple_source() {
  expect(
    r#"
    fn difference(a: i32, b: i32) -> i32 { b - a }
    fn width(bounds: (i32, i32), n: i32 = difference(...bounds)) -> i32 { n }
    fn expand(start: i32, n: i32) -> (i32, i32) { (start, start + n) }

    fn main() {
      let start = 4;
      let outer = (n: i32) => () => difference(...expand(start, n));
      let deferred = outer(9);
      let low = (1,);
      let data = [(1, 3), (4, 9)];
      let add = (x: i32, y: i32) => x + y;
      println(deferred(), width((2, 7)), data.map(p => add(...p)), 7.add(...low));
    }
    "#,
    "9 5 [4, 13] 8\n",
  );
}

#[test]
fn builtins_preserve_live_ranges_and_tuple_arguments() {
  expect(
    r#"
    fn source(n: i32) -> (range, (i32) => bool) {
      print("S");
      (0..n, x => x < 3)
    }

    fn main() {
      println(take_while(...source(2147483647)).len());
      println(drop_while(...source(2147483647)).first());
      let values = ([1, 2], 1, 9);
      let more = (5, 0);
      let hex = ("ff",);
      println(insert(...values), [1, 2].get(...more), bytes::fromhex(...hex));
      let args = (0, (x: i32, y: i32) => x + y);
      println([2, 4, 6].scan(...args));
    }
    "#,
    "S3\nSOption::Some(3)\n[1, 9, 2] 0 b'\\xff'\n[0, 2, 6, 12]\n",
  );
}

#[test]
fn typed_results_supply_context_through_projections_and_matches() {
  expect(
    r#"
    fn make<T>(a: T, b: T) -> [T] { [a, b] }
    fn keep<T>(value: T) -> T { value }
    fn get(pair: (int, int)) -> [int] {
      let op = (x: int, y: int) => x + y;
      let (first, ..rest) = pair;
      let all = [[], make(...pair)];
      let f = (empty: bool) => if empty { [] } else { keep(...(all[1],)) };
      [op(first, ...rest)] + f(false)
    }
    fn main() {
      let args = (2n, 3n);
      let v = match true { true => [], false => make(...args) };
      println(get(args), v);
    }
    "#,
    "[5, 2, 3] []\n",
  );
}

#[test]
fn direct_and_indirect_spreads_cross_the_wide_call_boundary() {
  for count in [999, 1000, 1050] {
    let args = (0..count)
      .map(|i| format!("x{i}: i32"))
      .collect::<Vec<_>>()
      .join(", ");
    let values = (0..count)
      .map(|i| i.to_string())
      .collect::<Vec<_>>()
      .join(", ");
    let last = count - 1;
    let src = format!(
      "fn read({args}) -> i32 {{ x0 + x500 + x{last} }}
      fn main() {{
        let values = ({values});
        let offset = 7;
        let op = ({args}) => x0 + x500 + x{last} + offset;
        println(read(...values), op(...values));
      }}"
    );
    expect(&src, &format!("{} {}\n", 500 + last, 507 + last));
  }
}

#[test]
fn tail_calls_forward_permuted_tuple_fields() {
  expect(
    r#"
    fn rotate(a: i32, b: i32, c: i32, n: i32) -> i32 {
      if n == 0 { return a * 100 + b * 10 + c; }
      let next = (b, c, a);
      rotate(...next, n: n - 1)
    }

    fn main() {
      let start = (1, 2, 3);
      println(rotate(...start, 500000), rotate(...start, n: 499999));
    }
    "#,
    "312 231\n",
  );
}
