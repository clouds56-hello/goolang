use super::expect;

#[test]
fn user_defined_loop_sources_guide() {
  super::expect_guide(include_str!("../../rfcs/0131-loop-sources.md"));
}

#[test]
fn outer_guards_determine_how_often_the_inner_source_runs() {
  expect(
    r#"
    struct Run { n: i32 }
    impl Run {
      fn iter(self) -> range { print("i"); range(self.n) }
    }
    fn source(n: i32) -> Run { print("s"); Run { n } }
    fn main() {
      for x in source(3) { print(x); }
      println([x for x in source(0)]);
      println([(n, x) for n in source(4) if n % 2 == 1 for x in source(n)]);
    }
    "#,
    "si012si[]\nsisisi[(1, 0), (3, 0), (3, 1), (3, 2)]\n",
  );
}

#[test]
fn failure_and_labeled_continue_respect_loop_entry() {
  expect(
    r#"
    struct Run { n: i32 }
    impl Run {
      fn iter(self) -> range { print("i"); range(self.n) }
    }
    fn source(n: i32) -> Run { print("s"); Run { n } }
    fn source_or_none(ok: bool) -> Option<Run> {
      if ok { Option::Some(source(3)) } else { Option::None }
    }
    fn visit(ok: bool) -> Option<i32> {
      'outer: for n in source(3) {
        for x in source_or_none(ok)? {
          if x == n { continue 'outer; }
          if n == 2 { return Option::Some(x); }
        }
      }
      Option::Some(-1)
    }
    fn main() {
      println(visit(false));
      println(visit(true));
    }
    "#,
    "siOption::None\nsisisisiOption::Some(0)\n",
  );
}

#[test]
fn static_source_types_determine_receiver_priority_in_generic_bodies() {
  expect(
    r#"
    struct Envelope<T> { data: [T] }
    impl<T> Envelope<T> {
      fn iter(self) -> [T] { self.data }
    }

    fn collect<S, T>(source: S, iter: (S) => [T]) -> [T] {
      [item for item in source]
    }

    fn preview<T>(s: Envelope<T>, iter: (Envelope<T>) => [T]) -> [T] {
      [x for x in s]
    }

    fn main() {
      let source = Envelope { data: [1, 2] };
      let reverse = (batch: Envelope<i32>) => batch.data.reversed();
      println(collect(source, reverse), preview(source, reverse));
      println([[], [x for x in source]]);
    }
    "#,
    "[2, 1] [1, 2]\n[[], [1, 2]]\n",
  );
}

#[test]
fn aliases_patterns_and_captures_share_the_same_iteration() {
  expect(
    r#"
    type Schedule = Shows<(i32, i32)>;
    struct Shows<T> { times: [T] }

    impl<T> Shows<T> {
      fn iter(self, n: i32 = self.times.len()) -> [T] { self.times.take(n) }
    }

    fn main() {
      let slots = Schedule { times: [(3, 5), (6, 7)] };
      println([end - start for (start, end) in slots]);
      let fs: [(i32) => i32] = [n => n + start for (start, _) in slots];
      println(fs[0](1), fs[1](2));
    }
    "#,
    "[2, 1]\n4 8\n",
  );
}

#[test]
fn an_enum_can_choose_its_contents_by_pattern_matching() {
  expect(
    r#"
    enum Items<T> { None, Some([T]) }
    impl<T> Items<T> {
      fn iter(self) -> [T] {
        match self { Items::Some(xs) => xs, Items::None => [] }
      }
    }
    fn main() {
      let batch = Items::Some([3, 5]);
      println([n + 2 for n in batch]);
    }
    "#,
    "[5, 7]\n",
  );
}

#[test]
fn a_mutable_callback_is_read_after_the_source_and_captured_by_value() {
  expect(
    r#"
    struct Job { iter: () => [i32] }

    fn main() {
      let job = Job { iter: () => [2, 4] };
      println([x for x in job]);
      let mut iter = (j: Job) => [0];
      for x in { iter = _ => [5]; job } { println(x); }
      let saved = () => [x for x in job];
      iter = _ => [7];
      println(saved(), [x for x in job]);
    }
    "#,
    "[2, 4]\n5\n[5] [7]\n",
  );
}

#[test]
fn implicit_callbacks_can_be_earlier_parameters_in_a_default() {
  expect(
    r#"
    struct Batch { n: i32 }
    fn values(batch: Batch, iter: (Batch) => [i32], a: [i32] = [x for x in batch]) -> [i32] { a }
    fn values2(batch: Batch, iter: (Batch) => [i32], n: i32 = {
      let mut total = 0;
      for x in batch { total += x; }
      total
    }) -> i32 { n }
    fn main() {
      let batch = Batch { n: 4 };
      println(values(batch, b => [b.n, b.n+1]), values2(batch, b => [b.n, b.n+2]));
    }
    "#,
    "[4, 5] 10\n",
  );
}

#[test]
fn tuple_items_reach_mutable_bindings_and_keyed_comprehensions() {
  expect(
    r#"
    struct Batch { n: i32 }
    impl Batch { fn iter(self) -> (i32, i32) { (self.n, self.n + 1) } }
    fn main() {
      let batch = Batch { n: 4 };
      println({x for x in batch}, {x: x * x for x in batch});
      let mut sum = 0;
      for mut x in batch { x += 1; sum += x; }
      println(sum);
    }
    "#,
    "{4, 5} {4: 16, 5: 25}\n11\n",
  );
}

#[test]
fn ordinary_sequences_never_consult_a_binding_named_iter() {
  expect(
    r#"
    fn iter<T>(data: T) -> [T] { print("wrong"); [data] }
    fn main() {
      let iter = false;
      println([x for x in [2, 3]], [c for c in "é🌍"], [y for y in (1, 2)]);
      println([x for x in b"go"], [n for n in 1..4], [x for x in zip([1],[2])]);
    }
    "#,
    "[2, 3] [\"é\", \"🌍\"] [1, 2]\n[103, 111] [1, 2, 3] [(1, 2)]\n",
  );
}

#[test]
fn overloaded_functions_supply_distinct_types_of_sequences() {
  expect(
    r#"
    struct Packet<T> { data: T }
    multi fn iter(p: Packet<i32>) -> range { range(p.data) }
    multi fn iter(p: Packet<str>) -> str { p.data }
    fn main() {
      let numbers = Packet { data: 3 };
      let chars = Packet { data: "ë🌍" };
      println([n for n in numbers], [c for c in chars]);
    }
    "#,
    "[0, 1, 2] [\"ë\", \"🌍\"]\n",
  );
}

#[test]
fn methods_can_expose_ordered_keys_octets_and_unicode_scalars() {
  expect(
    r#"
    struct Sets {}
    struct Keys {}
    struct Binary {}
    struct Text {}
    impl Sets { fn iter(self) -> set<i32> { set([5, 1, 2]) } }
    impl Keys { fn iter(self) -> dict<str, i32> { {"z": 2, "a": 0} } }
    impl Binary { fn iter(self) -> memoryview { b"goo".memoryview() } }
    impl Text { fn iter(self) -> str { "a🌍é" } }
    fn main() {
      let set_in = Sets {};
      let dict_in = Keys {};
      let octets = Binary {};
      let text = Text {};
      println([x for x in set_in], [key for key in dict_in]);
      println([x for x in octets], [c for c in text]);
    }
    "#,
    "[1, 2, 5] [\"z\", \"a\"]\n[103, 111, 111] [\"a\", \"🌍\", \"e\", \"́\"]\n",
  );
}
