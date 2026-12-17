use super::expect;

#[test]
fn qualified_callbacks_guide() {
  super::expect_guide(include_str!("../../rfcs/0112-qualified-callbacks.md"));
}

#[test]
fn hex_decoders_use_the_owner_type_and_the_selected_input() {
  expect(
    r#"
    type Packet = bytes;
    type Sample = float;
    type Number = int;
    type Reader = (str) => bytes;

    fn parse(text: str, decode: Reader = Packet::fromhex) -> bytes { decode(text) }
    fn reader() -> Reader { Packet::fromhex }

    fn main() {
      let f: Reader | bool = bytes::fromhex;
      if f is Reader { println(f("61"), parse("62"), reader()("63")); };
      let fields = ["41", "43"];
      println(fields.map(Packet::fromhex).map(Number::from_bytes));
      println(["1.8p1", "-0"].map(Sample::fromhex));
      let sources: [bytearray] = [b"4142", b"4344"];
      let windows = sources.map(memoryview);
      println(windows.map(Packet::fromhex), windows.map(bytearray::fromhex));
      let parsers: [Reader] = [Packet::fromhex, encode];
      println(parsers[0]("41"), parsers[1]("41"));
    }
    "#,
    concat!(
      "b'a' b'b' b'c'\n",
      "[65, 67]\n",
      "[3.0, -0.0]\n",
      "[b'AB', b'CD'] [bytearray(b'AB'), bytearray(b'CD')]\n",
      "b'A' b'41'\n",
    ),
  );
}

#[test]
fn specialized_collection_constructors_keep_their_element_types() {
  expect(
    r#"
    fn collect<T>(xs: [[T]]) -> [[T]] { xs.map(list::<T>) }
    fn main() {
      let fresh: () => [int] = list::<int>;
      let blank: () => dict<str, int> = dict::<str, int>;
      println(fresh().append(3), fresh(), blank().insert("x", 7), blank());
      println(["ab", "cc"].map(set::<str>), ["a", "b"].map(frozenset::<str>));
      let rows = [[("hi", 2), ("hi", 3)], [("to", 5)]];
      println(rows.map(dict::<str, i32>), collect([[true, false], []]));
      let words: [(str) => [str]] = [list::<str>, list];
      println(words[0]("a月"), words[1]("☀"));
    }
    "#,
    concat!(
      "[3] [] {\"x\": 7} {}\n",
      "[{\"a\", \"b\"}, {\"c\",}] [frozenset({\"a\",}), frozenset({\"b\",})]\n",
      "[{\"hi\": 3}, {\"to\": 5}] [[true, false], []]\n",
      "[\"a\", \"月\"] [\"☀\"]\n",
    ),
  );
}

#[test]
fn dictionary_aliases_can_fix_repeat_and_reorder_type_arguments() {
  expect(
    r#"
    type Rows<T> = dict<str, [T]>;
    type Same<T> = dict<T, T>;
    type Swap<V, K> = dict<K, V>;
    type Empty<T> = dict<str, T | None>;
    type Size = (str) => i32;

    fn main() {
      let rows: (str, [int]) => Rows<int> = Rows::fromkeys;
      let ids: ([i32], i32) => Same<i32> = Same::<i32>::fromkeys;
      let swapped: (str, i32) => dict<str, i32> = Swap::<i32, str>::fromkeys;
      let blank: (str) => Empty<int> = Empty::<int>::fromkeys;
      let make: (str, Size) => dict<str, Size> = dict::fromkeys;
      println(rows("abc", []), ids([2, 1], 4));
      println(swapped("xy", 6), blank("abc"), make("go", len)["g"]("hello"));
      println(["ab", "cb"].map(dict::fromkeys));
    }
    "#,
    concat!(
      "{\"a\": [], \"b\": [], \"c\": []} {2: 4, 1: 4}\n",
      "{\"x\": 6, \"y\": 6} {\"a\": None, \"b\": None, \"c\": None} 5\n",
      "[{\"a\": None, \"b\": None}, {\"c\": None, \"b\": None}]\n",
    ),
  );
}

#[test]
fn callback_results_and_later_arguments_constrain_generic_calls() {
  expect(
    r#"
    type Table<T> = dict<str, T>;
    fn read<A, B>(x: Option<B>, f: (A) => B, a: A) -> B { x.unwrap_or(f(a)) }
    fn run<A, B>(f: (A) => B, a: A) -> B { f(a) }
    fn apply<A, B>(a: A, f: (A) => B) -> B { f(a) }
    fn build<T>(item: T) -> Table<T> {
      let g: (str, T) => Table<T> = Table::<T>::fromkeys;
      g("ab", item)
    }

    multi fn show(f: (str) => bytes, i: i32) -> bytes { f("41") }
    multi fn show(f: (str) => bytes, flag: bool) -> bytes { f("42") }
    struct Other {}
    impl Other {
      fn run(self) {}
      fn show(self) {}
      fn apply(self) {}
      fn fromhex(self) -> bool { false }
    }

    fn main() {
      println(read(Option::None, bytes::fromhex, "41"), read(Option::None, int::from_bytes, b"9"));
      println(read(Option::None, list::<str>, "天气"), read(Option::None, dict::fromkeys, "aa"));
      println(run(float::fromhex, "1p3"), apply(f: bytearray::fromhex, a: "61"));
      println(show(bytes::fromhex, true), bytes::fromhex.show(5), build([7]));
    }
    "#,
    concat!(
      "b'A' 57\n",
      "[\"天\", \"气\"] {\"a\": None}\n",
      "8.0 bytearray(b'a')\n",
      "b'B' b'A' {\"a\": [7], \"b\": [7]}\n",
    ),
  );
}

#[test]
fn translation_tables_distinguish_text_and_binary_inputs() {
  expect(
    r#"
    fn main() {
      let make: (str, str, str) => dict<i32, str> = str::maketrans;
      let binary: (bytes, bytes) => bytes = bytes::maketrans;
      let mixed: (memoryview, bytearray) => bytes = bytearray::maketrans;
      let letters = [{"a": "月"}].map(str::maketrans);
      println("abc".translate(letters[0]), "abc".translate(make("a", "A", "b")));
      println(b"abc".translate(binary(b"a", b"A")));
      println(b"abc".translate(mixed(b"_b".memoryview()[1..], b"B")));
    }
    "#,
    concat!("月bc Ac\n", "b'Abc'\n", "b'aBc'\n",),
  );
}

#[test]
fn conversion_waits_for_invocation_and_evaluates_each_input_once() {
  expect(
    r#"
    fn source() -> bytes { println("data"); b"\xff\x00" }
    fn order() -> str { println("order"); "little" }
    fn signed() -> bool { println("signed"); true }
    fn main() {
      let read: (bytes, str, bool) => int = int::from_bytes;
      let hex: (str) => bytes = bytes::fromhex;
      println("saved");
      println(read(source(), order(), signed()));
      let selected: (str) => bytes = if false { hex } else { encode };
      println(selected("invalid"), list::<str>().map(bytes::fromhex));
      let mut text: bytearray = b"AF";
      let load = () => bytearray::fromhex(text);
      text[0] = 49;
      println(load(), bytearray::fromhex(text));
    }
    "#,
    concat!(
      "saved\n",
      "data\n",
      "order\n",
      "signed\n",
      "255\n",
      "b'invalid' []\n",
      "bytearray(b'\\xaf') bytearray(b'\\x1f')\n",
    ),
  );
}

#[test]
fn invalid_data_only_fails_when_the_saved_function_runs() {
  for (binding, input) in [
    ("(str) => bytes = bytes::fromhex", r#""f""#),
    ("(str) => bytearray = bytearray::fromhex", r#""z9""#),
    ("(str) => float = float::fromhex", r#""0x.""#),
    ("([i32]) => int = int::from_bytes", "[256]"),
    (
      "(bytes, str) => int = int::from_bytes",
      r#"b"", "sideways""#,
    ),
    (
      "(str, str) => dict<i32, str> = str::maketrans",
      r#""ab", "x""#,
    ),
    ("(bytes, bytes) => bytes = bytes::maketrans", r#"b"x", b"""#),
  ] {
    let src = format!(
      r#"fn main() {{
        let read: {binding};
        print("ready");
        read({input});
        print("finished");
      }}"#
    );
    for output in super::run(&src) {
      assert!(!output.status.success(), "{binding}");
      assert_eq!(output.stdout, b"ready", "{binding}");
    }
  }
}
