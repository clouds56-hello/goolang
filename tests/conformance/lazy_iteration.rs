use super::expect;

#[test]
fn lazy_iteration_guide() {
  super::expect_guide(include_str!("../../rfcs/0156-lazy-iteration.md"));
  super::expect_guide(
    include_str!("../../docs/standard_library.md")
      .split_once("## Lazy cursors")
      .unwrap()
      .1,
  );
  expect(
    include_str!("../../examples/token_budget.goo"),
    "[3, 4, 4] padded tokens 12\n[6, 3] padded tokens 12\n[8] padded tokens 8\n[2] padded tokens 2\n",
  );
}

#[test]
fn each_step_runs_only_when_the_loop_demands_an_item() {
  expect(
    r#"
    struct Source { end: i32 }
    struct Cursor { i: i32, end: i32 }
    fn source(end: i32) -> Source { print("s"); Source { end } }
    impl Source {
      #[protocol(iter)]
      fn start(self) -> Cursor { print("i"); Cursor { i: 0, end: self.end } }
    }
    impl Cursor {
      #[protocol(next)]
      fn advance(self) -> Option<(i32, Self)> {
        print("n");
        if self.i == self.end { return Option::None; }
        assert(self.i < 4);
        Option::Some((self.i, Self { i: self.i + 1, ..self }))
      }
    }
    fn first() -> Option<i32> {
      for x in source(10) {
        if x == 0 { continue; }
        let value: Option<i32> = Option::None;
        return Option::Some(x + value?);
      }
      Option::Some(0)
    }
    fn main() {
      for x in source(10) {
        if x == 1 { continue; }
        print(x);
        if x == 3 { break; }
      }
      println();
      println([x for x in source(0)]);
      println(first());
      'outer: for n in source(3) {
        for x in source(10) {
          if x == n { continue 'outer; }
          print(x);
        }
      }
      println();
    }
    "#,
    "sin0nn2n3\nsin[]\nsinnOption::None\nsinsinnsin0nnsin0n1nn\n",
  );
}

#[test]
fn cursor_visibility_priority_and_single_adapter_call() {
  expect(
    r#"
    enum Counter { At(i32) }
    impl Counter {
      #[protocol(next)]
      fn advance(self) -> Option<(i32, Self)> {
        let Counter::At(i) = self;
        if i == 0 { return Option::None; }
        Option::Some((i, Counter::At(i - 1)))
      }
    }
    struct Box { n: i32 }
    impl Box {
      #[protocol(next)]
      fn advance(self) -> Option<(i32, Self)> { Option::None }
      fn iter(self) -> Counter { Counter::At(self.n) }
    }
    fn collect<S>(s: S, iter: (S) => Counter) -> [i32] { [x for x in s] }
    fn main() {
      let next = 0;
      let iter = (n: Counter) => [99];
      let mut c = Counter::At(2);
      let start = c;
      for x in c {
        c = Counter::At(8);
        print(x);
      }
      println(next, c, start.next() == Counter::advance(start));
      println([x for x in Box { n: 2 }], collect(3, n => Counter::At(n)));
      println([x for x in start], iter(start));
    }
    "#,
    "210 Counter::At(8) true\n[2, 1] [3, 2, 1]\n[2, 1] [99]\n",
  );
}

#[test]
fn an_adapter_returning_its_own_cursor_does_not_reenter_iter() {
  expect(
    r#"
    struct State { i: i32 }
    impl State {
      #[protocol(iter)]
      fn start(self) -> Self { print("start"); self }
      #[protocol(next)]
      fn next(self) -> Option<(i32, Self)> {
        if self.i == 2 { return Option::None; }
        Option::Some((self.i, Self { i: self.i + 1 }))
      }
    }
    fn main() { println([n for n in State { i: 0 }]); }
    "#,
    "start[0, 1]\n",
  );
  for output in super::run(
    r#"
    use std::iter::unfold;
    fn main() {
      let stream = unfold(0, n => Option::Some((n, n + 1)));
      stream.take(-1);
    }
    "#,
  ) {
    assert!(!output.status.success());
  }
}

#[test]
fn nested_guards_generic_pattern_captures_and_inference() {
  expect(
    r#"
    struct Seq<T> { data: [T], i: i32 }
    impl<T> Seq<T> {
      #[protocol(next)]
      fn pull(self) -> Option<((i32, T), Self)> {
        let x = self.data.get(self.i)?;
        Option::Some(((self.i, x), Self { i: self.i + 1, ..self }))
      }
    }
    fn rows<T>(data: [T]) -> Seq<T> { print("r"); Seq { data, i: 0 } }
    fn append_all<T>(x: [T], y: [T]) -> [T] { x + y }
    fn main() {
      let captures = [() => (i, x, y) for (i, x) in rows(["a", "b", "c"]) if i != 1
        for (_, y) in rows([x, x + "!"]) if y != "c"];
      println(captures.map(f => f()));
      println(append_all([], [x for (_, x) in rows(["yes"])]));
      println({i: x for (i, x) in rows([4, 5])});
      println({x for (_, x) in rows([1, 2, 1])});
    }
    "#,
    "rrr[(0, \"a\", \"a\"), (0, \"a\", \"a!\"), (2, \"c\", \"c!\")]\nr[\"yes\"]\nr{0: 4, 1: 5}\nr{1, 2}\n",
  );
}
