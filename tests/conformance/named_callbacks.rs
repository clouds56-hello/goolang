use super::expect;

#[test]
fn named_callbacks_guide() {
  super::expect_guide(include_str!("../../rfcs/0105-named-callbacks.md"));
}

#[test]
fn select_specific_inputs_and_infer_remaining_results() {
  expect(
    r#"
    multi fn render<T>(x: T) -> str { "any" }
    multi fn render<T>(x: [T]) -> str { "list" }
    multi fn render(x: i32) -> str { "number" }
    multi fn render(x: [i32]) -> str { "numbers" }

    multi fn score(x: i32) -> i32 { x + 10 }
    multi fn score<A>(x: A) -> bool { true }
    fn empty<T>() -> [T] { [] }
    fn mark<T, U>(x: T) -> Option<U> { Option::None }
    fn identity<T>(x: T) -> T { x }

    fn main() {
      let fresh: () => [int] = empty;
      let check: (i32) => bool = score;
      let choice: ([bool]) => str = render::<bool>;
      let f: (str) => Option<int> = mark;
      println(fresh(), f("ready"), [2].map(score), [2].filter(score), check(2));
      println(render(2), [2].map(render), [[1]].map(render));
      println(choice([false]), [false].map(render), [[false]].map(render));
      let holes: [Option<str>] = [1, 2].map(mark);
      println(holes, [3].map(identity));
    }
    "#,
    concat!(
      "[] Option::None [12] [2] true\n",
      "number [\"number\"] [\"numbers\"]\n",
      "list [\"any\"] [\"list\"]\n",
      "[Option::None, Option::None] [3]\n",
    ),
  );
}

#[test]
fn a_bound_receiver_runs_once_and_defaults_stay_in_the_signature() {
  expect(
    r#"
    struct Scale { unit: i32 }
    impl Scale {
      multi fn apply(self, x: i32) -> i32 { self.unit * x }
      multi fn apply(self, text: str) -> str { text * self.unit }
      fn pair<T>(self, x: T) -> (i32, T) { (self.unit, x) }
      fn add<T>(self, x: T, count: i32 = 9) -> (T, i32) { (x, self.unit + count) }
    }

    fn load(n: i32) -> Scale {
      println("load", n);
      Scale { unit: n }
    }

    fn main() {
      let mut saved = load(2);
      let repeat: (str) => str = saved.apply;
      saved = load(4);
      println(repeat("hi"), [1, 3].map(saved.apply), ["a"].map(saved.pair));
      println([2, 3].map(load(5).apply));
      println(list::<str>().map(load(6).apply));
      let one: (i32) => i32 = if true { load(7).apply } else { load(8).apply };
      let add: (bool, i32) => (bool, i32) = saved.add;
      println(one(4), add(false, 2), saved.add(false));
      let unbound: (Scale, i32) => i32 = Scale::apply;
      println(unbound(saved, 6), [3].map({ let times = saved; times.apply }));
    }
    "#,
    concat!(
      "load 2\n",
      "load 4\n",
      "hihi [4, 12] [(4, \"a\")]\n",
      "load 5\n",
      "[10, 15]\n",
      "load 6\n",
      "[]\n",
      "load 7\n",
      "28 (false, 6) (false, 13)\n",
      "24 [12]\n",
    ),
  );
}

#[test]
fn alias_projections_and_outer_parameters_preserve_their_positions() {
  expect(
    r#"
    struct Pair<A, B> { first: A, second: B }
    impl<A, B> Pair<A, B> {
      fn make(a: A, b: B) -> Self { Self { first: a, second: b } }
      fn swap(self) -> Pair<B, A> { Pair::make(self.second, self.first) }
      fn update<T>(self, x: T) -> (A, B, T) { (self.first, self.second, x) }
      multi fn code(self) -> B { self.second }
      multi fn code(self, b: B) -> B { b }
    }
    type Entry<T> = Pair<str, [T]>;
    type Flipped<X, Y> = Pair<Y, X>;
    type Twin<T> = Pair<T, T>;

    fn make<A, B>(a: A, b: B) -> Pair<A, B> {
      let f: (A, B) => Pair<A, B> = Flipped::make;
      f(a, b)
    }

    fn main() {
      let tag: (str, [int]) => Entry<int> = Entry::make;
      let change: (Entry<int>, bool) => (str, [int], bool) = Entry::update::<bool>;
      let x = tag("a", [3]);
      let cb: (Entry<int>) => [int] = Entry::code;
      let code: ([int]) => [int] = x.code;
      println(change(x, true), cb(x), code([4]));
      let twin: (i32, i32) => Twin<i32> = Twin::make;
      println([twin(1, 2)].map(Pair::code));
      println([x].map(Entry::swap)[0].second);
      let pair = make("b", true);
      println(pair.first, pair.second, [13].map(pair.update));
    }
    "#,
    concat!(
      "(\"a\", [3], true) [3] [4]\n",
      "[2]\n",
      "a\n",
      "b true [(\"b\", true, 13)]\n",
    ),
  );
}

#[test]
fn fixed_alias_unions_do_not_block_inference_of_a_method_parameter() {
  expect(
    r#"
    struct Row<T> { v: T }
    type Either<A, B> = Row<A | B>;
    impl<T> Row<T> {
      fn pair<U>(self, x: U) -> (T, U) { (self.v, x) }
    }
    fn main() {
      let r: Row<str | int> = Row { v: "x" };
      let cb: (Row<str | int>, bool) => (str | int, bool) = Either::<str, int>::pair;
      let same: (Row<i32>, str) => (i32, str) = Either::<i32, i32>::pair;
      println(cb(r, true), same(Row { v: 8 }, "a"));
    }
    "#,
    "(\"x\", true) (8, \"a\")\n",
  );
}

#[test]
fn earlier_and_later_arguments_share_callback_evidence_in_lexical_scope() {
  expect(
    r##"
    multi fn show(n: i32) -> str { f"#{n}" }
    multi fn show(b: bool) -> str { if b { "on" } else { "off" } }
    fn keep<T>(x: T) -> T { x }
    fn use_first<T>(x: Option<T>, f: (i32) => T) -> T { x.unwrap_or(f(5)) }
    fn read<A, B>(x: Option<B>, f: (A) => B, a: A) -> B { x.unwrap_or(f(a)) }
    fn run<T, U>(f: (T) => U, x: T) -> U { f(x) }
    fn apply<T, U>(x: T, f: (T) => U) -> U { f(x) }
    fn same<T>(x: Option<T>, y: T) -> T { x.unwrap_or(y) }
    multi fn pick(f: (i32) => str, x: i32) -> str { f(x) }
    multi fn pick(f: (i32) => str, x: bool) -> str { f(12) }

    struct Other {}
    impl Other {
      fn pick(self) -> bool { false }
      fn apply(self) -> bool { false }
      fn run(self) -> bool { false }
      multi fn show(self, n: i32) -> str { f"({n})" }
      multi fn show(self, s: str) -> str { s }
      multi fn code(n: i32) -> str { f"<{n}>" }
      multi fn code(s: str) -> str { s }
    }

    fn main() {
      let o = Other {};
      println(use_first(Option::None, show), read(Option::None, show, true));
      println(same(Option::None, run(o.show, 4)), same(Option::None, apply(6, Other::code)));
      println(run(keep, false), apply(f: show, x: false), apply(f: keep, x: 3));
      println(pick(show, 2), show.pick(true), pick(Other::code, 8), pick(o.show, 9));
      println(pick({ show }, 5), pick(if true { show } else { o.show }, 5));
      println([1, 2].map(if false { show } else { o.show }));
      println([true].map(loop { break show; }));
    }
    "##,
    concat!(
      "#5 on\n",
      "(4) <6>\n",
      "false off 3\n",
      "#2 #12 <8> (9)\n",
      "#5 #5\n",
      "[\"(1)\", \"(2)\"]\n",
      "[\"on\"]\n",
    ),
  );
}

#[test]
fn a_field_read_and_a_lexical_callback_keep_priority_over_namesakes() {
  expect(
    r#"
    type Label = (i32) => str;
    type MaybeLabel = Label | None;

    multi fn name(x: i32) -> str { "free" }
    multi fn name(x: bool) -> str { "boolean" }

    struct Card { name: Label }
    impl Card {
      multi fn name(self, x: i32) -> str { "method" }
      multi fn name(self, x: str) -> str { "text" }
    }

    fn with_label(f: MaybeLabel) -> str {
      match f {
        cb: Label => cb(8),
        None => "none",
      }
    }

    fn main() {
      let card = Card { name: n => f"field{n}" };
      println([4].map(card.name), name(card, 5), card.name(6));
      println(with_label(name), with_label(card.name));
      let labels: [Label] = [name, card.name];
      println(labels[0](1), labels[1](2));
      let name = (n: i32) => f"local{n}";
      println([7].map(name), name(card, 9), card.name(9));
    }
    "#,
    concat!(
      "[\"field4\"] method method\n",
      "free field8\n",
      "free field2\n",
      "[\"local7\"] method method\n",
    ),
  );
}

#[test]
fn exact_signatures_disambiguate_references_and_preserve_union_tags() {
  expect(
    r#"
    multi fn step<T>(x: T, n: i32) -> str { f"{n}!" }
    multi fn step<T>(x: i32, n: T) -> i32 { x + 1 }
    multi fn classify(x: i32 | str) -> str { "union" }
    multi fn classify(x: bool) -> str { "bool" }
    fn main() {
      let f: (i32, i32) => str = step;
      let g: (i32, i32) => i32 = step;
      println(f(7, 9), g(7, 9), [1, 2, 3].fold(0, step));
      let words: [i32 | str] = [1, "a"];
      println(words.map(classify), [3].map(n => classify(n)));
    }
    "#,
    "9! 8 3\n[\"union\", \"union\"] [\"union\"]\n",
  );
}
