use super::expect;

#[test]
fn shared_parameter_types_guide() {
  super::expect_guide(include_str!("../../rfcs/0102_shared_parameter_types.md"));
}

#[test]
fn shared_labels_preserve_captures_exits_and_default_order() {
  expect(
    r#"
    fn fee(note: str, n: int) -> int { print(note); n }
    fn sign(note: str) -> str { print(note); "tea" }

    multi fn quote(
      title: str,
      entries: [int],
      apply: (int) => int,
      tax: int = fee("d", 2)
    ) -> int {
      apply(entries.sum() + tax)
    }

    multi fn quote(
      apply: (int) => int,
      entries: [int],
      title: bool,
      tax: int = fee("D", 3)
    ) -> int {
      apply(entries.sum() + tax)
    }

    fn subtotal(stop: bool) -> int {
      quote(
        apply: { print("a"); n => n * 2 },
        entries: { print("b"); if stop { return -1n; }; [] },
        title: sign("c"),
      )
    }

    fn discounted(found: bool) -> Option<int> {
      let cut = if found { Option::Some(1n) } else { Option::None };
      let n = quote(
        title: { print("A"); false },
        apply: { print("B"); x => x - 1 },
        entries: { print("C"); [cut?, 2] },
      );
      Option::Some(n)
    }

    fn main() {
      println(subtotal(false), subtotal(true));
      println(discounted(true), discounted(false));
      let mut x = 10n;
      println(quote(
        apply: price => price + x,
        entries: { x = 80n; [1, 3] },
        title: true,
      ), x);
    }
    "#,
    concat!(
      "abcdab4 -1\n",
      "ABCDABCOption::Some(5) Option::None\n",
      "D17 80\n",
    ),
  );
}

#[test]
fn known_owners_and_explicit_arguments_can_fix_a_shared_type() {
  expect(
    r#"
    struct Bag<T> { entries: [T] }
    type Sales = Bag<int>;

    impl<T> Bag<T> {
      multi fn merge(self, extra: [T], code: bool) -> [T] {
        if code { self.entries + extra } else { self.entries }
      }
      multi fn merge(self, extra: [T], code: str) -> [T] {
        extra + self.entries
      }
    }
    multi fn row<T>(n: i32, source: [T]) -> [T] { source }
    multi fn row<T>(n: str, source: [T]) -> [T] { source }

    fn pass<T>(item: T) -> [T] {
      let bag = Bag { entries: [item] };
      row::<T>(2, []) + bag.merge([], "all")
    }

    fn main() {
      let xs = Sales { entries: [20] };
      println(xs.merge([10], "new"), merge(xs, [], false), Sales::merge(xs, [30], true));
      println(row::<bytearray>("kind", [b"q"])[0].decode(), pass("tea"));
    }
    "#,
    "[10, 20] [20] [20, 30]\nq [\"tea\"]\n",
  );
}

#[test]
fn complete_arguments_keep_their_widths_and_overload_ranking() {
  expect(
    r#"
    fn width(v: int) -> int { v }
    multi fn check(tag: bool, price: int) -> int { price }
    multi fn check(tag: str, price: int) -> int { price }
    multi fn total(tag: bool, price: (int) => int) -> int { price(0n) }
    multi fn total(tag: str, price: (int) => int) -> int { price(0n) }

    multi fn cost(key: str, extra: [int]) -> int { extra.sum() }
    multi fn cost(key: str | bool, extra: [int]) -> int { extra.sum() + 10n }

    multi fn what(tag: bool, value: bytes) -> str { "bytes" }
    multi fn what(tag: bool, value: bytearray) -> str { "array" }
    multi fn what(tag: str, value: bytearray) -> str { "text" }

    fn main() {
      println(check(true, 2147483647 + 1 + 0n), width(2147483647 + 1 + 0n));
      println(total("a", (n: int) => n + (2147483647 + 1)));
      println(cost("a", []), cost(true, [1, 2]), true.cost([]));
      let mut value: bytearray = b"x";
      println(what(false, b"x"), what(true, value));
    }
    "#,
    concat!(
      "-2147483648 2147483648\n",
      "-2147483648\n",
      "0 13 10\n",
      "bytes array\n",
    ),
  );
}

#[test]
fn shared_shapes_complete_collections_and_preserve_buffer_snapshots() {
  expect(
    r#"
    struct Batch<T> { items: [T] }
    type Fields = (Batch<int>, dict<str, int>, set<int>, Option<bytearray>);
    multi fn pack(tag: bool, parts: Fields) -> Fields { parts }
    multi fn pack(tag: str, parts: Fields) -> Fields { parts }

    multi fn clean(n: i32, name: bytearray, more: [int] | None) -> bytearray { name }
    multi fn clean(n: bool, name: bytearray, more: [int] | None) -> bytearray { name }

    fn main() {
      let (order, codes, keys, text) = pack("a", (Batch { items: [] }, {}, set(), Option::None));
      println(order.items.len(), codes.len(), keys.len(), text);
      let mut line = 0.clean(b" table ".strip().upper(), []);
      let start = line.memoryview();
      line[0] = ord(b"C");
      let word = clean(false, b"foo:bar".partition(b":").2, None);
      println(start.decode(), line.decode(), word.decode(), start.readonly);
    }
    "#,
    "0 0 0 Option::None\nTABLE CABLE bar false\n",
  );
}

#[test]
fn alternative_paths_inherit_a_missing_type_and_keep_independent_results() {
  expect(
    r#"
    type Parts = ([int], bytearray);
    multi fn print_parts(n: bool, p: Parts) { println(p.0, p.1.decode()); }
    multi fn print_parts(n: int, p: Parts) { println(p.1.decode(), p.0); }

    multi fn price(key: str, f: (int) => int) -> int { f(7n) }
    multi fn price(key: bool, f: (int) => int) -> int { f(1n) }

    multi fn run(key: bool, steps: [(int) => [int]]) -> [int] { steps[0](3n) }
    multi fn run(key: str, steps: [(int) => [int]]) -> [int] { steps[0](5n) }

    fn main() {
      let flag = true;
      let name: bytearray = b"second";
      print_parts(true, if flag { ([], b"first") } else { ([0n], name) });
      let n = price("tea", match flag {
        true => x => x + 1,
        false => (x: int) => x,
      });
      println(n);
      let other = price(false, loop {
        if flag { break x => x + 10; }
        break (x: int) => x;
      });
      println(other);
      let values = run(true, [(x: int) => match flag {
        false => [],
        true => [x, 2147483647 + 1 + 0n],
      }]);
      println(values);
    }
    "#,
    "[] first\n8\n11\n[3, 2147483648]\n",
  );
}
