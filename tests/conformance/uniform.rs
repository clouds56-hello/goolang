use super::expect;

#[test]
fn both_call_spellings_prefer_the_receivers_method_over_free_functions() {
  expect(
    r#"
    struct Boxed<T> { value: T }
    type Item = Boxed<i32>;

    impl<T> Boxed<T> {
      fn sum(self) -> T { self.value }
      fn map<U>(self, f: (T) => U) -> Boxed<U> { Boxed { value: f(self.value) } }
      fn keep(self, extra: T = self.value) -> T { extra }
      multi fn select(self, n: i32) -> i32 { n + 1 }
      multi fn select(self, text: str) -> str { text + "!" }
      multi fn select<U>(self, fallback: U) -> U { fallback }
    }

    fn main() {
      let b = Item { value: 8 };
      println(sum(b), b.sum(), main::sum(b), Item::sum(b));
      println(select(b, 3), b.select("go"), select::<bool>(b, true));
      println(select(b, text: "tea"), b.select(n: 0), main::select(b, 3));
      println(keep(4), 4.keep(), keep(b), b.keep(extra: 5));
      println(map(b, n => n * 2), map::<str>(b, f: str_value), b.map(str_value));
      println([[], [sum(b), b.sum()]], [[], [keep(b, extra: 7)]]);
      let sum = (x: Item) => "local";
      let saved = sum;
      println(sum(b), b.sum(), b.saved(), saved(b), main::sum(b));
    }

    fn sum(v: Item) -> str { "free" }
    fn select(v: Item, n: i32) -> str { "other" }
    fn keep(n: i32) -> i32 { n * n }
    fn map(x: Item) -> str { "ignore" }
    fn str_value(n: i32) -> str { str(n) }
    "#,
    concat!(
      "8 8 free 8\n4 go! true\ntea! 1 other\n16 16 8 5\n",
      "Boxed { value: 16 } Boxed { value: \"8\" } Boxed { value: \"8\" }\n",
      "[[], [8, 8]] [[], [7]]\n8 8 local local free\n",
    ),
  );
}

#[test]
fn builtins_accept_receivers_before_checking_the_prelude_arity() {
  expect(
    r#"
    struct Word { value: i32 }
    impl Word {
      fn sum(self) -> i32 { self.value }
      fn sorted(self) -> [i32] { [self.value] }
      fn min(self, n: i32) -> i32 { self.value + n }
      fn reversed(self) -> str { "reverse" }
      fn enumerate(self) -> i32 { 3 }
      fn zip(self, n: i32) -> i32 { n }
      fn len(self, n: i32) -> i32 { n }
      fn last(self) -> i32 { self.value }
      fn str(self) -> str { "text" }
      fn list<T>(self, x: T) -> [T] { [x] }
    }
    fn main() {
      let w = Word { value: 8 };
      println(sum(w), sum([1, 2]), [1, 2].sum(), min(w, 6), min([4, 3]));
      println(zip(w, 7), reversed(w), enumerate(w), len(w, 99), last(w), str(w));
      println([[], sorted(w)], sorted([4, 2, 3]), range(2147483647).reversed().first());
      println(first(reversed(range(2147483647))), [3].len(), [3, 4].zip([5]));
      println(list::<str>(w, "yes"), [].list::<str>());
      let a: [int] = [].list();
      let b: [bytearray] = [b"hi"].list();
      println(a, b);
    }
    "#,
    concat!(
      "8 3 3 14 Option::Some(3)\n7 reverse 3 99 8 text\n",
      "[[], [8]] [2, 3, 4] Option::Some(2147483646)\n",
      "Option::Some(2147483646) 1 [(3, 5)]\n[\"yes\"] []\n[] [bytearray(b'hi')]\n",
    ),
  );
}

#[test]
fn local_callables_take_context_and_mutable_snapshots_in_source_order() {
  expect(
    r#"
    struct A { x: i32 }
    impl A {
      fn transform(self) -> i32 { self.x }
      fn test(self, y: i32) -> i32 { self.x + y }
    }
    fn transform(v: bytearray) -> bytearray { v }
    fn apply(f: (i32) => i32, n: i32) -> i32 { f(n) + n.f() }
    fn main() {
      println(b"goo".transform(), transform(b"hi"), transform(A { x: 7 }));
      let inc = (x: i32) => x + 1;
      let mut test = inc;
      println(test({ test = x => x + 2; 5 }), { test = x => x + 3; 5 }.test());
      println(A { x: 4 }.test(9), test(A { x: 6 }, 10), 8.test());
      println(apply(inc, 3), inc.apply(5));
      let data = (b: bytearray) => b;
      let xs = (v: [int]) => v;
      println([[], [].xs()], b"abc".data(), data(b"!"));
      let local = (v: i32) => v + 1;
      let call = (n: i32) => n.local().local();
      println(4.call(), [[], [1.call()]]);
      let f = (g: (i32) => i32) => 3.g();
      println((x => x * 2).f());
    }
    "#,
    concat!(
      "bytearray(b'goo') bytearray(b'hi') 7\n6 8\n13 16 11\n8 12\n",
      "[[], []] bytearray(b'abc') bytearray(b'!')\n6 [[], [3]]\n6\n",
    ),
  );
}

#[test]
fn overloaded_receiver_expressions_run_once_and_propagate_before_arguments() {
  expect(
    r#"
    struct P { x: i32 }
    impl P {
      fn get(self, add: i32 = 1) -> i32 { self.x + add }
      fn wrap<T>(self, value: T, f: (T) => i32) -> i32 { self.x + f(value) }
    }
    fn get(x: i32) -> str { "free" }
    fn wrap<T>(x: T, value: T, f: (T) => i32) -> i32 { f(x) + f(value) }
    fn identity<T>(x: T) -> T { x }
    multi fn make(x: i32) -> P { print("A"); P { x } }
    multi fn make(s: str) -> i32 { print("B"); s.len() }
    fn main() {
      println(make(2).get(), get(make(3), add: 5), make("abc").get(), get(make("d")));
      println(wrap(make(4), f: x => x.len(), value: "aa"), make("abc").wrap(2, x => x * 2));
      println({ let x = make(3); x }.get(), get(if true { make(1) } else { make(2) }));
      println(get(loop { break make(8); }), [make(6)][0].get());
      println(get(identity(make(2))), identity(identity(make(3))).get());
      println(get(identity(make("abc"))), identity(make("xyz")).get());
      println(try_get(0), try_get(5));
    }
    fn try_get(n: i32) -> Option<i32> {
      let v: Option<P> = if n == 0 { Option::None } else { Option::Some(make(n)) };
      Option::Some(get(v?, add: { print("C"); 2 }))
    }
    "#,
    "AABB3 8 free free\nAB6 10\nAA4 2\nAA9 7\nAA3 4\nBBfree free\nACOption::None Option::Some(7)\n",
  );
}

#[test]
fn unrelated_receivers_preserve_context_for_literals_and_branch_callbacks() {
  expect(
    r#"
    struct Other {}
    impl Other {
      fn run(self) -> str { "unrelated" }
      fn collect(self) -> str { "unrelated" }
      fn read(self) -> str { "unrelated" }
    }
    fn run(f: (i32) => int) -> [int] { [f(4)] }
    fn collect(items: [bytearray]) -> [bytearray] { items }
    fn read(xs: [int]) -> [int] { xs }

    fn main() {
      let condition = true;
      let callbacks = [
        [],
        run(if condition { n => int(n + 1) } else { _ => 0 }),
        (match condition { true => n => int(n), false => _ => 0 }).run(),
        (loop { break _ => 9; }).run(),
        run({ let x = 3; _ => int(x) }),
      ];
      let rows = [[], [].list().collect(), collect([b"tea"].list())];
      let more = [[], read({ let flag = true; list() }), { let n = 1; [n].map(x => 3) }.read()];
      println(callbacks, rows, more);
    }
    "#,
    "[[], [5], [4], [9], [3]] [[], [], [bytearray(b'tea')]] [[], [], [3]]\n",
  );
}

#[test]
fn default_expressions_capture_callback_parameters_used_only_after_a_dot() {
  expect(
    r#"
    fn adjust(n: i32) -> i32 { n + 100 }
    fn total(
      n: i32,
      adjust: (i32) => i32,
      base: i32 = n.adjust(),
      run: () => i32 = () => base.adjust(),
    ) -> (i32, i32) { (base, run()) }

    fn main() {
      let double = (n: i32) => n * 2;
      println(total(4, double), 5.total(double), total(6, double, base: 12));
    }
    "#,
    "(8, 16) (10, 20) (12, 24)\n",
  );
}

#[test]
fn prelude_argument_hints_wait_for_method_and_field_lookup() {
  expect(
    r#"
    struct Point { x: i32 }
    impl Point {
      fn min(self, n: i32) -> i32 { self.x - n }
      fn map(self, f: (i32) => i32) -> i32 { f(self.x) }
      fn first(self) -> Option<i32> { Option::Some(self.x) }
      fn sorted(self) -> [i32] { [self.x] }
      fn reversed(self) -> [i32] { [-self.x] }
      fn range(self, n: i32) -> i32 { self.x + n }
      fn bytes(self) -> i32 { self.x }
      fn bytearray(self) -> i32 { self.x }
    }
    struct Actions<T> { max: T, take: (i32) => [i32], range: () => str }
    fn id<T>(value: T) -> T { value }
    multi fn make(n: i32) -> Point { print("P"); Point { x: n } }
    multi fn make(s: str) -> str { s }

    fn main() {
      let p = Point { x: 9 };
      let lo: i32 = min(id(p), 2);
      let hi: i32 = id(make(5)).min(1);
      let start: Option<i32> = first(id(make(3)));
      let asc: [i32] = id(p).sorted();
      let desc: [i32] = reversed(id(make(6)));
      println(lo, hi, start, asc, desc);
      println(map(id(p), (n: i32) => 2 * n), id(make(4)).map((n: i32) => n + 3));
      let a = Actions {
        max: (x: i32) => x * 3,
        take: n => [n, n + 1],
        range: () => "run",
      };
      let largest: i32 = id(a).max(2);
      let out: [i32] = id(a).take(4);
      println(largest, out, id(a).range(), range(id(p), 3), id(p).range(2));
      println(bytes([]), [].bytes(), bytearray([]), [].bytearray());
      println(bytes(id(p)), id(p).bytearray());
      let numbers: [int] = [].reversed();
      println(numbers, range(2147483647).reversed().first());
    }
    "#,
    concat!(
      "PPP7 4 Option::Some(3) [9] [-6]\nP18 7\n6 [4, 5] run 12 11\n",
      "b'' b'' bytearray(b'') bytearray(b'')\n9 9\n[] Option::Some(2147483646)\n",
    ),
  );
}
