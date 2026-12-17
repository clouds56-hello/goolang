use super::expect;

#[test]
fn associated_functions_guide() {
  super::expect_guide(include_str!("../../rfcs/0056-associated-functions.md"));
}

#[test]
fn aliases_project_owner_and_member_arguments_independently() {
  expect(
    r#"
    impl<A, B> Duo<A, B> {
      fn new(left: A, right: B) -> Self { Self { left, right } }
      fn flip(value: Self) -> Duo<B, A> { Duo::new(value.right, value.left) }
      fn convert<T>(x: T, f: (T) => A, right: B) -> Self { Self::new(f(x), right) }
      fn parts(value: Self) -> (A, B) {
        let Self { left, right } = value;
        (left, right)
      }
    }
    fn main() {
      let a = Pair::new(1, 2);
      let b = Fixed::new(b"z", 4);
      let c = Reverse::<str, i32>::new(3, "go");
      let d = Duo::<str, int>::convert::<i32>(7, x => str(x), 12);
      let e: Duo<str, float> = Duo::convert(4, n => str(n), 3.5);
      let f = Pair::<i32>::new;
      let g = Duo::<str, i32>::convert(4, n => str(n), 5);
      let h: Pair<str> = Pair::convert::<i32>(4, n => str(n), "Y");
      println(a, b, c);
      println(d, e, f(3, 4));
      println(g, h, Pair::parts(a), Duo::parts(Reverse::flip(c)));
      println(PairList::new([1], [2]), PairList::<str>::new([], []));
      let make = Reverse::<str, i32>::convert::<str>;
      println(make("abc", x => x.len(), "xyz"));
      let table = Entries::<str>::new({"a": 4}, true);
      let maybe: Maybe<i32> = Maybe::new(5, false);
      println(table, maybe);
    }
    struct Duo<X, Y> { left: X, right: Y }
    type Pair<T> = Duo<T, T>;
    type PairList<T> = Pair<[T]>;
    type Fixed = Duo<bytearray, int>;
    type Reverse<Y, X> = Duo<X, Y>;
    type Entries<K> = Duo<dict<K, i32>, bool>;
    type Maybe<T> = Duo<T | None, bool>;
    "#,
    concat!(
      "Duo { left: 1, right: 2 } Duo { left: bytearray(b'z'), right: 4 } Duo { left: 3, right: \"go\" }\n",
      "Duo { left: \"7\", right: 12 } Duo { left: \"4\", right: 3.5 } Duo { left: 3, right: 4 }\n",
      "Duo { left: \"4\", right: 5 } Duo { left: \"4\", right: \"Y\" } (1, 2) (\"go\", 3)\n",
      "Duo { left: [1], right: [2] } Duo { left: [], right: [] }\n",
      "Duo { left: 3, right: \"xyz\" }\n",
      "Duo { left: {\"a\": 4}, right: true } Duo { left: 5, right: false }\n",
    ),
  );
}

#[test]
fn associated_calls_give_context_to_earlier_expressions() {
  expect(
    r#"
    struct Boxed<T> { data: T }

    impl<T> Boxed<T> {
      fn new(data: T) -> Self { Self { data } }
      fn of<U>(input: U, transform: (U) => T) -> Self {
        Self::new(transform(input))
      }
      fn unwrap(value: Self) -> T {
        let Self { data } = value;
        data
      }
      fn empty() -> Option<Self> { Option::None }
    }
    fn main() {
      let values = [Boxed::new([]), Boxed::new([1, 2])];
      let more = [[], Boxed::unwrap(Boxed::new([1, 2]))];
      let lifted = [Option::None, Option::Some(Boxed::<str>::of(7, n => str(n)))];
      let named = [Boxed::new([]), Boxed::of(transform: n => [n + 1], input: 5)];
      let later = [Option::None, Option::Some(Boxed::<str>::of::<i32>)];
      let typed: Option<Boxed<str>> = Boxed::empty();
      println(values, more, lifted, named, later.len(), typed);
      let list = [Boxed::new([]), Boxed::of(2, transform: x => [x])];
      println(list);
    }
    "#,
    concat!(
      "[Boxed { data: [] }, Boxed { data: [1, 2] }] [[], [1, 2]] [Option::None, Option::Some(Boxed { data: \"7\" })] [Boxed { data: [] }, Boxed { data: [6] }] 2 Option::None\n",
      "[Boxed { data: [] }, Boxed { data: [2] }]\n",
    ),
  );
}

#[test]
fn split_implementations_share_names_variants_and_private_helpers() {
  expect(
    r#"
    fn main() {
      let v = Stage::start(42);
      let idle: Stage<str> = Stage::initial();
      println(Stage::finish(v, -1), Stage::finish(idle, "empty"));
      println(Stage::<str>::check(200000), Stage::<str>::check(200001));
      println(Label::show(3), Label::show("x"), Label::show::<bool>(true));
      println(Label::main(9), main_label(), Label::len(), len([1, 2]));
      println(Label::wrap(last: note(3), first: note(1)));
      println(Label::wrap(note(4)));
      let f = Label::wrap;
      println(f(5, 6, 7), f"{Label::main(8)}");
      let impl = 3;
      println(impl, Self(4));
    }

    impl<T> Stage<T> {
      fn start(n: T) -> Self { Self::Ready(n) }
      fn initial() -> Self { Self::Idle }
      fn finish(stage: Self, fallback: T) -> T {
        match stage { Self::Ready(x) => x, Self::Idle => fallback }
      }
    }

    enum Stage<T> { Idle, Ready(T) }

    impl<U> Stage<U> {
      fn check(n: i32) -> bool { n == 0 || Self::odd(n - 1) }
    }
    impl<V> Stage<V> {
      fn odd(n: i32) -> bool { n > 0 && Self::check(n - 1) }
    }
    fn note(n: i32) -> i32 { print(n); n }
    impl Label {
      multi fn show(n: i32) -> str { f"n={n}" }
      multi fn show(s: str) -> str { s }
      multi fn show<T>(value: T) -> str { "other" }
      fn main(x: i32) -> i32 { x + 1 }
      fn len() -> i32 { 99 }
      fn next(x: i32) -> i32 { note(x + 1) }
      fn wrap(first: i32, middle: i32 = Self::next(first), last: i32 = Self::next(middle)) -> Self {
        Self { text: f"{first}/{middle}/{last}" }
      }
    }
    fn main_label() -> i32 { 10 }
    struct Label { text: str }
    fn Self(x: i32) -> i32 { x + 1 }
    "#,
    concat!(
      "42 empty\n",
      "true false\n",
      "n=3 x other\n",
      "10 10 99 2\n",
      "312Label { text: \"1/2/3\" }\n",
      "456Label { text: \"4/5/6\" }\n",
      "Label { text: \"5/6/7\" } 9\n",
      "3 5\n",
    ),
  );
}

#[test]
fn fixed_union_aliases_compare_their_expanded_members() {
  expect(
    r#"
    struct Row<T> { v: T }
    type Either<A, B> = Row<A | B>;
    type Entries<A, B> = Row<[A] | [B] | None>;

    impl<T> Row<T> {
      fn pair<U>(self, x: U) -> (T, U) { (self.v, x) }
    }

    fn main() {
      let r: Row<str | int> = Row { v: "x" };
      let s = Row { v: 9 };
      let t: Entries<bool, str> = Row { v: ["hi"] };
      println(Either::<str, int>::pair(r, true));
      println(Either::<int, str>::pair(r, 42));
      println(Either::<i32, i32>::pair(s, "a"));
      println(Entries::<bool, str>::pair(t, [3]));
      println(Either::<str | int, str>::pair(r, 9));
    }
    "#,
    concat!(
      "(\"x\", true)\n",
      "(\"x\", 42)\n",
      "(9, \"a\")\n",
      "([\"hi\"], [3])\n",
      "(\"x\", 9)\n",
    ),
  );
}
