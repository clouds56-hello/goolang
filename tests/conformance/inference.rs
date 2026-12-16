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
      "[{}, {\"scores\": []}, None]\n",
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
    "[[], {}, set(), frozenset(), {}, [], [bytearray(b'hi')]] () {}\n{9,}\n",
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
