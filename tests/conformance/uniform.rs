use super::expect;

#[test]
fn standard_modules_share_the_prelude_without_root_exports() {
  expect(
    r#"
    use std::iter::{sum, chunks};
    use mod std::num as n;
    use mod std::text as text;
    use mod std::io as out;
    use mod std::buffer as buf;
    use mod std::core as core;
    use mod std::collections as c;

    fn main() {
      let xs = [1, 2, 3];
      out::println(::sum(xs), xs.::sum(), xs.std::iter::sum(), xs.chunks(2));
      let magnitude: n::int = n::abs(-5);
      let data: buf::bytes = "goo".text::encode();
      let first: core::Option<i32> = xs.std::iter::first();
      let d: c::dict<str, int> = c::dict();
      core::assert(first.core::is_some());
      std::io::println(magnitude, data.c::len(), data.text::decode().std::text::upper(), d.c::len());
    }
    "#,
    "6 6 6 [[1, 2], [3]]\n5 3 GOO 0\n",
  );
}

#[test]
fn standard_calls_keep_the_written_name_for_method_lookup() {
  expect(
    r#"
    use std::iter::sum as total;
    use std::num::abs as magnitude;
    use mod std::iter as m;
    struct Score { n: i32 }
    impl Score {
      fn sum(self) -> i32 { 42 }
      fn total(self) -> i32 { self.n }
    }
    fn sum(xs: [i32]) -> i32 { xs.std::iter::sum() + 100 }
    const OFFSET: std::num::int = magnitude(-3);
    fn main() {
      let score = Score { n: 8 };
      let xs = [3, 4];
      println(score.sum(), score.total(), total(score), xs.sum(), ::sum(xs));
      println(total(xs), xs.total(), ::total(xs), xs.::total(), xs.m::sum());
      let sum = 10;
      let total = (items: [i32]) => items.std::iter::sum() + 1;
      println(sum, xs.total(), xs.::total(), std::iter::sum(xs), m::sum(xs));
      println(xs.std::iter::map(n => n * 2).std::iter::sum(), [[1], xs].map(std::iter::sum));
      println(OFFSET, std::num::abs(-5), m::min(xs), xs.std::iter::max());
    }
    "#,
    "42 8 8 107 107\n7 7 7 7 7\n10 8 8 7 7\n14 [1, 7]\n3 5 3 4\n",
  );
}

#[test]
fn standard_paths_work_without_imports_for_types_functions_and_macros() {
  expect(
    r#"
    fn last<T>(xs: std::collections::Sequence<T>) -> T { xs[xs.len() - 1] }
    #[std::logging::trace]
    fn inspect(xs: std::collections::list<i32>) -> std::core::Option<i32> {
      std::core::Option::Some(#std::logging::debug(::last(xs)))
    }
    fn main() {
      let xs = [1, 2, 3];
      println(inspect(xs), xs.std::iter::sum(), std::iter::chunks(xs, 2));
      println([1.0, 3.0].std::stats::mean(), std::stats::variance([1.0, 3.0]));
      let mut seen = std::collections::dict::<_, bool>();
      seen = seen.std::collections::insert("red", true);
      println(seen, std::num::int::from_bytes(b"A"));
    }
    "#,
    "call inspect\ndebug 3\n3 6 [[1, 2], [3]]\n2.0 1.0\n{\"red\": true} 65\n",
  );
}

#[test]
fn standard_presence_constructors_and_patterns_follow_module_aliases() {
  expect(
    r#"
    use mod std::core as core;
    use std::core::None as Missing;
    const EMPTY: std::core::None = core::None;
    fn read(item: i32?) -> i32 {
      match item {
        core::Some(n) => n,
        std::core::None => -1,
      }
    }
    fn main() {
      let absent: Missing = Missing;
      println(std::core::None.is_none(), core::None.is_none(), absent == EMPTY);
      println(read(std::core::Some(0)), read(core::None));
      println(match Some(4) { std::core::Some(n) => n, core::None => 0 });
    }
    "#,
    "true true true\n0 -1\n4\n",
  );
}

#[test]
fn standard_type_and_operation_aliases_share_inference() {
  expect(
    r#"
    pub use std::collections::dict;
    pub use std::num::int as Wide;
    use std::core::Option as Maybe;
    use std::collections::{dict as Table, insert as put};
    use std::num::int;
    fn main() {
      let n: Wide = Wide(3);
      let some: Maybe<int> = Maybe::Some(n);
      let mut flags: Table<_, bool> = Table();
      flags = flags.::put(n, true);
      let other: dict<int, bool> = std::collections::dict(flags);
      println(some, flags, other);
    }
    "#,
    "3 {3: true} {3: true}\n",
  );
}

#[test]
fn explicit_selectors_skip_receiver_dispatch_and_preserve_context() {
  expect(
    r#"
    struct Reading { n: i32 }
    impl Reading {
      fn sum(self) -> i32 { self.n }
      fn pair(self) -> str { "member" }
    }
    fn sum(r: Reading) -> i32 { r.n + 1 }
    fn pair<T>(r: Reading, other: T) -> (i32, T) { (r.n, other) }
    macro explicit($r) { $r.::sum() }
    fn main() {
      let r = Reading { n: 4 };
      println(sum(r), r.sum(), ::sum(r), r.::sum(), r.main::sum());
      println(r.pair(), ::pair::<int>(r, other: 7), r.::pair::<int>(other: 8));
      let args = (r, "hi");
      println(::pair(...args), [r.::pair(1), r.main::pair(2)]);
      let sum = (x: Reading) => 8;
      println(r.sum(), ::sum(r), r.::sum(), #explicit(r), r.main::sum());
      println([1, 2, 3].::map(n => n * 2).::len(), ::len([1]));
    }
    "#,
    "4 4 5 5 5\nmember (4, 7) (4, 8)\n(4, \"hi\") [(4, 1), (4, 2)]\n4 8 8 5 5\n3 1\n",
  );
}

#[test]
fn explicit_selectors_evaluate_callback_and_operands_in_written_order() {
  expect(
    r#"
    const WIDTH: i32 = OFFSET.::i32();
    const OFFSET: int = ::abs(-3);
    fn apply(f: (i32) => i32, n: i32 = WIDTH.::f()) -> i32 { n }
    fn main() {
      let mut f = (x: i32) => x + 1;
      println(::f({ f = x => x + 2; 5 }), { f = x => x + 3; 5 }.::f());
      let mut n = 0;
      println({ n += 1; n }.main::pair({ n += 1; n }), n);
      println(apply(f));
    }
    fn pair(a: i32, b: i32) -> (i32, i32) { (a, b) }
    "#,
    "6 8\n(1, 2) 2\n6\n",
  );
}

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
      "8 3 3 14 3\n7 reverse 3 99 8 text\n",
      "[[], [8]] [2, 3, 4] 2147483646\n",
      "2147483646 1 [(3, 5)]\n[\"yes\"] []\n[] [bytearray(b'hi')]\n",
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
      Option::Some(get(v!, add: { print("C"); 2 }))
    }
    "#,
    "AABB3 8 free free\nAB6 10\nAA4 2\nAA9 7\nAA3 4\nBBfree free\nACNone 7\n",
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
      "PPP7 4 3 [9] [-6]\nP18 7\n6 [4, 5] run 12 11\n",
      "b'' b'' bytearray(b'') bytearray(b'')\n9 9\n[] 2147483646\n",
    ),
  );
}

#[test]
fn collection_context_survives_comprehensions_overloads_and_patterns() {
  expect(
    r#"
    struct Other {}
    impl Other {
      fn fill(self) -> str { "wrong" }
      fn read(self) -> str { "wrong" }
      fn fields(self) -> str { "wrong" }
      fn frozen(self) -> str { "wrong" }
    }
    fn fill(items: [bytearray]) -> str { items[0].decode() }
    fn fields(items: dict<i32,bytearray>) -> str { items[2].decode() }
    fn frozen(keys: frozenset<int>) -> int { keys.sum() }
    fn keep<T>(x: T) -> T { x }
    multi fn values(n: i32) -> [i32] { print("v"); [n] }
    multi fn values(n: str) -> [str] { [n] }
    multi fn pair(n: i32) -> (i32, i32) { print("p"); (n, n+1) }
    multi fn pair(s: str) -> (str, str) { (s, s) }
    fn main() {
      let read = (items: [[bytearray]]) => items[0].len();
      println(
        fill({ [b"tea" for _ in values(1)] }),
        keep([b"milk" for _ in range(1)]).fill(),
        (if true { [b"hot" for _ in range(1)] } else { [] }).fill(),
        fields({ let (n, _) = pair(2); {n:b"sugar" for _ in 0..1} }),
        read([[] for _ in values(2)]),
        [1].map(k => [b"x" for _ in range(k)]).read(),
        (match values(3) { [x, ..] => {3 for _ in range(x)}, [] => {1,}, }).frozen(),
      );
      println(
        (match values(8) { [v, ..rest] => keep([b"hello"]), _ => [] }).fill(),
        fill({ let (a, b) = pair(1); [b"world"] })
      );
    }
    "#,
    "vpvvtea milk hot sugar 0 1 3\nvphello world\n",
  );
}

#[test]
fn computed_elements_and_callback_results_still_select_the_receiver() {
  expect(
    r#"
    struct Item { n: i32 }
    impl Item {
      fn sum(self) -> i32 { self.n }
    }
    fn sum(v: Item) -> i32 { 900 }
    struct Data<T> { len: T }
    fn keep<T>(x: T) -> T { x }
    multi fn box(n: i32) -> Item { print("b"); Item { n } }
    multi fn box(x: str) -> str { x }
    multi fn items(n: i32) -> [Data<() => Item>] {
      [Data { len: () => box(n) }]
    }
    multi fn items(s: str) -> [str] { [s] }
    fn main() {
      let n = 900;
      println(
        sum([box(i) for i in [1]][0]),
        keep({1:box(2)})[1].sum(),
        (match box(3) { n => n, }).sum(),
        sum({ let n = box(4); n }),
        items(5)[0].len().sum(),
        sum((Data { len: () => box(6) }).len()),
        (0, () => box(7)).1().sum(),
        sum((box(8), 0).0),
        main::sum(box(9)),
      );
    }
    "#,
    "bbbbbbbbb1 2 3 4 5 6 7 8 900\n",
  );
}

#[test]
fn callbacks_in_nested_expressions_keep_their_lexical_names() {
  expect(
    r#"
    struct Token { n: i32 }
    impl Token {
      fn score(self) -> i32 { self.n }
    }
    fn score(t: Token) -> i32 { 99 }

    fn main() {
      let len = (n: i32) => Token { n: 100 };
      let n = ({ let len = (x: i32) => Token { n: x }; 7.len() }, 0).0.score();
      let m = score([{ let range = (x: i32) => Token { n: x }; 8.range() }][0]);
      let k = score([9].map(x => {
        let bytes = (x: i32) => Token { n: x };
        x.bytes()
      })[0]);
      println(n, m, k, len(1).score());
    }
    "#,
    "7 8 9 100\n",
  );
}

#[test]
fn related_empty_lists_use_the_result_of_the_lexical_function() {
  expect(
    r#"
    struct Other {}
    impl Other {
      fn fill(self) {}
      fn as_lines(self) {}
    }
    multi fn shape(n: i32) -> (i32, i32) { (n, n+1) }
    multi fn shape(s: str) -> (str, str) { (s, s) }
    fn fill(parts: [bytearray]) -> [str] { parts.map(part => part.decode()) }
    fn keep<T>(x: T) -> T { x }

    fn main() {
      let as_lines = (items: [bytearray]) => fill(items);
      let tea = [[], fill({ [b"tea" for _ in range(1)] })];
      let green = [[], keep([b"green" for _ in range(1)]).fill()];
      let hot = [[], (match shape(1) { (a, b) => [b"hot" for _ in a..b], }).as_lines()];
      let milk = [[], fill({ let (n, _) = shape(1); [b"milk" for _ in range(n)] })];
      println(tea, green, hot, milk);
    }
    "#,
    "[[], [\"tea\"]] [[], [\"green\"]] [[], [\"hot\"]] [[], [\"milk\"]]\n",
  );
}

#[test]
fn branches_and_loops_can_select_a_callback_returning_a_receiver() {
  expect(
    r#"
    struct Item { n: i32 }
    impl Item { fn score(self) -> i32 { self.n } }
    fn score(t: Item) -> i32 { -1 }
    fn call<T>(f: () => T) -> T { f() }
    fn combine<T>(f: (i32, i32) => T) -> T { f(3, 4) }
    multi fn make(n: i32) -> Item { print(n); Item { n } }
    multi fn make(s: str) -> i32 { s.len() }
    fn main() {
      let flag = true;
      let a = call({ let n = 1; () => make(n) }).score();
      let b = score(call(if flag { () => make(2) } else { () => make(9) }));
      let c = call(match make(3) { x => () => x, }).score();
      let d = score(call(loop { break () => make(4); }));
      let e = combine((x, y) => make(x + y)).score();
      println(a, b, c, d, e);
    }
    "#,
    "123471 2 3 4 7\n",
  );
}

#[test]
fn loop_exits_and_independent_generic_arguments_retain_lexical_context() {
  expect(
    r#"
    struct Other {}
    impl Other { fn label(self) -> str { "wrong" } }
    fn label(parts: [bytearray]) -> str { parts[0].decode() }
    fn keep<T>(v: T) -> T { v }
    fn second<T, U>(first: T, second: U) -> U { second }
    multi fn input(n: i32) -> [i32] { print(n); [n] }
    multi fn input(s: str) -> str { s }
    fn main() {
      let a = label(loop {
        match input(1) {
          [_, ..] => { break keep([b"one"]); },
          [] => { return; },
        }
      });
      let b = ('outer: loop {
        for n in input(2) { break 'outer keep([b"two"]); }
        break [];
      }).label();
      let c = label(second(input(3), [b"three" for _ in range(1)]));
      println(a, b, c);
    }
    "#,
    "123one two three\n",
  );
}

#[test]
fn checking_a_possible_receiver_keeps_ordinary_literal_and_overload_context() {
  expect(
    r#"
    multi fn measure(n: i32) -> int { int(n) }
    multi fn measure(s: str) -> str { s }

    fn main() {
      let key = "a";
      let f: Option<(i32) => int> = dict([("a", (n: i32) => 2147483647 + 1 + 0n)]).get(key);
      let g: (i32) => int = {"a": (n: i32) => 2147483647 + 1 + 0n}.dict().get(key, n => 1n);
      println(f.unwrap_or(n => 7n)(1), g(2));
      let a = dict([(4n, measure(2))]).get(4, 1);
      let b = get([(5n, measure(3))].dict(), 8, 2147483647 + 1);
      println(a, b);
      let bill = Bill { amount: 3 };
      let dict = (b: Bill) => {"a": b.amount + 10};
      println(dict(bill)[key], bill.dict().get(key, 0));
    }

    struct Bill { amount: i32 }
    impl Bill {
      fn dict(self) -> dict<str, i32> { {"a": self.amount} }
    }
    "#,
    "2147483648 2147483648\n2 2147483648\n3 3\n",
  );
}

#[test]
fn generic_lookups_preserve_integer_widths_and_real_receivers() {
  expect(
    r#"
    multi fn amount(n: i32) -> int { int(n) }
    multi fn amount(s: str) -> str { s }
    fn store<T>(x: T) -> dict<str, T> { {"a": x} }
    fn keep<T>(x: T) -> T { x }
    fn wrap<T>(x: T) -> [T] { [x] }
    fn select<T, U>(x: T, y: U) -> U { y }

    fn main() {
      let a = store([amount(2)]).get("a", [1]);
      let b = get([amount(3)].store(), "b", [2147483647 + 1]);
      let c: Option<int> = keep(store(amount(4))).get("a");
      let f: (i32) => i32 = keep({4n: keep}).get(4, keep);
      println(a, b, c, f(5));
      let n = 2;
      let d: Option<int> = select(amount(keep(n)), [2147483647 + 1]).get(0);
      let e: [int] = get(2.amount().select([[]]), 0, [1]);
      println(d, e);
      let h = wrap((n: i32) => 2147483647 + 1 + 0n).get(0, n => n + 1);
      let i = wrap(amount).get(1, (n: i32) => int(n) + 1);
      let j = [amount].keep().get(0, (n: i32) => int(n) + 1);
      println(h(6), i(7), j(8));
      let seat = ticket(3);
      println(select(ticket(4), [5]), seat.select([6]));
      println(ticket(7).read(8));
    }

    struct Ticket { cost: i32, read: (i32) => i32 }
    impl Ticket {
      fn select(self, rows: [i32]) -> i32 { self.cost + rows[0] }
    }
    multi fn ticket(n: i32) -> Ticket { Ticket { cost: n, read: m => m + n } }
    multi fn ticket(text: str) -> str { text }

    struct Other {}
    impl Other {
      fn keep(self) {}
      fn store(self) {}
      fn get(self) {}
      fn select(self) {}
      fn wrap(self) {}
      fn amount(self) {}
    }
    "#,
    concat!(
      "[2] [2147483648] 4 5\n",
      "2147483648 []\n",
      "-2147483648 8 8\n",
      "9 9\n",
      "15\n",
    ),
  );
}

#[test]
fn overloaded_arguments_keep_possible_method_owners_through_projections() {
  expect(
    r#"
    struct Gift { cost: i32 }
    enum Fee { Big, Small }
    struct Price { value: int }
    struct Bill { get: (i32) => Option<int> }

    impl Gift {
      fn other(self) -> i32 { self.cost }
      multi fn mark(n: i32) -> Gift { Gift { cost: n } }
      multi fn mark(n: str) -> Fee { Fee::Small }
    }
    impl Price {
      fn select(self, rows: [i32]) -> Bill {
        Bill { get: i => Option::Some(self.value + int(rows[i])) }
      }
    }
    multi fn price(n: i32) -> Price { Price { value: int(n) } }
    multi fn price(n: str) -> str { n }
    multi fn size(n: i32) -> i32 { n }
    multi fn size(n: str) -> str { n }
    fn select<T, U>(first: T, rows: U) -> U { rows }
    fn keep<T>(v: T) -> T { v }
    fn pair(n: i32) -> [int] { [int(n)] }

    fn main() {
      let gifts = [Gift::mark(n: 3)];
      let a: Option<int> = select([Gift::mark(1)][0], rows: [2147483647 + 1]).get(0);
      let b: Option<int> = get(keep(Gift::mark("s")).select([2]), 0);
      let c: Option<int> = select(if true { Gift::mark(5) } else { gifts[0] }, [3]).get(0);
      let d: Option<int> = select({ let (t, _) = (size(4), 0); t }, [4]).get(0);
      let e: Option<int> = select([Gift::mark(2)].first().unwrap_or(gifts[0]), [5]).get(0);
      let f: Option<int> = select((-size(6)).abs(), [6]).get(0);
      let g: Option<int> = select([size(7)].sum(), [7]).get(0);
      println(a, b, c);
      println(d, e, f, g);
      let real: Option<int> = keep([price(8)][0]).select([9]).get(0);
      let read = (0, pair);
      println(real, [[], read.1(10)]);
    }

    struct Unrelated {}
    impl Unrelated {
      fn select(self) {}
      fn get(self) {}
      fn size(self) {}
      fn keep(self) {}
      fn sum(self) {}
      fn abs(self) {}
    }
    "#,
    concat!("2147483648 2 3\n", "4 5 6 7\n", "17 [[], [10]]\n",),
  );
}
