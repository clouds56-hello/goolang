use super::{expect, run};

#[test]
fn range_and_buffer_guide() {
  let guide = include_str!("../../rfcs/0011-ranges-and-buffers.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(guide, "3 7 21 true\nstale cal\n海🌙 000102\n");
}

#[test]
fn extreme_compact_ranges_membership_and_safe_lookup() {
  expect(
    r#"
    fn safe_get(r: range, idx: i32) -> i32 {
      match r.get(idx) { Option::Some(n) => n, Option::None => -1 }
    }
    fn main() {
      let high = range(2147483647);
      println(high.len(), high[2147483646], 2147483646 in high, 2147483647 in high);
      let extremes = range(-2147483648, 2147483647, 2147483647);
      println(extremes.len(), extremes[0], extremes[1], extremes[2], 2147483646 in extremes);
      let reverse = range(2147483647, -2147483648, -2147483648);
      println(reverse.len(), reverse[0], reverse[1], -1 in reverse, 0 in reverse);
      let down = range(8, -9, -4);
      println(down.start, down.stop, down.step, down.len(), down.sum());
      println(safe_get(down, -1), safe_get(down, 2), safe_get(down, 99), bool(range(3, 0)));
      println(range(3, 5, 2) == range(3, 4), range(9, 0) == range(-1), range(4) != range(0, 8, 2));
      let mut count = 0;
      for i in down { count += 1; }
      println(count, range(5).map(x => x * 2).sum(), set(range(6)).len(), list(range(2, 7))[4]);
    }
    "#,
    concat!(
      "2147483647 2147483646 true false\n3 -2147483648 -1 2147483646 true\n",
      "2 2147483647 -1 true false\n8 -9 -4 5 0\n-1 0 -1 false\n",
      "true true true\n5 20 6 6\n"
    ),
  );
}

#[test]
fn byte_arrays_support_value_updates_and_views_keep_the_original_storage() {
  expect(
    r#"
    fn window(xs: bytearray) -> memoryview {
      memoryview(xs)[1..][1..5][..3]
    }
    fn main() {
      let mut source = bytearray([0, 10, 20, 30, 40, 50]);
      let saved = source;
      let get: () => i32 = () => source[3];
      let old = window(source);
      source[3] = 250;
      source = source.append(60);
      println(get(), saved.hex(), source.hex(), old.len(), old[1], old.sum());
      let updated = source.with_byte(1, 255);
      println(updated[1], source[1], old.tobytes().hex(), bytes(old).hex());
      println(bool(bytearray()), bytearray(2), bytearray([65n, 66n]).decode(), bytearray(range(4)).hex());
      let ro = memoryview(b"hello");
      println(ro.readonly, old.readonly, ro[1..4].decode(), ro[0], ro.hex());
      println(b"ell" in ro, 30 in old, old == b"\x14\x1e\x28", ro == bytearray(b"hello"));
      println((bytearray(b"a") + b"b").decode(), (bytearray(b"xy") * 2).decode());
      let mut n = 0;
      for i in 0..10000 { n += bytearray([1, 2, 3]).sum(); }
      println(n, old[2], old[..].hex());
    }
    "#,
    concat!(
      "30 000a141e2832 000a14fa28323c 3 30 90\n255 10 141e28 141e28\n",
      "false bytearray(b'\\x00\\x00') AB 00010203\ntrue false ell 104 68656c6c6f\n",
      "true true true true\nab xyxy\n60000 40 141e28\n"
    ),
  );
}

#[test]
fn half_open_slices_keep_types_and_evaluate_each_operand_once() {
  expect(
    r#"
    fn note(x: i32) -> i32 { print(x); x }
    fn text() -> str { print("s"); "🙂α𝄞值!" }
    fn main() {
      println(text()[note(1)..note(4)]);
      let xs = [[0], [1], [2], [3]];
      let piece: list<[i32]> = xs[1..3];
      println(piece.len(), piece[1][0], xs[..0].len(), xs[4..].len());
      let raw: bytes = b"ABCDE"[2..];
      let array: bytearray = bytearray(raw)[..2];
      println(raw.decode(), array.decode(), "🙂🙂"[1..1].len(), array[1..].hex());
      let mut buf = bytearray(b"abc");
      buf[note(2)] = note(65);
      println(buf.decode());
    }
    "#,
    "s14α𝄞值\n2 2 0 0\nCDE CD 0 44\n265abA\n",
  );
}

#[test]
fn invalid_sequence_operations_fail_on_both_targets() {
  for expression in [
    "range(0, 1, 0)",
    "range(-2147483648, 0)",
    "range(5)[5]",
    "range(1)[-1]",
    "bytearray([256])",
    "bytes(range(2147483647))",
    "bytearray(range(256, -1, -1))",
    "bytearray(2).with_byte(-1, 42)",
    "bytearray(1).with_byte(0, 256)",
    r#"memoryview(b"x")[1]"#,
    r#"memoryview(b"abc")[1..4]"#,
    r#""🌙"[-1..]"#,
    r#"b"ab"[2..1]"#,
    "[1, 2][..3]",
  ] {
    let source = format!("fn main() {{ let x = {expression}; }}");
    for (name, result) in ["CPython", "Wasm"].into_iter().zip(run(&source)) {
      assert!(!result.status.success(), "{name} accepted {expression}");
    }
  }
}
