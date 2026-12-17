use super::expect;

#[test]
fn prelude_callbacks_guide() {
  super::expect_guide(include_str!("../../rfcs/0111-prelude-callbacks.md"));
}

#[test]
fn generic_arguments_defaults_and_shared_overload_inputs_select_the_operation() {
  expect(
    r#"
    fn apply<A, B>(x: A, f: (A) => B) -> B { f(x) }
    fn run<A, B>(f: (A) => B, x: A) -> B { f(x) }
    fn read<A, B>(x: Option<B>, f: (A) => B, a: A) -> B { x.unwrap_or(f(a)) }
    fn count<T>(xs: [T], width: ([T]) => i32 = len) -> i32 { width(xs) }

    multi fn pick(f: (i32) => str, x: i32) -> str { f(x) }
    multi fn pick(f: (i32) => str, b: bool) -> str { f(12) }

    struct Other {}
    impl Other {
      fn read(self) {}
      fn run(self) {}
      fn apply(self) {}
      fn len(self) {}
      fn pick(self) {}
    }

    fn main() {
      println(apply("月", len), run(len, b"abc"), apply(f: int, x: "16"));
      println(read(Option::None, sum, [4n, 7n]), read(Option::None, repr, [1, 2]));
      let data: bytearray = b"hi";
      println(read(Option::None, tobytes, data), read(Option::None, decode, data));
      println(count([false, true]), count([4, 5], sum));
      println(pick(str, true), repr.pick(9), pick({ ascii }, 5));
    }
    "#,
    concat!("1 3 16\n", "11 [1, 2]\n", "b'hi' hi\n", "2 9\n", "12 9 5\n",),
  );
}

#[test]
fn a_callback_result_can_give_an_earlier_argument_its_type() {
  expect(
    r#"
    fn with_two<A, B, R>(fallback: Option<R>, f: (A, B) => R, a: A, b: B) -> R {
      fallback.unwrap_or(f(a, b))
    }

    fn share<T>(x: Option<T>, y: T) -> T { x.unwrap_or(y) }

    fn main() {
      println(with_two(Option::None, floor_div, 7, -3));
      println(with_two(Option::None, add, set([2]), 1));
      println(with_two(Option::None, remove, {"b": 2}, "b"));
      println(share(Option::None, [b"go", b"up"].map(decode)));
      let pairs: [Option<i32>] = [[3], []].map(first);
      println(pairs, pairs.map(is_some));
    }
    "#,
    concat!(
      "-3\n",
      "{1, 2}\n",
      "{}\n",
      "[\"go\", \"up\"]\n",
      "[Option::Some(3), Option::None] [true, false]\n",
    ),
  );
}

#[test]
fn a_bare_name_and_a_call_with_a_receiver_have_distinct_lookup_rules() {
  expect(
    r##"
    struct Card { code: i32 }

    impl Card {
      fn str(self) -> str { "card" }
      fn sum(self) -> i32 { self.code }
    }

    fn sum(card: Card) -> i32 { card.code + 100 }

    fn main() {
      let c = Card { code: 7 };
      println(sum(c), c.sum(), [c].map(sum), [c].map(Card::sum));
      println(str(c), c.str(), [c].map(str), [c].map(Card::str));
      let str = (x: Card) => f"#{x.code}";
      println(str(c), [c].map(str), [c].map(x => str(x)));
      let len = (s: str) => 44;
      println(["a", "β"].map(len), "ab".len());
    }
    "##,
    concat!(
      "7 7 [107] [7]\n",
      "card card [\"Card { code: 7 }\"] [\"card\"]\n",
      "card [\"#7\"] [\"card\"]\n",
      "[44, 44] 44\n",
    ),
  );
}

#[test]
fn callback_types_flow_through_lookups_unions_branches_and_record_fields() {
  expect(
    r#"
    type Size = (str) => i32;
    type Key = (str) => str;
    struct Policy { key: Key, count: Size }

    fn choose(b: bool) -> Key {
      match b {
        true => upper,
        false => { lower },
      }
    }

    fn main() {
      let policy = Policy { key: choose(true), count: len };
      let options: [Key] = [upper, lower, swapcase];
      let w: Size = dict::fromkeys("AB", len)["A"];
      let f: Size = (len, 1).0;
      let g: bool | Size = len;
      if g is Size {
        println(w("茶"), g("go"), f("💡"), policy.count("leo"));
      };
      println(policy.key("go"), options[2]("Go"), ["A"].map(loop { break lower; }));
      println(["Yes", "No"].map(if true { upper } else { lower }));
    }
    "#,
    concat!("1 2 1 3\n", "GO gO [\"a\"]\n", "[\"YES\", \"NO\"]\n",),
  );
}

#[test]
fn collection_operations_and_constructors_accept_concrete_signatures() {
  expect(
    r#"
    fn main() {
      let transform: ([str], (str) => int) => [int] = map;
      let order: ([str], (str) => i32) => [str] = sorted_by;
      let parse: (str, i32) => int = int;
      let pair: (str, bytes) => [(str, i32)] = zip;
      let span: (i32, i32) => range = range;
      let fresh: () => [i32] = list;
      let words: () => [str] = list;
      let empty: () => str = str;
      println(transform(["42", "18"], int), order(["three", "β", "x"], len));
      println(parse("FF", 16), pair("αβ", b"go"), span(2, 4));
      println(fresh().append(7), fresh(), words().append("hi"), empty().len());
    }
    "#,
    concat!(
      "[42, 18] [\"β\", \"x\", \"three\"]\n",
      "255 [(\"α\", 103), (\"β\", 111)] range(2, 4)\n",
      "[7] [] [\"hi\"] 0\n",
    ),
  );
}

#[test]
fn only_invocation_runs_the_operation_and_argument_effects_stay_in_order() {
  expect(
    r#"
    fn mark(text: str) -> str { println(text); text }

    fn main() {
      let log: (str, str) => () = println;
      let parse: (str) => int = int;
      let emit: (str) => () = println;
      let verify: (bool) => () = assert;
      let saved = () => parse("70") + 2;
      println(list::<str>().map(int));
      log(mark("first"), mark("second"));
      let ignored = ["one", "two"].map(emit);
      verify(ignored.len() == 2);
      println(saved());
    }
    "#,
    concat!(
      "[]\n",
      "first\n",
      "second\n",
      "first second\n",
      "one\n",
      "two\n",
      "72\n",
    ),
  );
}

#[test]
fn conversions_keep_their_result_types_and_buffer_snapshots() {
  expect(
    r#"
    fn main() {
      let mut a: bytearray = b"Go";
      let snapshots = [a].map(memoryview).map(tobytes);
      let copies = [a].map(upper);
      a[0] = 90;
      println(a, snapshots, copies, copies.map(decode));
      println(["go", "月"].filter(isalpha).map(encode).map(len));
      println([1, 2].map(as_integer_ratio), ["a\tb"].map(expandtabs));
      println([[1, 2], [3, 4]].map(reversed), [{1: "one"}].map(values));
    }
    "#,
    concat!(
      "bytearray(b'Zo') [b'Go'] [bytearray(b'GO')] [\"GO\"]\n",
      "[2, 3]\n",
      "[(1, 1), (2, 1)] [\"a       b\"]\n",
      "[[2, 1], [4, 3]] [[\"one\"]]\n",
    ),
  );
}
