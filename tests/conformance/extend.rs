use super::{expect, run};

#[test]
fn extend_guide() {
  super::expect_guide(include_str!("../../rfcs/0097-extend.md"));
}

#[test]
fn extend_traverses_projections_in_logical_order_and_collects_only_windows() {
  expect(
    r#"
    fn main() {
      let tail = range(2147483647).reversed().take(3);
      let all = range(2147483647).reversed().take(3)
        .extend(range(2147483647).step_by(1000000000));
      let pieces = range(10).reversed()[2..6].extend(range(8, 0, -2).reversed()[1..3]);
      let with_keys = ["dock"].extend({"b": 2, "a": 1});
      let labels = [].extend("海a🍐").extend("ok".reversed());
      println(tail, all, pieces);
      println(with_keys, labels, [].extend({"z", "x", "z"}), [].extend(frozenset([4, 1, 4])));
      let map = {"pear": 2, "tea": 3};
      let rows = map.items().extend(["cup", "milk"].zip(range(2)));
      let more = [0].extend(map.values().reversed());
      let numbered = [].extend(map.keys().enumerate(6));
      println(rows, more, numbered);
      let data = b"goo";
      println([0].extend(data), [].extend(data.memoryview()[1..]), [].extend(bytearray(data)));
    }
    "#,
    concat!(
      "[2147483646, 2147483645, 2147483644] [2147483646, 2147483645, 2147483644, 0, 1000000000, 2000000000] [7, 6, 5, 4, 4, 6]\n",
      "[\"dock\", \"b\", \"a\"] [\"海\", \"a\", \"🍐\", \"k\", \"o\"] [\"x\", \"z\"] [1, 4]\n",
      "[(\"pear\", 2), (\"tea\", 3), (\"cup\", 0), (\"milk\", 1)] [0, 3, 2] [(6, \"pear\"), (7, \"tea\")]\n",
      "[0, 103, 111, 111] [111, 111] [103, 111, 111]\n",
    ),
  );
}

#[test]
fn extend_byte_arrays_accept_both_integer_widths_and_preserve_snapshots() {
  expect(
    r#"
    fn main() {
      let mut data = b"go".extend([111n, 100]);
      let old = data;
      let view = data.memoryview()[1..];
      let saved = () => data;
      data = data.extend(view);
      data[0] = 71;
      println(data.decode(), old.decode(), view.decode(), saved().decode());
      let dup = old.extend(old);
      let repeat = b"".extend(range(255, -1, -1)).extend(range(256));
      let wide = b"\0".extend([0n, 1, 2, 255]).extend([]);
      let keys = b"".extend({65n: true, 67: false, 66: true});
      println(dup.decode(), repeat.len(), repeat[254..258].hex(), wide.hex(), keys.decode());
      let raw = b"\xff".extend((b"abc" + b"d").memoryview()[1..3]);
      let lines: [bytearray] = [b"g"].extend([b"oo", b"!!"]);
      let low = b"a".extend({99, 98, 99}).extend(frozenset([100, 101]));
      println(raw.hex(), b"".join(lines).decode(), low.decode());
      println(b"".extend(range(2147483647).take(4)).hex());
    }
    "#,
    concat!(
      "Goodood good ood good\n",
      "goodgood 512 01000001 00000102ff ACB\n",
      "ff6263 goo!! abcde\n",
      "00010203\n",
    ),
  );
}

#[test]
fn extend_evaluates_each_expression_once_before_writing() {
  expect(
    r#"
    multi fn load(n: i32) -> [i32] { print("C"); [n] }
    multi fn load(n: str) -> [str] { [n] }
    fn choose(k: i32) -> [i32] {
      { print("L"); if k == 1 { return [10]; }; [] }
        .extend({ print("R"); if k == 2 { return [20]; }; load(k) })
    }
    fn lift(v: Option<[i32]>) -> Option<[i32]> {
      Option::Some([1].extend(v!))
    }
    fn main() {
      let mut n = 0;
      let rows = extend({ print("A"); n = 2; [] }, { print("B"); n += 3; load(n) });
      println(rows, n);
      let mut source = [4, 3, 2];
      let values = source.reversed().extend({ print("D"); source = [5, 6]; source });
      println(values, source);
      source = source.extend({ print("E"); source = [99]; range(2) });
      println(source);
      let mut data: bytearray = b"go";
      let old = data.memoryview();
      data = data.extend({ print("F"); data = b"!"; [111, 100] });
      println(data.decode(), old.decode());
      println(choose(1), choose(2), choose(3));
      println(lift(Option::None), lift(Option::Some([2])));
    }
    "#,
    concat!(
      "ABC[5] 5\n",
      "D[2, 3, 4, 5, 6] [5, 6]\n",
      "E[5, 6, 0, 1]\n",
      "Fgood go\n",
      "LLRLRC[10] [20] [3]\n",
      "Option::None Option::Some([1, 2])\n",
    ),
  );
}

#[test]
fn extend_infers_nested_rows_and_preserves_captured_callbacks() {
  expect(
    r#"
    fn keep<T>(x: T) -> T { x }
    fn grow<T>(xs: [T], ys: [T]) -> [T] { extend(xs, ys) }
    multi fn loaded(x: i32) -> [int] { [int(x)] }
    multi fn loaded(x: str) -> [str] { [x] }
    fn main() {
      let totals: [int] = [1].extend({3, 2}).extend([4]);
      let empty: [[str]] = [].extend([[]]);
      let typed = { let a = loaded("ok"); [] }.extend(loaded(2));
      let rows = {1: []}.values().extend([[1n, 2]]);
      let kept = zip([], ["y"]).extend([(1, "b")]);
      let wide: [(i32, int)] = [].extend([1].enumerate());
      println(totals, empty, typed, rows, kept, wide);
      let items: [int | str] = keep([1]).extend(["two"]);
      let union: [int] | None = [].extend([1]);
      let opts = [Option::None].extend([Option::Some(2)]);
      println(items, union is [int], opts, grow([1], [3]));
      let mut base = 10;
      let first: [(int) => int] = [].extend([n => n + int(base)]);
      base = 30;
      let all = first.extend([n => n + int(base)]);
      println(all[0](2), all[1](2), [].extend([(n: i32) => n * 2])[0](7));
    }
    "#,
    concat!(
      "[1, 2, 3, 4] [[]] [2] [[], [1, 2]] [(1, \"b\")] [(0, 1)]\n",
      "[1, \"two\"] true [Option::None, Option::Some(2)] [1, 3]\n",
      "12 32 14\n",
    ),
  );
}

#[test]
fn extend_resolves_methods_callbacks_and_callable_fields_before_prelude_hints() {
  expect(
    r#"
    struct Record { n: i32 }
    impl Record {
      fn extend(self, m: i32 = 1) -> [i32] { [self.n, m] }
    }
    struct Session { extend: (str) => bytearray }
    multi fn get_row(k: i32) -> Record { Record { n: k } }
    multi fn get_row(k: bool) -> [i32] { [8] }
    fn keep<T>(x: T) -> T { x }
    fn main() {
      let row = get_row(7);
      let view = Session { extend: (label: str) => label.encode().bytearray() };
      let a: [i32] = extend(keep(row));
      let b: [i32] = keep(get_row(5)).extend(m: 2);
      println(a, b, get_row(true).extend(range(2)), view.extend("tea").decode());
      let extend = (rows: [int], n: i32) => rows.sum() + int(n) + 90;
      println([1].extend(2), extend([], 3), row.extend(), extend(row, 4));
    }
    "#,
    "[7, 1] [5, 2] [8, 0, 1] tea\n93 93 [7, 1] [7, 4]\n",
  );
}

#[test]
fn extend_accepts_exactly_the_list_and_scalar_limits() {
  expect(
    r#"
    fn main() {
      let numbers = ([7] * 4194303).extend(range(1));
      println(numbers.len(), numbers[0], numbers[4194303]);
      let large = (b"x" * 16777215).extend([255]);
      println(large.len(), large[0], large[16777215]);
    }
    "#,
    "4194304 7 0\n16777216 120 255\n",
  );
}

#[test]
fn extend_checks_sizes_and_bytes_after_both_inputs_before_later_code() {
  for expr in [
    r#"[1].extend({ print("B"); range(4194304) })"#,
    r#"extend([1] * 4194304, { print("B"); [2] })"#,
    r#"range(2147483647).reversed().extend({ print("B"); [1] })"#,
    r#"extend(range(8).reversed(), range({ print("B"); 2147483647 }).reversed())"#,
    r#"bytearray(16777216).extend({ print("B"); b"x".memoryview() })"#,
    r#"bytearray(16777216).extend({ print("B"); [1] })"#,
    r#"b"a".extend({ print("B"); range(2147483647) })"#,
    r#"b"x".extend({ print("B"); [0, 255, 256] })"#,
    r#"extend(b"y", { print("B"); {255n, -1n} })"#,
    r#"b"a".extend({ print("B"); [1n, 2n ** 91n] })"#,
  ] {
    let source = format!(r#"fn main() {{ print("A"); {expr}; print("C"); }}"#);
    for output in run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, b"AB", "{expr}");
    }
  }
}

#[test]
fn extend_keeps_other_columns_typed_when_checking_a_computed_field() {
  expect(
    r#"
    multi fn load(n: i32) -> str { print("C"); "v" }
    multi fn load(n: bool) -> i32 { 5 }
    fn second(row: (str, int)) -> int { row.1 }
    fn main() {
      let a = zip([], [1n]).extend([(load(1), 2), ("w", 3)]);
      let b = zip([], [1n]).extend(zip([load(1)], [4]).reversed()[..]);
      let c = zip([], [1n]).extend(if true { [(load(1), 5)] } else { [] });
      let d = zip([], [1n]).extend(loop { break [(load(1), 6)]; });
      let e = zip([], [1n]).append({ (load(1), 7) });
      println(a.map(second), b.map(second), c.map(second), d.map(second), e.map(second));
      let data: bytearray = b"ok";
      let bytes = zip([], [data]).extend(zip([load(1)], [b"good"]).take(1));
      let calls = zip([], [1n]).extend([((n: i32) => n + 1, 2)]);
      println(bytes[0].1.decode(), calls[0].0(2), calls[0].1);
    }
    "#,
    "CCCCC[2, 3] [4] [5] [6] [7]\nCgood 3 2\n",
  );
}
