use super::{expect, run};

#[test]
fn append_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0096_append_context.md"));
}

#[test]
fn append_receives_type_information_from_results_rows_and_callbacks() {
  expect(
    r#"
    type Wide = int;
    type Bytes = bytearray;
    fn keep<T>(value: T) -> T { value }
    fn give<T>(make: () => T) -> T { make() }
    fn select(items: [Wide]) -> Wide { items.sum() }
    multi fn wide(items: [int]) -> bool { true }
    multi fn wide(items: [i32]) -> bool { false }
    multi fn source(x: i32) -> [int] { [int(x)] }
    multi fn source(x: str) -> str { x }
    fn main() {
      let days: [Wide] = [1].append(2).append(3);
      let names: [str] = list().append("Ann");
      let rows = [[], []].append(source(4));
      let pairs = zip([], [1n]).append(("x", 2));
      let queues = [{"a": []}].append({"b": [1]});
      let masks = [set()].append({1, 2});
      let records = [Option::None].append(Option::Some(5));
      println(days, names, rows, pairs);
      println(queues, masks, records);

      let extra: [int] | str = keep([]).append(2);
      let many: [int] | [i32] = [3].append(4);
      let both: [i32 | str] = append([1], "t");
      let steps: [(int) => int] = [].append(x => x + 2);
      let read = [].append((n: i32) => n * 3);
      let empty: [[str]] = append([], []);
      println(extra is [int], many is [i32], both, steps[0](3), read[0](2), empty);
      println(wide([1].append(2)), [].append(1n).wide(), select([1].append(2)));

      let nodes: [Bytes] = give(() => [b"a"]).append(b"b" + b"c");
      let choices = list().append(b"x");
      let nested = [].append([]).append(["last"]);
      let projected = {1: []}.values().append([3]);
      println(nodes, choices, nested, projected);
    }
    "#,
    concat!(
      "[1, 2, 3] [\"Ann\"] [[], [], [4]] [(\"x\", 2)]\n",
      "[{\"a\": []}, {\"b\": [1]}] [set(), {1, 2}] [Option::None, Option::Some(5)]\n",
      "true true [1, \"t\"] 5 6 [[]]\n",
      "false true 3\n",
      "[bytearray(b'a'), bytearray(b'bc')] [b'x'] [[], [\"last\"]] [[], [3]]\n",
    ),
  );
}

#[test]
fn append_and_with_byte_select_array_literals_but_keep_the_bytes_default() {
  expect(
    r#"
    type Blob = bytearray;
    fn keep<T>(x: T) -> T { x }
    fn give<T>(make: () => T) -> T { make() }
    multi fn kind(data: bytearray) -> str { "array" }
    multi fn kind(data: bytes) -> str { "bytes" }
    fn main() {
      let mut word = b"goo".append(100);
      let mark = word.memoryview();
      word[0] = 71;
      let tail = append(keep(b"\x00"), 255);
      let head = (2 * b"go" + b"o!".memoryview()[..1]).with_byte(0, 71);
      let body: Blob | bytes = give(() => b"tea").with_byte(0, 112);
      let tag = (if word.len() > 1 { b"<" } else { b"[" }).append(62);
      let line = (loop { break b"go"; }).append(111);
      println(word.decode(), mark.decode(), mark.readonly, tail.hex(), head.decode());
      println(kind(b"go"), kind(word), kind(b"x".append(121)), body, tag, line);
    }
    "#,
    "Good good false 00ff Gogoo\nbytes array array bytearray(b'pea') bytearray(b'<>') bytearray(b'goo')\n",
  );
}

#[test]
fn append_runs_the_saved_argument_after_the_receiver_once() {
  expect(
    r#"
    multi fn choose(n: i32) -> i32 { print("C"); n + 1 }
    multi fn choose(n: str) -> str { n }
    fn stop(k: i32) -> [i32] {
      { print("L"); if k == 1 { return [10]; }; [] }
        .append({ print("R"); if k == 2 { return [20]; }; choose(k) })
    }
    fn lift(v: Option<i32>) -> Option<[i32]> {
      Option::Some([].append(v?))
    }
    fn main() {
      let mut n = 1;
      let rows = append({ print("A"); n = 5; [] }, { print("B"); n += 2; choose(n) });
      println(rows, n);
      let mut words = ["a"];
      let old = words;
      words = { print("D"); words }.append({ print("E"); words = []; "b" });
      println(old, words);

      let mut data = b"g".append(111);
      let saved = () => data;
      let view = memoryview(data);
      data = with_byte(
        { print("F"); data },
        { print("G"); data = b".."; 0 },
        { print("H"); 71 },
      ).append(33);
      println(data.decode(), saved().decode(), view.decode(), view.readonly);
      println(stop(1), stop(2), stop(3));
      println(lift(Option::None), lift(Option::Some(7)));
    }
    "#,
    concat!(
      "ABC[8] 7\n",
      "DE[\"a\"] [\"a\", \"b\"]\n",
      "FGHGo! go go false\n",
      "LLRLRC[10] [20] [4]\n",
      "Option::None Option::Some([7])\n",
    ),
  );
}

#[test]
fn append_resolves_methods_fields_and_bindings_before_builtin_hints() {
  expect(
    r#"
    struct Tape { code: i32 }
    impl Tape {
      fn append(self, n: i32 = 2) -> [int] { [int(self.code + n)] }
      fn with_byte(self) -> bytearray { b"g" }
    }
    struct Overlay { append: (i32) => [str], with_byte: () => bytearray }
    fn keep<T>(value: T) -> T { value }
    multi fn pick(n: i32) -> Tape { Tape { code: n } }
    multi fn pick(n: str) -> [str] { [n] }
    fn main() {
      let t = Tape { code: 4 };
      let u = Overlay { append: (x: i32) => [str(x)], with_byte: () => b"f" };
      let a: [int] = append(keep(t));
      let b: [int] = keep(t).append(5);
      let c: [int] = append(pick(1), 9);
      println(a, b, c, pick("a").append("b"));
      println(with_byte(t), keep(t).with_byte(), u.append(4), u.with_byte());
      let append = (x: [int], y: int) => x.sum() + y + 99;
      let with_byte = (x: bytearray) => x.decode();
      println([1].append(2), append([1], 2), t.append(), append(t, 3));
      println(b"Z".with_byte(), with_byte(t), t.with_byte());
    }
    "#,
    concat!(
      "[6] [9] [10] [\"a\", \"b\"]\n",
      "bytearray(b'g') bytearray(b'g') [\"4\"] bytearray(b'f')\n",
      "102 102 [6] [7]\n",
      "Z bytearray(b'g') bytearray(b'g')\n",
    ),
  );
}

#[test]
fn append_and_with_byte_reject_invalid_bytes_and_indices_after_argument_effects() {
  for expr in [
    r#"b"".append({ print("B"); -1 })"#,
    r#"append(b"g", { print("B"); 256 })"#,
    r#"b"g".with_byte(0, { print("B"); 256 })"#,
    r#"with_byte(b"g", 1, { print("B"); 71 })"#,
  ] {
    let source = format!(r#"fn main() {{ print("A"); {expr}; print("C"); }}"#);
    for output in run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, b"AB", "{expr}");
    }
  }
}

#[test]
fn append_result_keeps_its_known_type_after_an_early_exit() {
  expect(
    r#"
    multi fn which(x: bytes) -> str { "bytes" }
    multi fn which(x: bytearray) -> str { "array" }
    multi fn which(x: [int]) -> str { "int list" }
    multi fn which(x: [i32]) -> str { "i32 list" }
    fn main() {
      let b: bytearray = b"go";
      let x = if false { b.append({ return; }) } else { b"x" };
      let n = if false { [1n].append({ return; }) } else { [1] };
      println(which(x), which(n));
    }
    "#,
    "array int list\n",
  );
}
