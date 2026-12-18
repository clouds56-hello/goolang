use super::expect;

#[test]
fn contextual_callbacks_guide() {
  super::expect_guide(include_str!("../../rfcs/0134-contextual-callbacks.md"));
}

#[test]
fn earlier_callbacks_reach_defaults_generic_calls_and_nested_closures() {
  expect(
    r#"
    fn invoke<T>(x: T, using score: (T) => i32) -> i32 { x.score() }
    fn outer<T>(x: T, using score: (T) => i32, y: i32 = invoke(x)) -> i32 {
      let f = () => invoke(x);
      y + f()
    }
    fn score(x: i32) -> i32 { 100 }
    fn main() {
      println(outer(5));
      let delta = 2;
      let score = (x: i32) => x + delta;
      let test = (x: i32) => x.outer();
      println(test(5));
      println(outer(5, score: x => 3 * x));
    }
    "#,
    "200\n14\n30\n",
  );
}

#[test]
fn a_receiver_method_wins_unless_the_callback_is_supplied() {
  expect(
    r#"
    struct Thing { n: i32 }
    impl Thing { fn score(self) -> i32 { self.n } }
    fn score(x: Thing) -> i32 { 0 }
    fn invoke<T>(x: T, using score: (T) => i32) -> i32 { score(x) }
    fn main() {
      let x = Thing { n: 6 };
      println(invoke(x), x.invoke(), x.invoke(score), invoke(x, score: _ => 7));
      let score = false;
      println(invoke(x));
    }
    "#,
    "6 6 0 7\n6\n",
  );
}

#[test]
fn generic_loops_accept_a_contextual_iterator() {
  expect(
    r#"
    struct Batch<T> { data: [T] }
    impl<T> Batch<T> { fn iter(self) -> [T] { self.data } }
    fn collect<S,T>(source: S, using iter: (S) => [T]) -> [T] { [x for x in source] }
    fn main() {
      let b = Batch { data: [1, 2, 3] };
      let a: [i32] = collect(b);
      println(a, b.collect::<Batch<i32>, i32>(), collect(b, iter: row => row.data.reversed()));
    }
    "#,
    "[1, 2, 3] [1, 2, 3] [3, 2, 1]\n",
  );
}

#[test]
fn prelude_references_accept_context_and_respect_local_shadowing() {
  expect(
    r#"
    fn size<T>(xs: [T], using len: ([T]) => i32) -> i32 { xs.len() }
    fn display<T>(x: T, using str: (T) => str) -> str { str(x) }
    fn main() {
      println(size([1, 2]), display(4));
      let len = (xs: [i32]) => 10;
      println([1].size(), size::<i32>([], xs => 6));
    }
    "#,
    "2 4\n10 6\n",
  );
}

#[test]
fn aliases_project_callback_types_and_saved_methods_take_all_inputs() {
  expect(
    r#"
    struct Box<T> { value: T }
    type IntBox = Box<i32>;
    type Op<T> = (T) => T;
    impl<T> Box<T> {
      fn apply(self, using transform: Op<T>) -> T { transform(self.value) }
      fn compute(value: T, using transform: Op<T>) -> T { value.transform() }
    }
    fn transform(v: i32) -> i32 { v + 7 }
    fn main() {
      let box = IntBox { value: 5 };
      println(box.apply(), IntBox::compute(6), IntBox::apply(box));
      let f = IntBox::apply;
      println(f(box, v => v - 1));
    }
    "#,
    "12 13 12\n4\n",
  );
}

#[test]
fn omitted_slots_follow_all_written_arguments_in_declaration_order() {
  expect(
    r#"
    fn perform<T>(
      x: T, delta: i32 = 1, using cost: (T, i32) => i32,
      using extra: () => i32, sum: i32 = cost(x, delta) + extra()
    ) -> i32 { sum }
    fn cost(s: str, n: i32) -> i32 { print("c"); s.len() * n }
    fn extra() -> i32 { print("e"); 2 }
    fn arg(n: i32) -> i32 { print(n); n }
    fn main() {
      println(perform("go"));
      println(perform("go", extra: () => 5, delta: arg(3)));
      println(perform(sum: arg(8), x: "ok", delta: arg(2)));
    }
    "#,
    "ce4\n3c11\n828\n",
  );
}

#[test]
fn select_the_enclosing_signature_before_choosing_the_callback() {
  expect(
    r#"
    multi fn invoke<T>(x: T, using score: (T) => i32) -> i32 { score(x) }
    multi fn invoke(x: i32) -> i32 { x * 3 }
    multi fn score<T>(x: T) -> i32 { 1 }
    multi fn score(x: str) -> i32 { x.len() }
    fn main() {
      println(invoke(5), invoke("goo"), invoke(true), invoke(5, score: x => x));
    }
    "#,
    "15 3 1 5\n",
  );
}

#[test]
fn using_can_still_be_an_ordinary_function_local_or_parameter() {
  expect(
    r#"
    fn using(using: i32) -> i32 { using + 1 }
    fn apply(n: i32, using using: (i32) => i32) -> i32 { using(n) }
    fn main() {
      println(1.using(), using(2), apply(3));
      let using = (x: i32) => x + 4;
      println(apply(4));
    }
    "#,
    "2 3 4\n8\n",
  );
}

#[test]
fn mutable_lookup_happens_after_written_arguments_and_captures_use_a_snapshot() {
  expect(
    r#"
    fn score_first(x: i32, using score: (i32) => i32) -> i32 { score(x) }
    fn main() {
      let mut score = (n: i32) => n;
      let captured = () => 3.score_first();
      println(score_first({ score = n => 2 * n; 4 }));
      println(captured(), 3.score_first());
      println(score_first(score: score, x: { score = n => n * 4; 2 }), 3.score_first());
    }
    "#,
    "8\n3 6\n4 12\n",
  );
}

#[test]
fn an_implicit_iterator_can_read_a_callback_in_a_default() {
  expect(
    r#"
    struct Batch { n: i32 }
    impl Batch {
      fn iter(self, using take: (i32) => range) -> range { take(self.n) }
    }
    fn summary(b: Batch, take: (i32) => range, a: [i32] = [x for x in b]) -> [i32] { a }
    fn main() {
      println(summary(Batch { n: 3 }, n => n..n + 3));
      let take = (n: i32) => 0..n;
      println([x for x in Batch { n: 3 }]);
    }
    "#,
    "[3, 4, 5]\n[0, 1, 2]\n",
  );
}

#[test]
fn a_pattern_binding_can_supply_method_and_associated_calls_in_defaults() {
  expect(
    r#"
    struct Ledger { delta: i32 }
    impl Ledger {
      fn add<T>(self, x: T, using cost: (T) => i32) -> i32 { self.delta + x.cost() }
      fn show<T>(x: T, using cost: (T) => i32) -> i32 { cost(x) }
    }
    fn count(
      input @ (n, cost): (i32, (i32) => i32), l: Ledger,
      a: i32 = l.add(n), b: i32 = Ledger::show(n), c: i32 = add(l, n)
    ) -> i32 {
      a + b + c
    }
    fn main() {
      let times = (n: i32) => n * 3;
      println(count((4, times), Ledger { delta: 2 }));
    }
    "#,
    "40\n",
  );
}

#[test]
fn static_types_in_the_body_control_uniform_calls() {
  expect(
    r#"
    fn apply<T>(x: T, using cost: (T) => i32) -> i32 { cost(x) }
    struct Order { amount: i32 }
    impl Order { fn cost(self) -> i32 { self.amount } }
    fn via(x: Order, using cost: (Order) => i32) -> (i32, i32) {
      (cost(x), apply(x, cost))
    }
    fn main() {
      let x = Order { amount: 42 };
      println(via(x, cost: item => item.amount + 1));
    }
    "#,
    "(42, 43)\n",
  );
}

#[test]
fn propagation_can_exit_before_any_callback_invocation() {
  expect(
    r#"
    fn invoke(x: i32, using score: (i32) => i32) -> i32 { x.score() }
    fn test(opt: Option<i32>, using score: (i32) => i32) -> Option<i32> {
      Option::Some(invoke(opt?))
    }
    fn main() {
      let score = (x: i32) => { print("called"); x * 2 };
      println(test(Option::None));
      println(test(Option::Some(7)));
    }
    "#,
    "Option::None\ncalledOption::Some(14)\n",
  );
}

#[test]
fn a_record_named_using_still_introduces_an_ordinary_pattern() {
  expect(
    r#"
    struct using { n: i32 }
    fn field(using { n }: using) -> i32 { n }
    fn main() {
      println(field(using { n: 11 }));
    }
    "#,
    "11\n",
  );
}

#[test]
fn tail_calls_forward_the_selected_callback() {
  expect(
    r#"
    struct Line { n: i32 }
    impl Line { fn cost(self) -> i32 { self.n } }
    fn subtotal<T>(
      xs: [T], i: i32 = 0, acc: i32 = 0, using cost: (T) => i32
    ) -> i32 {
      if i == xs.len() { return acc; }
      subtotal(xs, i + 1, acc + xs[i].cost())
    }
    fn main() {
      let items = [Line { n: 3 }, Line { n: 4 }];
      println(subtotal(items), subtotal(items, cost: x => x.n * 10));
      let cost = (x: i32) => x;
      println(subtotal([1 for n in 0..100000]));
    }
    "#,
    "7 70\n100000\n",
  );
}
