use super::expect;

#[test]
fn receiver_methods_guide() {
  super::expect_guide(include_str!("../../rfcs/0057-receiver-methods.md"));
}

#[test]
fn method_calls_infer_callback_inputs_results_and_later_context() {
  expect(
    r#"
    struct Boxed<T> { value: T }
    type Buffer = Boxed<bytearray>;
    type Pair<T> = Boxed<(T, T)>;

    impl<A> Boxed<A> {
      fn new(value: A) -> Self { Self { value } }
      fn map<B>(self, f: (A) => B) -> Boxed<B> {
        Boxed::new(f(self.value))
      }
      fn copy(self, value: A = self.value) -> Self { Self { value, ..self } }
      fn extract(self) -> A { self.value }
      fn read(self) -> () => A { () => self.value }
    }

    fn call<X, Y>(b: Boxed<X>, f: (X) => Y) -> Y {
      b.map(f).extract()
    }
    fn main() {
      let b = Boxed::new(4);
      let read = b.map(n => n + 3).read();
      let c = b.map::<str>(n => f"value {n}");
      let d = c.copy(value: "new");
      let get = Boxed::<str>::extract;
      println(read(), get(c), d.extract(), b.copy().extract());
      println(Boxed::map(b, n => 2 * n), map(b, f: n => n + 4));
      let p = Pair::new((2, 3));
      println(p.map(((x, y)) => x * y), call(p, t => t.0 + t.1));
      println(Buffer::new(b"goo").copy(value: b"hi").extract());
      let list = [[], b.map(n => [n]).extract()];
      let typed: Boxed<[i32]> = b.map(n => []);
      let named = [[], b.map(f: n => [n + 1]).extract()];
      println(list, typed, named);
      println([3, 4].map(n => n + 1), Option::Some(5).map(n => 2 * n));
    }
    "#,
    concat!(
      "7 value 4 new 4\n",
      "Boxed { value: 8 } Boxed { value: 8 }\n",
      "Boxed { value: 6 } 5\n",
      "bytearray(b'hi')\n",
      "[[], [4]] Boxed { value: [] } [[], [5]]\n",
      "[4, 5] Option::Some(10)\n",
    ),
  );
}

#[test]
fn receivers_run_once_before_named_arguments_and_defaults() {
  expect(
    r#"
    fn main() {
      let p = make(1).compute(b: note(3), a: note(2));
      println(p);
      println(make(4).compute(note(6)));
      let w = Word { x: 2, twice: n => n * 2 };
      let twice = w.twice;
      println(w.len(), w.sum(3), w.first().x, w.max(4), w.sorted(), w.zip(5));
      println(w.reversed(), w.enumerate(), w.upper(), w.twice(10), twice(10));
      println(w.pick(3), w.pick("abc"), w.pick::<bool>(false));
      println(w.score(), score(w), Word::score(w), main::score(w));
    }
    fn note(n: i32) -> i32 { print(n); n }
    fn make(n: i32) -> Word {
      print(n);
      Word { x: n, twice: n => n * 2 }
    }
    fn score(w: Word) -> i32 { w.x * 10 }
    struct Word { x: i32, twice: (i32) => i32 }
    impl Word {
      fn compute(self, a: i32, b: i32 = note(a + 1), c: i32 = note(b + self.x)) -> i32 {
        self.x + a + b + c
      }
      fn len(self) -> str { "size" }
      fn sum(self, n: i32) -> i32 { self.x + n }
      fn first(self) -> Self { self }
      fn max(self, n: i32) -> i32 { self.x + n }
      fn sorted(self) -> str { "sorted" }
      fn zip(self, n: i32) -> str { f"{self.x}:{n}" }
      fn reversed(self) -> str { "back" }
      fn enumerate(self) -> i32 { self.x }
      fn upper(self) -> str { "Up" }
      fn twice(self, n: i32) -> i32 { self.x + n }
      multi fn pick(self, n: i32) -> i32 { self.x + n }
      multi fn pick(self, s: str) -> i32 { self.x - s.len() }
      multi fn pick<T>(self, t: T) -> i32 { 0 }
      fn score(self) -> i32 { self.x }
    }
    "#,
    "132410\n4671128\nsize 5 2 6 sorted 2:5\nback 2 Up 12 20\n5 -1 0\n2 2 2 20\n",
  );
}

#[test]
fn user_methods_coexist_with_fields_and_collection_operations() {
  expect(
    r#"
    struct Number { value: i32 }
    struct Ops { len: () => str, map: (i32) => i32, apply: (i32) => i32 }

    impl Number {
      fn inc(self, step: i32 = 1) -> Self { Self { value: self.value + step } }
      fn store(self, v: bytearray) -> bytearray { v }
      fn apply<T>(self, f: (i32) => T) -> T { f(self.value) }
      fn len(self) -> str { str(self.value) }
      fn collect(self, n: i32, f: (i32) => str) -> [str] {
        [f(self.value + i) for i in range(n)]
      }
      fn list<T>(self, x: T) -> [T] { [x] }
      fn map(self, step: i32 = 1) -> i32 { self.value + step }
      fn plus(self, n: i32) -> i32 { self.value + n }
      fn via(self, x: i32) -> i32 { Self::plus(self, x) }
    }

    fn trace(n: i32) -> Number { print(n); Number { value: n } }
    fn main() {
      let n = Number { value: 1 };
      println(n.store(b"goo"), n.apply(str_value), n.collect(f: i => str(i), n: 3));
      let lines = [[], [n.len()]];
      println(lines, n.map(step: 9), n.inc().via(2));
      println(n.list::<int>(2), [].list::<str>(), [("abc", 2)].dict::<str, int>());
      println([1, 2].map(n => n + 1), [1].len(), range(3).list::<i32>());
      let ops = Ops { len: () => "field", map: x => 2 * x, apply: n => n + 7 };
      println(ops.len(), ops.map(4), ops.apply(3));
      let mut p = Number { value: 7 };
      let result = p.plus({ p = Number { value: 9 }; 4 });
      println(result, p.value);
      println(trace(2).inc(step: trace(3).value).value);
      let xs = [[], n.inc().inc().inc().apply(x => [x])];
      println(xs);
    }
    fn str_value(n: i32) -> str { str(n) }
    "#,
    concat!(
      "bytearray(b'goo') 1 [\"1\", \"2\", \"3\"]\n",
      "[[], [\"1\"]] 10 4\n",
      "[2] [] {\"abc\": 2}\n",
      "[2, 3] 1 [0, 1, 2]\n",
      "field 8 10\n",
      "11 9\n",
      "235\n",
      "[[], [4]]\n",
    ),
  );
}

#[test]
fn enum_methods_keep_value_semantics_and_tail_calls() {
  expect(
    r#"
    enum Count { Up(i32), Down(i32) }
    impl Count {
      fn total(self, n: i32) -> i32 {
        if n == 0 { return self.read(); }
        self.step().total(n - 1)
      }
      fn read(self) -> i32 {
        match self { Self::Up(v) | Self::Down(v) => v }
      }
    }
    impl Count {
      fn step(self) -> Self {
        match self { Self::Up(n) => Self::Down(n + 2), Self::Down(n) => Self::Up(n - 1) }
      }
    }
    fn main() {
      let a = Count::Up(5);
      println(a.read(), a.total(200000), a.total(200001), a.step().read(), a.read());
      let f = Count::read;
      println([a, a.step(), a.step().step()].map(f));
    }
    "#,
    "5 100005 100007 7 5\n[5, 7, 6]\n",
  );
}

#[test]
fn nested_direct_calls_and_generic_chains_stay_within_checker_limits() {
  let mut input = String::from("7");
  for _ in 0..58 {
    input = format!("keep(y: n => n + 1, x: {input})");
  }
  let chain = ".same()".repeat(27);
  expect(
    &format!(
      "
      struct Cell<T> {{ value: T }}
      impl<T> Cell<T> {{
        fn transform<U>(self, f: (T) => U) -> Cell<U> {{ Cell {{ value: f(self.value) }} }}
        fn same(self) -> Self {{ self }}
        fn output(self) -> [T] {{ [self.value] }}
      }}
      fn keep<T>(x: T, y: (T) => T) -> T {{ y(x) }}
      fn main() {{
        let x = {input};
        let cell = Cell {{ value: x }};
        let values = [[], cell{chain}.transform(n => n + 1).output()];
        println(values);
      }}
      "
    ),
    "[[], [66]]\n",
  );
}

#[test]
fn propagation_stops_before_arguments_and_named_callbacks_use_earlier_slots() {
  expect(
    r#"
    struct Item { n: i32 }
    type Count = i32 | None;

    impl Item {
      fn combine(self, other: i32, bonus: i32 = self.n) -> i32 {
        self.n + other + bonus
      }
      fn choose(self, count: Count) -> i32 {
        match count { None => self.n, n: i32 => self.n + n }
      }
      fn with<T>(self, value: T, f: (T) => i32) -> i32 {
        self.n + f(value)
      }
    }

    fn next(n: i32) -> Option<Item> {
      print(n);
      if n == 0 { Option::None } else { Option::Some(Item { n }) }
    }
    fn combine_items(a: i32, b: i32) -> Option<i32> {
      Option::Some(next(a)!.combine(other: next(b)!.n))
    }
    fn score(it: Item | None) -> i32 {
      if it is Item { it.choose(None) } else { 0 }
    }
    fn main() {
      println(combine_items(0, 7));
      println(combine_items(2, 0));
      println(combine_items(2, 3));
      let item = Item { n: 4 };
      println(score(None), score(item), item.choose(5));
      println(item.with(f: xs => xs.len(), value: [1, 2]));
      println(item.with(f: s => s.len(), value: "海"));
      println(Item::combine(other: 6, self: item));
    }
    "#,
    "0Option::None\n20Option::None\n23Option::Some(7)\n0 4 9\n6\n5\n14\n",
  );
}
