use super::expect;

#[test]
fn type_parameter_defaults_guide() {
  super::expect_guide(include_str!("../../rfcs/0139-type-parameter-defaults.md"));
}

#[test]
fn later_defaults_see_earlier_arguments_and_overrides() {
  expect(
    r#"
    struct Entry<K, V = K, S = [V]> { key: K, value: V, notes: S }

    impl<K, V, S> Entry<K, V, S> {
      fn make(key: K, value: V, notes: S) -> Self { Self { key, value, notes } }
      fn notes(self) -> S { self.notes }
    }

    fn main() {
      let a: Entry<i32> = Entry { key: 9, value: 7, notes: [] };
      let b = Entry::<_, str> { key: "hi", value: "X", notes: ["B"] };
      let c = Entry::<_>::make(12, 8, []);
      let d = Entry::<_> { key: 99, ..a };
      let f: (str, str, [str]) => Entry<str> = Entry::<_>::make;
      println(a.value, b.notes(), c.value, d.key, f("k", "v", []).notes());
    }
    "#,
    "7 [\"B\"] 8 99 []\n",
  );
}

#[test]
fn type_names_can_omit_every_parameter_in_annotations() {
  expect(
    r#"
    enum Event<T = str, E = T> { Data(T), Error(E), Done }

    fn accept(x: Event) -> str {
      match x { Event::Data(s) | Event::Error(s) => s, Event::Done => "end" }
    }

    fn main() {
      let e: Event = Event::Data("ok");
      let a = Event::<i32>::Data(1);
      let b = Event::<_>::Error("hey");
      let c = [Event::Data(7), Event::Error(true)];
      println(accept(e), a, b, c);
    }
    "#,
    "ok Event::Data(1) Event::Error(\"hey\") [Event::Data(7), Event::Error(true)]\n",
  );
}

#[test]
fn partial_application_skips_the_supplied_prefix_in_a_cycle() {
  expect(
    r#"
    struct A<K = B, V = i32> { first: K, second: V }
    struct B<X = A<i32>> { item: X }

    fn main() {
      let b: B = B { item: A { first: 1, second: 2 } };
      let a: A = A { first: b, second: 3 };
      println(a.first.item.second, a.second);
    }
    "#,
    "2 3\n",
  );
}

#[test]
fn explicit_arguments_end_an_otherwise_recursive_default() {
  expect(
    r#"
    struct Node<T = Node<str>> { item: T }
    type Root<T = Start<i32>> = T;
    type Start<T = Root> = [T];

    fn main() {
      let node: Node = Node { item: Node { item: "ok" } };
      let x: Root = [2];
      let y: Start = [[1], [3]];
      println(node.item.item, x, y);
    }
    "#,
    "ok [2] [[1], [3]]\n",
  );
}

#[test]
fn aliases_with_reordered_fields_preserve_owner_and_method_slots() {
  expect(
    r#"
    struct Pair<A, B> { left: A, right: B }
    type Flipped<K, V = [K]> = Pair<V, K>;

    impl<A, B> Pair<A, B> {
      fn make(left: A, right: B) -> Self { Self { left, right } }
      fn carry<C>(self, info: C) -> (B, A, C) { (self.right, self.left, info) }
    }

    fn main() {
      let item = Flipped::<_>::make([1, 2], 7);
      let pack: (Flipped<i32>, str) => (i32, [i32], str) = Flipped::<_>::carry::<str>;
      let back = Flipped::<str, _>::make(true, "end");
      let Pair { left, right } = back;
      println(pack(item, "hi"), left, right);
    }
    "#,
    "(7, [1, 2], \"hi\") true end\n",
  );
}

#[test]
fn type_defaults_and_placeholders_make_independent_choices() {
  expect(
    r#"
    type Reply<T, E = str> = Result<T, E>;
    struct Entry<K, V = K> { key: K, value: V }

    fn main() {
      let data = Reply::<_>::Ok(4);
      let replies = [Reply::Ok(1), Reply::Err(false)];
      let changed = Entry::<_, _> { key: 3, value: "three" };
      let earlier = Entry { key: 2, value: true };
      println(data, replies, changed.value, earlier.value);
    }
    "#,
    "Result::Ok(4) [Result::Ok(1), Result::Err(false)] three true\n",
  );
}

#[test]
fn dictionary_aliases_use_short_owner_paths_and_typed_keys() {
  expect(
    r#"
    type Table<K, V = K> = dict<K, V>;
    type Index<K = str, V = Option<K>> = dict<K, V>;

    fn main() {
      let labels = Table::<str>::fromkeys(["a", "b"], "hi");
      let ids = Table::<_>::fromkeys([3, 4], 8);
      let by_key: Index = {"a": Option::None};
      let words: ([str], str) => Table<str> = Table::<str>::fromkeys;
      println(labels["a"], ids[4], by_key["a"], words(["a"], "go")["a"]);
    }
    "#,
    "hi 8 Option::None go\n",
  );
}

#[test]
fn defaults_supply_context_to_binary_and_numeric_literals() {
  expect(
    r#"
    type Bounds<T = int, U = T> = (T, U);
    struct Frame<T, B = bytearray> { id: T, payload: B }

    fn main() {
      let x: Bounds = (1 << 64, 2);
      let frame = Frame::<_> { id: 3, payload: b"raw" };
      let copy = Frame::<_, _> { id: 3, payload: b"raw" };
      println(x, frame.payload, copy.payload);
    }
    "#,
    "(18446744073709551616, 2) bytearray(b'raw') b'raw'\n",
  );
}

#[test]
fn union_members_and_callback_types_expand_after_specialization() {
  expect(
    r#"
    type Reply<T, E = T | None> = Result<T, E>;
    type Handler<T = str, V = [T]> = (T) => V;
    type Bundle<T = i32, F = Handler<T>> = (T, F);

    fn main() {
      let empty: Reply<i32> = Reply::Err(None);
      let render: Handler = x => [x, x];
      let (step, run): Bundle = (5, x => [x, x + 1]);
      println(empty, render("x"), run(step));
    }
    "#,
    "Result::Err(None) [\"x\", \"x\"] [5, 6]\n",
  );
}

#[test]
fn shorthand_types_flow_through_call_defaults_and_uniform_calls() {
  expect(
    r#"
    type Read<T, E = str> = Result<T, E>;
    type Parse<A = i32, B = Read<A>> = (A) => B;

    fn read(n: i32) -> Read<i32> { Read::Ok(n + 1) }
    fn next(x: i32, using read: Parse, y: Read<i32> = x.read()) -> Read<i32> { y }

    fn main() {
      println(next(7), 7.next(read: n => Read::Err("stopped")));
    }
    "#,
    "Result::Ok(8) Result::Err(\"stopped\")\n",
  );
}
