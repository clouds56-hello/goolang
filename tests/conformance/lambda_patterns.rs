use super::expect;

#[test]
fn lambda_patterns_guide() {
  super::expect_guide(include_str!("../../rfcs/0050-lambda-patterns.md"));
}

#[test]
fn parameters_keep_their_slots_across_nested_projections_and_defaults() {
  expect(
    r#"
    type Row<T> = (T, str);
    struct Point<T> { x: T, y: T }
    type Corner<T> = Point<T>;

    fn apply<A, B>(v: A, f: (A) => B) -> B { f(v) }
    fn call<A, B, C, R>(a: A, b: B, c: C, f: (A, B, C) => R) -> R { f(a, b, c) }
    fn weight<T>(v: Row<T>, f: (Row<T>) => T = ((value, _)) => value) -> T { f(v) }
    fn main() {
      let shift = 7;
      let item = (Corner { x: 2, y: 3 }, ("tea", 5));
      let a = call(
        item, 11, (13, 17),
        ((Point { x, y }, (name, qty)), tax, (base, bonus)) =>
          (x, y, name, qty, tax, base, bonus, shift)
      );
      let b = apply(f: ((Corner { x: n, .. }, (_, m))) => n * m, v: item);
      let d: [bytearray] = apply((1, 2), ((a, b)) => [b"ok"]);
      println(a, b, d, weight((4, "a")));
      let (first, last) = [(1, 2), (3, 4)].fold((0, 0), ((lo, hi), (x, y)) => (lo + x, hi + y));
      println(first, last);
      let f = ((a, _): Row<str>, _: i32, (): (), [..all]: [i32]) => (a, all);
      println(f(("key", "ignored"), 1, (), [2, 3]));
    }
    "#,
    "(2, 3, \"tea\", 5, 11, 13, 17, 7) 10 [bytearray(b'ok')] 4\n4 6\n(\"key\", [2, 3])\n",
  );
}

#[test]
fn closures_capture_unpacked_values_and_observe_argument_order() {
  expect(
    r#"
    struct Hit { label: str, span: (i32, i32) }
    fn mark(n: i32) -> i32 { println(n); n }
    fn count(rows: [(i32, Option<i32>)]) -> Option<i32> {
      rows.try_fold(0, (sum, (cost, amount)) => Option::Some(sum + cost * amount?))
    }

    fn main() {
      let mut rate = 10;
      let label = "outer";
      let names = ["cat", "tea", "rice"];
      let hits = [Hit { label: name, span: (i, i + name.len()) } for (i, name) in names.enumerate(1)];
      let delayed = hits.map((Hit { label, span: (start, end) }) =>
        (n: i32) => f"{label} {(end - start) * rate + n}");
      rate = 0;
      println(delayed[2](1), delayed[0](2), delayed[1](3), label, rate);
      let measure: ((i32, i32), i32) => i32 = ((a, b), c) => {
        if a == 0 { return b; }
        a + b + c
      };
      println(measure((mark(1), mark(2)), mark(3)), measure((0, 4), 5));
      println(count([(2, Option::Some(3)), (4, Option::Some(2))]));
      println(count([(5, Option::None)]));
    }
    "#,
    "rice 41 cat 32 tea 33 outer 0\n1\n2\n3\n6 4\nOption::Some(14)\nOption::None\n",
  );
}

#[test]
fn parameter_types_flow_through_branches_named_calls_and_generic_results() {
  expect(
    r#"
    struct Row { name: str, n: int }
    fn use_two<T, U, V>(first: T, f: (T, U) => V, second: U) -> V { f(first, second) }
    fn main() {
      let flags = [true, false];
      let rows = [Row { name: "a", n: 1n }, Row { name: "b", n: 4n }];
      let offset = rows.map(if flags[0] {
        (Row { n, .. }) => n + 5
      } else {
        (Row { n: id, .. }) => id + 1
      });
      let sums: [int] = [].map(if false {
        ((x, y)) => x + y
      } else {
        ((x, y): (int, int)) => x - y
      });
      let run = use_two((2, 5), ((x, y), Row { n, .. }: Row) => (x + y) * n, rows[1]);
      let found = rows.enumerate().find_first(((i, Row { n, .. })) => i + n == 5);
      let lists = [[], rows.zip(offset).map(((Row { name, .. }, n)) => (name, n))];
      let counts = {"red": 3, "pink": 4};
      let tags = counts.items() |> sorted_by(((_, n)) => n) |> map(((s, i)) => f"{s}={i}");
      println(offset, sums, run, found);
      println(lists, tags);
    }
    "#,
    concat!(
      "[6, 9] [] 28 Option::Some((1, Row { name: \"b\", n: 4 }))\n",
      "[[], [(\"a\", 6), (\"b\", 9)]] [\"red=3\", \"pink=4\"]\n",
    ),
  );
}

#[test]
fn unit_singletons_list_rests_and_discarded_parameters_keep_their_arity() {
  expect(
    r#"
    fn main() {
      let rows = [("a", [1, 2]), ("b", [3])];
      let values = rows.map(((key, [..xs])) => (key, xs.sum()));
      let size = [(), ()].map((()) => 7).sum();
      let solo = zip([2, 3]).map(((x,)) => x * x);
      let empty = zip().map((()) => 0);
      println(values, size, solo, empty);
      let f = ((_, x): (str, int), (_, y): (str, int), _: str) => x + y;
      println(f(("hi", 10), ("yo", 11), "unused"));

      let counts = {"a": 1, "b": 2};
      let ordered = [[], counts.items().map(((k, v)) => (v, k))];
      let labelled = [[], counts.keys().enumerate(3).map(((n, k)) => (n, k))];
      let zipped = [[], zip(counts.values(), "xy").map(((n, k)) => (n, k))];
      let words = [].zip([]).map(((s, i): (str, i32)) => s * i);
      println(ordered, labelled, zipped, words);
    }
    "#,
    concat!(
      "[(\"a\", 3), (\"b\", 3)] 14 [4, 9] []\n",
      "21\n",
      "[[], [(1, \"a\"), (2, \"b\")]] [[], [(3, \"a\"), (4, \"b\")]] [[], [(1, \"x\"), (2, \"y\")]] []\n",
    ),
  );
}

#[test]
fn wide_patterned_lambdas_keep_arguments_on_both_sides_of_the_host_limit() {
  for count in [999, 1000, 1050] {
    let mut params = vec![];
    let mut args = vec![];
    for i in 0..count {
      params.push(format!("(_, x{i}): (i32, i32)"));
      args.push(format!("(-1, {i})"));
    }
    let code = format!(
      "fn main() {{
        let offset = 7;
        let f = ({}) => x0 + x500 + x{} + offset;
        println(f({}));
      }}",
      params.join(", "),
      count - 1,
      args.join(", ")
    );
    expect(&code, &format!("{}\n", count + 506));
  }
}
