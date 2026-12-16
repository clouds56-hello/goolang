use super::expect;

#[test]
fn unpacking_guide() {
  let program = include_str!("../../rfcs/0015-destructuring.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, "pear 2\nfig 1\ntotal 5 3\npear\n");
}

#[test]
fn mutable_projections_keep_aliases_and_captures_intact() {
  expect(
    r#"
    struct Pair<T> { id: int, payload: T }
    type Reading = Pair<(bytearray, str)>;
    fn row() -> Reading { print("r"); Pair { payload: (b"foo", "tag"), id: 9 } }
    fn choose(p: (str, int) | None) -> str {
      match p { None => "nil", (name, n): (str, int) => name + str(n) }
    }
    fn main() {
      let original = row();
      let Reading { payload: (mut data, tag), mut id } = original;
      let f: () => str = () => data.decode() + str(id);
      data[0] = 70;
      id += 3;
      println(tag, data, id, original.payload.0, original.id, f());
      println(choose(("x", 1n)), choose(None));
      let mut sum = 0;
      for ((mut i,), name) in [((2,), "hi"), ((3,), "yo")] {
        let copy: () => i32 = () => i;
        i += 1;
        sum += copy() + i + name.len();
      }
      println(sum);
      let (x) = 1;
      let (x, (_, _), ()) = (x + 1, (2, 3), ());
      let () = ();
      println(x);
    }
    "#,
    "rtag bytearray(b'Foo') 12 bytearray(b'foo') 9 foo9\nx1 nil\n16\n2\n",
  );
}

#[test]
fn bindings_are_scoped_and_use_the_outer_initializer_once() {
  expect(
    r#"
    fn make(a: i32, b: i32) -> (i32, i32) {
      print("once ");
      (a, b)
    }
    fn main() {
      let x = 3;
      let y = 5;
      let (x, y) = make(y, x);
      println(x, y);
      let (mut data, amount): (bytearray, int) = (b"packet", 1 << 40);
      data[0] = 80;
      println(data.decode(), amount);
      let mut saved: [() => str] = [];
      for (x, mut y) in {"a": 1, "b": 2, "c": 3}.items() {
        if y == 2 { continue; }
        saved = saved.append(() => x + str(y));
        y += 10;
        println(y);
      }
      println(saved[0](), saved[1](), x, y);
      let mut sum = 0;
      for mut n in 0..=2 { n += 1; sum += n; }
      println(sum);
    }
    "#,
    "once 5 3\nPacket 1099511627776\n11\n13\na1 c3 5 3\n6\n",
  );
}

#[test]
fn generic_struct_fields_renaming_and_variant_guards() {
  expect(
    r#"
    struct Boxed<T> { value: T, note: str }
    enum Entry<T> { Set(Boxed<T>, i32), Empty }
    fn head<T>(x: Boxed<(T, T)>) -> T {
      let Boxed { value: (first, _), .. } = x;
      first
    }
    fn score(input: Entry<(int, int)>) -> int {
      match input {
        Entry::Set(Boxed { value: (a, b), .. }, n) if n > 0 => a + b + n,
        Entry::Set(Boxed { note: label, .. }, _) => int(label.len()),
        Entry::Empty => 0,
      }
    }
    fn main() {
      let record = Boxed { value: (2n, 3n), note: "test" };
      println(head(record), score(Entry::Set(record, 2)), score(Entry::Set(record, -1)), score(Entry::Empty));
      for Boxed { mut note, .. } in [record] { note += "!"; println(note); }
      println(match record { Boxed { note, .. } => note });
      println(match (1, 2) { (a, b) if a > b => a, (_, b) => b });
    }
    "#,
    "2 7 4 0\ntest!\ntest\n2\n",
  );
}

#[test]
fn typed_patterns_disambiguate_tuple_types_from_function_arrows() {
  expect(
    r#"
    type Value = (i32, i32) | ((i32) => i32) | None;
    fn pick(v: Value) -> i32 {
      match v {
        pair: (i32, i32) if pair.0 == 0 => pair.1,
        (a, b): (i32, i32) => if a > b { a } else { b },
        f: (i32) => i32 => f(4),
        None => -1,
      }
    }
    fn main() {
      let twice: (i32) => i32 = n => n * 2;
      println(pick((0, 5)), pick((3, 1)), pick(twice), pick(None));
    }
    "#,
    "5 3 8 -1\n",
  );
}
