use super::expect;

#[test]
fn protocol_guide() {
  super::expect_guide(include_str!("../../rfcs/0151-protocol-methods.md"));
}

#[test]
fn receiver_aliases_share_visibility_precedence_and_type_arguments() {
  expect(
    r#"
    fn main() {
      let scores = Series { data: [4, 6] };
      let count = scores.len;
      let len = (x: Series<i32>) => false;
      println(len(scores), scores.len(), count(), Series::size(scores));
      let iter = (x: Series<i32>) => [0];
      let enter = 0;
      with rows = scores {
        println([x + 1 for x in rows], rows.iter());
      }
      let fallback = iter;
      println(enter, fallback(scores));
    }
    fn exit(x: Series<i32>) { print("wrong"); }
    impl<T> Series<T> {
      #[protocol(len)]
      fn size(self) -> i32 { self.data.len() }
      #[protocol(iter)]
      fn values(self) -> [T] { self.data }
      #[protocol(enter)]
      fn open(self) -> Self { self }
      #[protocol(exit)]
      fn close(self, n: i32 = self.size()) { println("done", n); }
    }
    struct Series<T> { data: [T] }
    "#,
    "2 2 2 2\n[5, 7] [4, 6]\ndone 2\n0 [0]\n",
  );
}

#[test]
fn using_callbacks_in_default_expressions_follow_both_method_names() {
  expect(
    r#"
    enum Stage { Start }
    impl Stage {
      #[protocol(len)]
      fn size(self, using measure: (i32) => i32) -> i32 { measure(3) }
      #[protocol(enter)]
      fn begin(self) -> i32 { 2 }
      #[protocol(exit)]
      fn finish(self, using record: (str) => ()) { record("end"); }
      #[protocol(str)]
      fn str(self) -> str { "start" }
    }
    fn report(s: Stage, measure: (i32) => i32, record: (str) => (),
      count: i32 = len(s), again: i32 = s.size(),
      value: i32 = { let mut v = 0; with n = s { v = n; } v }
    ) { println(str(s), count, again, value); }
    fn main() {
      report(Stage::Start, x => x + 10, label => println(label));
    }
    "#,
    "end\nstart 13 13 2\n",
  );
}

#[test]
fn operator_protocol_guide() {
  super::expect_guide(include_str!("../../rfcs/0154-operator-protocols.md"));
}

#[test]
fn operators_specialize_generic_receivers_and_type_the_second_operand() {
  expect(
    r#"
    struct Page<T> { items: [T] }
    impl<T> Page<T> {
      #[protocol(add)]
      fn append(self, extra: [T]) -> Self { Self { items: self.items + extra } }
      #[protocol(getitem)]
      fn read(self, i: i32) -> T { self.items[i] }
      #[protocol(len)]
      fn size(self) -> i32 { self.items.len() }
    }
    type Numbers = Page<int>;
    enum Cell<T> { Full(T) }
    impl<T> Cell<T> {
      #[protocol(getitem)]
      fn map(self, f: (T) => T) -> T {
        match self { Self::Full(value) => f(value) }
      }
      #[protocol(add)]
      fn replace(self, other: T) -> T { other }
    }
    fn last<T>(p: Page<T>, extra: [T]) -> T {
      let extended = p + extra;
      extended[extended.len() - 1]
    }
    fn main() {
      let p: Numbers = Page { items: [1, 2] };
      let extra = p + [3] + [];
      println(len(p + [4]), (p + [4, 5]).len(), extra[2]);
      println(extra.getitem(0), extra.read(1), add(p, [8])[2]);
      println(last(p, [9]), [p + [], p + [7]].map(row => row[0]));
      let cell = Cell::Full(4);
      println(cell[x => x + 3], cell + 9, (Cell::Full(p) + extra)[2]);
    }
    "#,
    "3 4 3\n1 2 8\n9 [1, 1]\n7 9 3\n",
  );
}

#[test]
fn operator_receivers_are_saved_once_before_arguments_and_updates() {
  expect(
    r#"
    struct Score { value: i32 }
    fn first() -> Score { print("a"); Score { value: 4 } }
    fn second() -> i32 { print("b"); 9 }
    impl Score {
      #[protocol(add)]
      fn offset(self, n: i32) -> Self { print("+"); Self { value: self.value + n } }
      #[protocol(getitem)]
      fn at(self, n: i32) -> i32 { print("i"); self.value * n }
      #[protocol(eq)]
      fn same(self, other: Self) -> bool { print("="); self.value == other.value }
    }
    fn main() {
      println((first() + second())[second()]);
      println(first() != first());
      let mut score = first();
      score += { score = Score { value: -1 }; second() };
      println(score.value);
      let mut xs = [score];
      xs[0] += 1;
      println(xs[0].value);
    }
    "#,
    "ab+bi117\naa=false\nab+13\n+14\n",
  );
}

#[test]
fn equality_reaches_nested_data_and_stops_before_later_elements() {
  expect(
    r#"
    struct Job { id: i32, run: () => i32 }
    impl Job {
      #[protocol(eq)]
      fn same_id(self, other: Self) -> bool { print(self.id); self.id == other.id }
    }
    struct Queue { next: Job }
    type Maybe = Job | bool;
    fn main() {
      let a = Job { id: 1, run: () => 2 };
      let b = Job { id: 1, run: () => 3 };
      let c = Job { id: 2, run: () => 3 };
      println(a == b, a != b);
      println([c, a] == [b, b], [a] != []);
      println(b in [c, a], [a, c, b].count(a));
      println(Queue { next: a } == Queue { next: b });
      println(Option::Some(a) == Option::Some(b), (a, 3) == (b, 3));
      println({"q": a} == {"q": b});
      let value: Maybe = a;
      println(value == b, value == false);
      println(a.eq(b), eq(a, c), a.same_id(b));
    }
    "#,
    concat!(
      "11true false\n2false true\n21121true 2\n",
      "1true\n11true true\n1true\n1true false\n111true false true\n"
    ),
  );
}

#[test]
fn unannotated_method_names_leave_the_operators_alone() {
  expect(
    r#"
    struct Entry { n: i32 }
    impl Entry { fn eq(self, other: Self) -> bool { false } }
    fn main() {
      let a = Entry { n: 3 };
      println(a == a, a.eq(a), a != a);
    }
    "#,
    "true false false\n",
  );
}

#[test]
fn overloaded_calls_can_supply_operators_with_collection_results() {
  expect(
    r#"
    struct Head { value: i32 }
    impl Head {
      #[protocol(add)]
      fn pair(self, tail: (i32, i32)) -> (i32, i32, i32) {
        (self.value, tail.0, tail.1)
      }
      #[protocol(getitem)]
      fn seq(self, n: int) -> [int] { [n, int(self.value)] }
    }
    multi fn make(n: i32) -> Head { Head { value: n } }
    multi fn make(n: bool) -> Head { Head { value: 0 } }
    fn pick(head: Head) -> (i32, i32, i32) { head + (7, 1) }
    fn read() -> (i32, i32, i32) { make(2) + (7, 1) }
    fn main() {
      println(pick(make(true)));
      println(read());
      println(make(2)[3].len());
    }
    "#,
    "(0, 7, 1)\n(2, 7, 1)\n2\n",
  );
}

#[test]
fn right_hand_lists_cannot_preempt_receiver_methods_after_an_overload() {
  expect(
    r#"
    struct Page { n: i32 }
    impl Page {
      #[protocol(len)]
      fn width(self) -> i32 { self.n }
      #[protocol(add)]
      fn push(self, tail: [i32]) -> Self { Self { n: self.n + tail.len() } }
      #[protocol(getitem)]
      fn lookup(self, pos: str) -> str { pos }
    }
    multi fn make(n: i32) -> Page { Page { n } }
    multi fn make(n: bool) -> Page { Page { n: 0 } }
    multi fn tail(n: i32) -> [i32] { print("t"); [n] }
    multi fn tail(n: bool) -> [i32] { [1] }
    fn main() {
      println((make(3) + [1]).len());
      println((make(3) + [1] + tail(3)).len());
      println((make(3) + tail(3))["right"]);
      println((Page { n: 2 } + [1] + tail(3)).len());
      println(({ Page { n: 5 } + [] } + tail(4)).len());
    }
    "#,
    "4\nt5\ntright\nt4\nt6\n",
  );
}

#[test]
fn stored_values_computed_properties_and_operator_results_work_in_all_backends() {
  expect(
    r#"
struct Grid<T> { cells: [T], width: i32 }
impl<T> Grid<T> {
  #[property]
  fn height(self) -> i32 { self.cells.len() / self.width }
  #[property]
  fn shape(self) -> (i32, i32) { (self.height, self.width) }
  #[protocol(getitem)]
  fn at(self, index: (i32, i32)) -> T {
    self.cells[index.0 * self.width + index.1]
  }
  #[protocol(setitem)]
  fn write(self, index: (i32, i32), value: T) {
    println(index);
  }
  #[protocol(gt)]
  fn greater(self, n: i32) -> (i32, bool) { (self.height, self.height > n) }
  #[protocol(le)]
  fn smaller(self, n: i32) -> bool { self.height <= n }
  #[protocol(mul)]
  fn area(self, by: i32) -> i32 { self.width * by }
  #[protocol(sub)]
  fn subtract(self, by: i32) -> i32 { self.width - by }
  #[protocol(div)]
  fn divide(self, by: i32) -> i32 { self.width / by }
}
fn mark(n: i32) -> i32 { print(n); n }
fn main() {
  let g = Grid { cells: [1, 2, 3, 4], width: 2 };
  println(g.shape, g[1, 0], (g > 1).1, g <= 1, g * 3, g - 1, g / 2);
  g[mark(0), mark(1)] = mark(7);
}
"#,
    "(2, 2) 3 true false 6 1 1\n017(0, 1)\n",
  );
}

#[test]
fn distinct_list_literal_shapes_select_one_compatible_union_member() {
  expect(
    r#"
type Number = i32 | float;
type Input = [i32] | [float] | [[i32]] | [Number] | [[Number]];
fn feed(x: Input) { println(x); }
fn main() {
  feed([1, -2.5]);
  feed([[1], [2.0]]);
  feed([1, 2]);
  let values = [3.5, 2.5];
  feed(values);
}
"#,
    "[1, -2.5]\n[[1], [2.0]]\n[1, 2]\n[3.5, 2.5]\n",
  );
}

#[test]
fn numeric_conversions_call_the_declared_receiver_once() {
  expect(
    r#"
enum Amount { Units(i32) }
impl Amount {
  #[protocol(i32)]
  fn units(self) -> i32 { match self { Self::Units(n) => n } }
  #[protocol(int)]
  fn whole(self) -> int { int(self.units()) }
  #[protocol(float)]
  fn decimal(self) -> float { float(i32(self)) / 2.0 }
}
fn sample() -> Amount { print("x"); Amount::Units(3) }
fn main() {
  let a = sample().as::<float>();
  let b = sample();
  println(a, int(b), i32(b), float(b));
}
"#,
    "xx1.5 3 3 1.5\n",
  );
}

#[test]
fn every_binary_protocol_can_return_a_method_receiver() {
  expect(
    r#"
struct Row { x: i32 }
struct Stats { n: i32 }
impl Row {
  #[protocol(mul)]
  fn scale(self, factor: i32) -> Stats { Stats { n: self.x * factor } }
  #[protocol(sub)]
  fn drop(self, offset: i32) -> Stats { Stats { n: self.x - offset } }
  #[protocol(div)]
  fn split(self, count: i32) -> Stats { Stats { n: self.x / count } }
  #[protocol(gt)]
  fn test(self, min: i32) -> Stats { Stats { n: if self.x > min { 1 } else { 0 } } }
}
impl Stats {
  multi fn sum(self) -> i32 { self.n }
  multi fn sum(self, axis: i32) -> i32 { self.n + axis }
  fn show(self) -> i32 { self.n }
}
fn show(value: Stats) -> i32 { 0 }
multi fn row(n: i32) -> Row { print("r"); Row { x: n } }
multi fn row(n: bool) -> Row { Row { x: 0 } }
fn main() {
  let a = Row { x: 6 };
  println((a * 2).sum(axis: 1), (a - 2).sum(), (a / 2).show(), (a > 5).sum());
  println((row(2) * 4).sum());
}
"#,
    "13 4 3 1\nr8\n",
  );
}
