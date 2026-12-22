use super::expect;

#[test]
fn union_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0028-union-context.md"));
}

#[test]
fn alias_templates_select_unique_members_and_keep_argument_order() {
  expect(
    r#"
    struct Pair<A, B> { left: A, right: B }
    type Same<T> = Pair<T, T>;
    type Named<T> = Pair<str, T>;
    type Both = Pair<str, int> | Pair<bytearray, bytearray> | None;
    type Fallible<T> = Result<T, str>;
    fn mark(n: i32) -> i32 { print(n); n }
    fn choose(flag: bool) -> Both {
      if flag {
        Same { right: b"r", left: b"l" }
      } else {
        Named { left: "total", right: 42 }
      }
    }
    fn take(x: Fallible<int> | Result<bool, int> | None) -> str {
      if let (Fallible::Ok(n): Fallible<int>) = x { str(n) } else { "-" }
    }
    fn main() {
      println(choose(true), choose(false), take(Fallible::Ok(7)));
      let item: Pair<i32, i32> | None = Pair { right: mark(1), left: mark(2) };
      println("=", item);
      let nested: Option<bytearray> | None = Option::Some(b"goo");
      println(nested);
    }
    "#,
    concat!(
      "Pair { left: bytearray(b'l'), right: bytearray(b'r') } Pair { left: \"total\", right: 42 } 7\n",
      "12= Pair { left: 2, right: 1 }\nOption::Some(bytearray(b'goo'))\n",
    ),
  );
}

#[test]
fn structural_literals_and_comprehensions_receive_element_context() {
  expect(
    r#"
    fn main() {
      let lists: [int] | None = [1, 2];
      let pairs: (int, bytearray) | (str,) | None = (3, b"ok");
      let dicts: dict<str, Option<int>> | None = {"x": Option::None};
      let frozen: frozenset<int> | None = {7, 8};
      println(lists, pairs, dicts, frozen);
      let xs: [Option<str>] | None = [Option::None for i in 0..2];
      let ys: dict<int, bytearray> | None = {int(i): b"a" for i in 0..2};
      let zs: frozenset<int> | None = {1 for i in 0..2};
      println(xs, ys, zs);
      let many: [dict<str, [int] | None> | None] = [{}, {"scores": []}, None];
      println(many);
    }
    "#,
    concat!(
      "[1, 2] (3, bytearray(b'ok')) {\"x\": Option::None} frozenset({7, 8})\n",
      "[Option::None, Option::None] {0: bytearray(b'a'), 1: bytearray(b'a')} frozenset({1,})\n",
      "[None, {\"scores\": []}, None]\n",
    ),
  );
}

#[test]
fn collection_constructor_names_and_unit_braces_select_the_intended_type() {
  expect(
    r#"
    type Tables = dict<str, [int]> | set<str> | frozenset<str> | [bytearray] | None;
    fn main() {
      let tables: [Tables] = [list(), dict(), set(), frozenset(), {}, [], list([b"hi"])];
      let block: dict<int, bool> | () = {};
      let empty: dict<int, bool> | () = dict();
      println(tables, block, empty);
      let set_value: set<i32> | frozenset<i32> = {9,};
      println(set_value);
    }
    "#,
    "[[], {}, set(), frozenset(), None, [], [bytearray(b'hi')]] None {}\n{9,}\n",
  );
}

#[test]
fn callback_arity_and_omitted_type_arguments_respect_union_context() {
  expect(
    r#"
    type Callback = ((int) => bytearray) | (() => str) | None;
    fn use_it(f: Callback) -> str {
      match f {
        g: (int) => bytearray => g(42).decode(),
        g: () => str => g(),
        None => "empty",
      }
    }
    fn main() {
      let fallback = "tea";
      println(use_it(n => { if n == 42 { return b"ok"; } b"bad" }), use_it(() => fallback));
      let aliased: i32 | Option<i32> | None = Option::None;
      let a: Option<i32> | Option<str> = Option::Some("tea");
      let b: Option<str> | Option<i32> = Option::<i32>::None;
      let c: [int] | [i32] = [7];
      let d: [int] | [i32] = list::<int>();
      println(aliased, a, b is Option<i32>, c is [i32], d is [int]);
    }
    "#,
    "ok tea\nOption::None Option::Some(\"tea\") true true true\n",
  );
}

#[test]
fn related_literals_guide() {
  super::expect_guide(include_str!("../../rfcs/0029-related-literals.md"));
}

#[test]
fn complementary_constructors_use_concrete_generic_parameters_and_aliases() {
  expect(
    r#"
    type Outcome<A, B> = Result<B, A>;
    enum Reply<T, E> { Accept(T), Reject(E), Wait }
    fn replies<T>(item: T) -> [Reply<T, str>] {
      let rows = [Reply::Wait, Reply::Reject("no"), Reply::Accept(item)];
      rows
    }
    fn options<T>(item: T) -> [Option<T>] {
      let values = [Option::None, Option::Some(item)];
      values
    }
    fn main() {
      let results = [Outcome::Err("bad"), Outcome::Ok(3n)];
      let reversed = [Outcome::Ok(3n), Outcome::Err("bad")];
      let nested = [(Option::None, []), (Option::Some("ok"), [4n])];
      let map = {"miss": Result::Err("oops"), "hit": Result::Ok(3)};
      println(results, reversed);
      println(nested, map);
      println(replies(9), options(b"hey"));
    }
    "#,
    concat!(
      "[Result::Err(\"bad\"), Result::Ok(3)] [Result::Ok(3), Result::Err(\"bad\")]\n",
      "[(Option::None, []), (Option::Some(\"ok\"), [4])] {\"miss\": Result::Err(\"oops\"), \"hit\": Result::Ok(3)}\n",
      "[Reply::Wait, Reply::Reject(\"no\"), Reply::Accept(9)] [Option::None, Option::Some(b'hey')]\n",
    ),
  );
}

#[test]
fn repeated_data_fields_fill_empty_values_in_source_order() {
  expect(
    r#"
    struct Batch<T> { sample: T, items: [T] }
    struct Pair<T, U> { first: T, second: U }
    type Same<T> = Pair<T, T>;
    enum Window<T> { Range(T, T) }
    fn note(n: i32) -> i32 { print(n); n }
    fn main() {
      let b = Batch { items: [], sample: note(1) };
      let c = Same { second: Option::None, first: Option::Some(note(2)) };
      let d = Window::Range(Result::Ok(note(3)), Result::Err(note(4)));
      println("=", b, c, d);
      let a = [Result::Err(note(5)), Result::Ok(note(6)), Result::Ok(note(7))];
      println("=", a);
    }
    "#,
    concat!(
      "1234= Batch { sample: 1, items: [] } Pair { first: Option::Some(2), second: Option::None } ",
      "Window::Range(Result::Ok(3), Result::Err(4))\n",
      "567= [Result::Err(5), Result::Ok(6), Result::Ok(7)]\n",
    ),
  );
}

#[test]
fn peer_evidence_observes_pattern_shadowing_and_union_narrowing() {
  expect(
    r#"
    fn unpack(v: Option<int>) -> Result<int, str> {
      let n = "outer";
      let x = if let Option::Some(n) = v { Result::Ok(n) } else { Result::Err(n) };
      x
    }
    fn split(v: str | int) -> Result<int, str> {
      let x = if v is int { Result::Ok(v) } else { Result::Err(v) };
      x
    }
    enum Message { Left(int), Right(int), Fail(str) }
    fn read(v: Message) -> Result<int, str> {
      let n = true;
      let x = match v {
        Message::Left(n) | Message::Right(n) => Result::Ok(n),
        Message::Fail(n) => Result::Err(n),
      };
      x
    }
    fn main() {
      println(unpack(Option::Some(11n)), unpack(Option::None), split(9n), split("oops"));
      println(read(Message::Left(22n)), read(Message::Right(33n)), read(Message::Fail("bad")));
    }
    "#,
    concat!(
      "Result::Ok(11) Result::Err(\"outer\") Result::Ok(9) Result::Err(\"oops\")\n",
      "Result::Ok(22) Result::Ok(33) Result::Err(\"bad\")\n",
    ),
  );
}

#[test]
fn selection_and_guards_run_only_after_type_inference() {
  expect(
    r#"
    fn note(n: i32) -> i32 { print(n); n }
    fn main() {
      let values = if note(1) == 1 { [] } else { [note(9)] };
      let outcome = match note(2) {
        2 if note(3) == 3 => Result::Ok(note(4)),
        _ => Result::Err(note(8)),
      };
      let empty = [list(), [note(5)]];
      let tables = [{}, {"x": [note(6)]}];
      println("=", values, outcome, empty, tables);
    }
    "#,
    "123456= [] Result::Ok(4) [[], [5]] [{}, {\"x\": [6]}]\n",
  );
}

#[test]
fn peer_evidence_crosses_nested_literals_calls_and_early_exits() {
  expect(
    r#"
    struct Item { count: int }
    fn id<T>(x: T) -> T { x }
    fn main() {
      let nested = [[], [Option::None, Option::Some(3)]];
      let tables = [dict(), {"x": Result::Ok(3), "y": Result::Err("bad")}];
      let y = if false { [] } else if true { [1] } else { [3] };
      let z = match 1 { 0 => { return; }, 1 => Option::None, _ => Option::Some(4) };
      println(nested, tables, y, z);
      let item = Item { count: 10 };
      let a = [Option::None, [1].get(0), Option::Some(-2147483648)];
      let b = [Option::None, Option::Some(item.count + 1), Option::Some(id::<int>(5))];
      let c = [list(), list::<int>(), [2n]];
      let d = [Result::Ok("cat".len()), Result::Err(-1)];
      let e = [Option::None, Option::Some([9][0])];
      println(a, b, c, d, e);
    }
    "#,
    concat!(
      "[[], [Option::None, Option::Some(3)]] [{}, {\"x\": Result::Ok(3), \"y\": Result::Err(\"bad\")}] [1] Option::None\n",
      "[Option::None, Option::Some(1), Option::Some(-2147483648)] ",
      "[Option::None, Option::Some(11), Option::Some(5)] [[], [], [2]] ",
      "[Result::Ok(3), Result::Err(-1)] [Option::None, Option::Some(9)]\n",
    ),
  );
}
