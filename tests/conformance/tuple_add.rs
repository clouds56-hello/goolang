use super::expect;

#[test]
fn tuple_concatenation_guide() {
  super::expect_guide(include_str!("../../rfcs/0117-tuple-concatenation.md"));
}

#[test]
fn mixed_and_nested_fields_keep_their_positions() {
  expect(
    r#"
    fn main() {
      let pair = (1, "A");
      let nested = ((2, 3), ()) + (pair, None, true);
      let ((x, y), _, (z, label), _, enabled) = nested;
      println(pair, nested, nested.len());
      println(x + y + z, label, enabled);
      println((1,) + (2,) + (3,) + (4,));
      println(((1, 2) + (3, 4)).sum(), ((1, 2) + (3, 4))[1..]);
    }
    "#,
    concat!(
      "(1, \"A\") ((2, 3), None, (1, \"A\"), None, true) 5\n",
      "6 A true\n",
      "(1, 2, 3, 4)\n",
      "10 [2, 3, 4]\n",
    ),
  );
}

#[test]
fn annotations_split_into_independent_fields() {
  expect(
    r#"
    type Header = (int, bytearray);
    fn keep<T>(x: T) -> T { x }
    fn batch() -> (int, bytearray, [str], (int) => int) {
      keep((7, b"hi")) + ([],) + (n => n + 1,)
    }
    fn main() {
      let item: ([int], str) = ([],) + ("ok",);
      let tags: Header | str = (2,) + (b"y",);
      let spec: (i32, i32) | (int, int) = (1,) + (2,);
      let (id, data, notes, step) = batch();
      println(item, tags, spec is (i32, i32));
      println(id, data, notes, step(id));
    }
    "#,
    "([], \"ok\") (2, bytearray(b'y')) true\n7 bytearray(b'hi') [] 8\n",
  );
}

#[test]
fn each_generic_field_keeps_its_own_type() {
  expect(
    r#"
    fn mark<A, B, C>(a: (A, B), c: C) -> (A, B, C) { a + (c,) }
    fn suffix<T>(x: T) -> (T,) { (x,) }
    fn keep<T>(x: T) -> T { x }
    fn main() {
      let point = (2, 3);
      let sample = mark(point, "home");
      let (a, b, name) = sample;
      println(a, b, name, point);
      let line: ([int], int, str) = keep(([],)) + (3,) + suffix("ok");
      println(line);
      println((point + (4,)).map(n => n * 2));
    }
    "#,
    "2 3 home (2, 3)\n([], 3, \"ok\")\n[4, 6, 8]\n",
  );
}

#[test]
fn operands_run_once_in_order_and_exits_skip_the_suffix() {
  expect(
    r#"
    fn read(tag: str, value: i32) -> (i32,) { print(tag); (value,) }
    fn label(skip: i32) -> (i32, i32, i32) {
      let both = { if skip == 1 { return (1, 2, 3); } read("A", 1) }
        + { if skip == 2 { return (4, 5, 6); } read("B", 2) };
      both + read("C", 3)
    }
    fn main() {
      println(label(0));
      println(label(1));
      println(label(2));
      println(read("X", 3) + (read("Y", 4) + read("Z", 5)));
    }
    "#,
    "ABC(1, 2, 3)\n(1, 2, 3)\nA(4, 5, 6)\nXYZ(3, 4, 5)\n",
  );
}

#[test]
fn saved_tuples_keep_their_original_elements_and_captures() {
  expect(
    r#"
    struct Point { x: i32, y: i32 }
    impl Point {
      fn sum(self) -> i32 { self.x + self.y }
    }
    fn main() {
      let mut codes = [1, 2];
      let mut raw: bytearray = b"go";
      let pair = (codes, raw);
      let mark = Point { x: 4, y: 8 };
      let offset = 3;
      let result = pair + (raw.memoryview(), (n: i32) => n + offset, mark);
      codes[0] = 7;
      raw[0] = 71;
      let (items, letters, view, add, point) = result;
      println(items, letters.decode(), view.decode(), add(point.sum()));
      println(codes, raw.decode(), pair.0);
    }
    "#,
    "[1, 2] go go 15\n[7, 2] Go [1, 2]\n",
  );
}

#[test]
fn joined_literals_receive_the_context_of_their_combined_fields() {
  expect(
    r#"
    fn main() {
      let values: [int] = list((1,) + ((2, 3) + (4,)));
      let a: [int] = (([],) + ("x",)).0;
      let b: [str] = ((7, false) + ([],)).2;
      let c: bytearray = ((b"ab",) + (b"cd",))[1];
      let d: [int] = ((1,) + (2,)).reversed();
      println(values, a, b, c, d);
      println((([],) + ([4],)).map(len));
      let queue: [str] = dict((("a", []),) + (("b", []),))["a"];
      println(queue, (([],) + ([],)).contains([1]));
      println("red".startswith(("b",) + ("r",)));
    }
    "#,
    "[1, 2, 3, 4] [] [] bytearray(b'cd') [2, 1]\n[0, 1]\n[] false\ntrue\n",
  );
}

#[test]
fn a_direct_overload_chooses_its_own_width() {
  expect(
    r#"
    multi fn part(x: i32) -> (int,) { print("N"); (int(x),) }
    multi fn part(x: bool) -> (str, i32) { print("B"); ("red", 4) }
    fn tick() -> str { print("S"); "!" }
    fn main() {
      let a: (int, [str]) = part(3) + ([],);
      let b: (str, [int], str, i32) = (tick(),) + ([],) + part(true);
      let c: (int, int, [str]) = (1,) + part(6) + ([],);
      let d: ([int], int, int) = ([],) + (part(8) + (2,));
      println(a, b, c, d);
    }
    "#,
    "NSBNN(3, []) (\"!\", [], \"red\", 4) (1, 6, []) ([], 8, 2)\n",
  );
}

#[test]
fn field_reads_precede_later_writes_to_the_same_binding() {
  expect(
    r#"
    fn main() {
      let mut n = 1;
      let a = (n,) + ({ n *= 2; n },) + (n, { n *= 2; n });
      println(a, n);
      let pair = (n,);
      let b = (n,) + (pair + ({ n += 1; n },));
      println(pair, b, n);
    }
    "#,
    "(1, 2, 2, 4) 4\n(4,) (4, 4, 5) 5\n",
  );
}

#[test]
fn tuple_context_coexists_with_list_and_buffer_union_members() {
  expect(
    r#"
    fn main() {
      let x: [int] | bool = [] + [1];
      let y: bytearray | (int, int) = b"a" + b"b";
      let z: ([str], int) | str = ([],) + (3,);
      let t: (int, str) | [int] = (1,) + ("ab",);
      println(x, y, z, t);
    }
    "#,
    "[1] bytearray(b'ab') ([], 3) (1, \"ab\")\n",
  );
}
