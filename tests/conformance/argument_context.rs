use super::expect;

#[test]
fn later_arguments_guide() {
  super::expect_guide(include_str!("../../rfcs/0099-argument-context.md"));
}

#[test]
fn generic_callback_inputs_come_from_later_arguments() {
  expect(
    r#"
    fn choose<A, B, C>(a: A, f: (A, B) => C, b: B) -> C { f(a, b) }
    fn fixed<A, B>(val: B, f: (A) => B, a: A) -> B { f(a) }
    fn invoke<T, U>(f: (T) => U, x: T) -> U { f(x) }
    fn merge<T>(a: [T], b: [T]) -> [T] { a + b }
    fn transform<T, U>(xs: [T], f: (T) => U) -> [U] { xs.map(f) }
    multi fn encode(n: i32) -> int { int(n) }
    multi fn encode(n: bool) -> str { "ok" }

    fn main() {
      println(choose(1, (n, s) => n + s.len(), "abc"), fixed(0, n => n + 1, 1));
      let a = invoke(n => n + 1, 9);
      let b = (n => n - 2).invoke(x: 9);
      let c = invoke(f: n => n * 3, x: 9);
      let d = invoke(x: 9, f: n => n + 4);
      println(a, b, c, d);
      println(merge([], invoke(n => [n + 1], 2)));
      let sizes = transform([], (s: str) => s.len());
      let encoded = transform([], (n: i32) => encode(n));
      println(sizes.append(2), encoded.append(3n));
      println(invoke(((n, s)) => n + s.len(), (5, "go")));
    }
    "#,
    "4 2\n10 7 27 13\n[3]\n[2] [3]\n7\n",
  );
}

#[test]
fn partial_tuple_and_constructor_positions_keep_their_own_types() {
  expect(
    r#"
    fn pair<T>(a: T, b: T) -> (T, T) { (a, b) }
    fn same<T>(v: (T, T)) -> T { v.0 }
    fn mix<T, U>(pair: (T, U), a: T, b: U) -> (T, U) { pair }
    fn keep<T>(x: T) -> T { x }
    fn blank<T>() -> [T] { [] }
    multi fn measure(n: i32) -> int { int(n) }
    multi fn measure(n: bool) -> str { "ok" }

    fn main() {
      let one = pair(([], [1n]), (["a"], []));
      let two = pair(b: (["x"], 2), a: ([], 1n));
      let three = pair(([], measure(5)), (["s"], 7n));
      println(one, two, three);
      println(mix(([], []), ["a"], [4n]), same(([], [7])));
      let copies = pair(keep(blank()), ["x"]);
      let opts = pair(Option::None, Option::Some(42));
      let result = pair(Result::Ok(5), Result::Err("bad"));
      println(copies, opts.0.unwrap_or(4), opts.1.unwrap_or(4));
      println(result.0.unwrap_or(0), result.1.unwrap_or(0));
      let callbacks = pair(n => n + 1, (n: i32) => n + 2);
      println((callbacks.0)(10), (callbacks.1)(20));
    }
    "#,
    concat!(
      "(([], [1]), ([\"a\"], [])) (([], 1), ([\"x\"], 2)) (([], 5), ([\"s\"], 7))\n",
      "([], []) []\n",
      "([], [\"x\"]) 4 42\n",
      "5 0\n",
      "11 22\n",
    ),
  );
}

#[test]
fn callback_results_and_nested_arguments_share_only_missing_types() {
  expect(
    r#"
    fn load<T>(key: Option<T>, other: T) -> T { key.unwrap_or(other) }
    fn empty<T>() -> Option<T> { Option::None }
    fn item<T>(arg: T) -> T { load(empty(), arg) }
    fn project<T, U>(key: Option<U>, change: (T) => U, input: T) -> U {
      key.unwrap_or(change(input))
    }
    fn prefix<T>(x: Option<[T]>, y: [T]) -> [T] { x.unwrap_or(y) }
    fn hard<T>(f: (T) => i32, val: T) -> i32 { f(val) }
    fn mono<T>(f: (T) => [T], x: T) -> [T] { f(x) }
    fn first<T>(f: ([T]) => T, x: T) -> T { f([x]) }

    fn main() {
      let names = Option::None.prefix(["Ada"]);
      let cost: int = load(Option::None, 7);
      let word: bytearray = load(empty(), b"go");
      let title = project(Option::None, s => s.upper(), "lamp");
      println(names, cost + 1n, word.append(111).decode(), title);
      println(item(7n), item(true), item([5]));
      println(hard(t => t.len(), "goolang"), mono(n => [n], 8), first(xs => xs[0], 4));
      let doubled = project(input: 6, key: empty(), change: n => 2 * n);
      println(doubled);
    }
    "#,
    "[\"Ada\"] 8 goo LAMP\n7 true [5]\n7 [8] 4\n12\n",
  );
}

#[test]
fn captures_defaults_and_propagation_follow_written_order() {
  expect(
    r#"
    fn mark(label: str, n: i32) -> i32 { println(label); n }
    fn apply<T, U>(f: ([T]) => U, cost: i32 = mark("default", 1), xs: [T] = []) -> U {
      f(xs)
    }
    fn pick<T>(value: Option<T>, other: T) -> T { value.unwrap_or(other) }
    fn stop(arg: Option<i32>) -> Option<i32> {
      let answer = pick({ println("first"); Option::None }, { println("second"); arg? });
      println("body");
      Option::Some(answer)
    }

    fn main() {
      let mut factor = 3;
      let product = apply(
        f: { println("closure"); ns => ns.sum() * factor },
        xs: { factor = 7; [mark("input", 4)] },
      );
      println(product, factor);
      println(stop(Option::None).unwrap_or(0));
      println(stop(Option::Some(5)).unwrap_or(0));
    }
    "#,
    concat!(
      "closure\n",
      "input\n",
      "default\n",
      "12 7\n",
      "first\n",
      "second\n",
      "0\n",
      "first\n",
      "second\n",
      "body\n",
      "5\n",
    ),
  );
}

#[test]
fn incomplete_receivers_keep_method_priority_and_member_arguments() {
  expect(
    r#"
    enum Bin<T> { Missing, Value(T) }
    type Saved<T> = Bin<T>;
    impl<T> Bin<T> {
      fn get(self, other: T) -> T {
        match self { Bin::Value(v) => v, Bin::Missing => other, }
      }
      fn apply<U>(self, f: (T) => U, other: T) -> U { f(self.get(other)) }
    }
    struct Boxed<T> { rows: [T] }
    impl<T> Boxed<T> {
      fn append(self, rows: [T]) -> [T] { self.rows + rows }
    }
    fn get<T>(value: Bin<T>, other: T) -> str { "wrong" }
    fn main() {
      let a = Bin::Missing.get(41);
      let b = get(Saved::Missing, other: 42);
      let get = (s: str) => s.len();
      println(a, b, get("goo"), get(Bin::Missing, 43));
      println(Bin::Missing.apply(n => n + 1, 5));
      println(Saved::Missing.apply::<str>(n => str(n), other: 55));
      println(Boxed { rows: [] }.append([2n, 3]), append(Boxed { rows: [] }, ["ok"]));
    }
    "#,
    "41 42 3 43\n6\n55\n[2, 3] [\"ok\"]\n",
  );
}

#[test]
fn an_exiting_guard_narrows_only_inside_the_argument_being_previewed() {
  expect(
    r#"
    fn invoke<T, U>(f: (T) => U, input: T) -> U { f(input) }
    fn project(value: i32 | str) -> i32 {
      invoke(n => n + 1, {
        if value is str { return value.len(); }
        value
      })
    }
    fn measure(value: i32 | str) -> i32 {
      invoke(s => s.len(), {
        if value is str {} else { return value; }
        value
      })
    }
    fn main() {
      println(project(6), project("word"), measure(5), measure("abc"));
      let y = invoke(n => n * 2, {
        let option = Option::Some(21);
        let Option::Some(x) = option else { return; };
        x
      });
      println(y);
    }
    "#,
    "7 4 5 3\n42\n",
  );
}

#[test]
fn reordered_labels_keep_usable_integer_and_buffer_widths() {
  expect(
    r#"
    fn pair<T>(a: T, b: T) -> (T, T) { (a, b) }

    fn main() {
      let data: bytearray = b"go";
      let left = pair(b: (["s"], 1n), a: ([], 2));
      let right = pair(b: (["s"], 2), a: ([], 1n));
      let words = pair(b: (["s"], data), a: ([], b"hi"));
      let more = pair(b: (["s"], b"hi"), a: ([], data));
      println(left.0.1 << 40, right.1.1 << 40);
      let mut first = words.0.1;
      let mut next = more.1.1;
      first[0] = 72;
      next[1] = 97;
      println(first.decode(), next.decode());
      println(words.0.1.decode(), words.1.1.decode(), more.0.1.decode(), more.1.1.decode());
    }
    "#,
    "2199023255552 2199023255552\nHi ha\nhi go go hi\n",
  );
}

#[test]
fn annotations_in_wrapped_callbacks_keep_their_independent_result_widths() {
  expect(
    r#"
    enum Slot<T> { Empty, Some(T) }
    impl<T> Slot<T> {
      fn replace(self, value: T) -> T { value }
    }
    fn keep<T>(value: T) -> T { value }
    fn pair<T>(x: T, y: T) -> (T, T) { (x, y) }
    fn main() {
      let update = Slot::Some((n: i32) => int(n) + 1).replace((x: i32) => x + 1);
      let other = pair(keep((x: i32) => int(x) + 1), (n: i32) => n + 1);
      println(update(2147483647), (other.1)(2147483647));
    }
    "#,
    "2147483648 2147483648\n",
  );
}
