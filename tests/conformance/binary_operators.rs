use super::{expect, run};

#[test]
fn binary_operators_guide() {
  super::expect_guide(include_str!("../../rfcs/0094_binary_operators.md"));
}

#[test]
fn binary_operators_copy_view_ranges_and_keep_indexed_snapshots() {
  expect(
    r#"
    fn main() {
      let mut data: bytearray = b"<\x00g\xff>";
      let raw = data.memoryview();
      let inner = raw[1..].memoryview()[1..3];
      let empty = inner[2..];
      let bits = b"!" + inner + empty;
      let text: bytes = b"!" + data + b"!";
      let tagged = data + inner;
      let remember = () => data;
      data += inner;
      data[2] = 71;
      println(bits.hex(), text.hex(), tagged.hex(), data.hex());
      println(remember().hex(), raw.hex(), inner.hex(), inner.readonly, empty.len());

      let mut left = b"x";
      let right = b"..y".memoryview()[2..];
      left += right;
      let mut fields: [bytearray] = [b"[" + b"]", b"."];
      let original = fields;
      fields[{ print("K"); 0 }] += { print("V"); fields = [b"?"]; right };
      let mut rows = {1: b"@"};
      rows[{ print("R"); 1 }] += { print("S"); rows = {}; left.memoryview() };
      println(left, original, fields, rows);
      let saved = fields[0].memoryview();
      fields[0] += saved[1..];
      println(fields, saved.tobytes());
    }
    "#,
    concat!(
      "2167ff 213c0067ff3e21 3c0067ff3e67ff 3c0047ff3e67ff\n",
      "3c0067ff3e 3c0067ff3e 67ff false 0\n",
      "KVRSb'xy' [bytearray(b'[]'), bytearray(b'.')] [bytearray(b'[]y'), bytearray(b'.')] {1: b'@xy'}\n",
      "[bytearray(b'[]y]y'), bytearray(b'.')] b'[]y'\n",
    ),
  );
}

#[test]
fn binary_operators_pass_expected_types_through_expressions() {
  expect(
    r#"
    type Blob = bytearray;
    struct Frame { token: Blob }

    fn keep<T>(value: T) -> T { value }
    fn give<T>(f: () => T) -> T { f() }
    fn build(flag: bool) -> Blob {
      let dot = b".".memoryview();
      (if flag { b"A" } else { b"B" }) + dot
    }
    fn main() {
      let mut mark: Blob = b"g" + b"oo";
      mark[0] = 71;
      let view = mark.memoryview()[1..];
      let tag = Frame { token: b"@" + view };
      let repeated: [Blob] = [2n * b"!", (b"a" + view) * 2, (b"b" * 2 + view) * 2n];
      println(mark, tag.token, repeated);
      let mut parts: (Blob, Blob) = (
        (match mark[0] { 71 => b"+" + b"-", _ => b"!" }) * 2,
        2 * (loop { if mark.len() > 1 { break b"_"; } break b"."; }),
      );
      parts = (parts.0, (loop { break b"Y"; }) + view);
      let captured: () => Blob = () => 2n * b"=" + view;
      println(parts, captured(), build(true), build(false));
      let nested: Option<Blob> = Option::Some(keep(b"G") + view);
      let callback: Blob = give(() => b"Q") + view;
      let outer: Blob = keep(1 + 1) * keep(b"Z" + view);
      let mixed: Blob = keep(2n) * (b"y" + view);
      println(nested, callback, outer, mixed);
    }
    "#,
    concat!(
      "bytearray(b'Goo') bytearray(b'@oo') [bytearray(b'!!'), bytearray(b'aooaoo'), bytearray(b'bboobboo')]\n",
      "(bytearray(b'+-+-'), bytearray(b'Yoo')) bytearray(b'==oo') bytearray(b'A.') bytearray(b'B.')\n",
      "Option::Some(bytearray(b'Goo')) bytearray(b'Qoo') bytearray(b'ZooZoo') bytearray(b'yooyoo')\n",
    ),
  );
}

#[test]
fn binary_operators_obey_union_overload_and_call_context() {
  expect(
    r#"
    multi fn kind(x: bytes) -> str { "bytes" }
    multi fn kind(x: bytearray) -> str { "array" }
    multi fn part(n: i32) -> memoryview { b"+ok".memoryview()[n..] }
    multi fn part(n: bool) -> bytearray { b"*" }
    fn edit(mutual: bytearray) -> str { mutual.decode() }
    fn main() {
      let tail = part(1);
      let array: bytearray = b"&" + part(true);
      let mut raw = b"*" + tail;
      raw += tail;
      println(kind(raw), (b"a" + tail).kind(), kind(3 * b"-"), kind(array));
      println(edit(b"@" + tail), (b"@" + part(1)).edit());
      let edit = (value: bytearray) => value;
      println(edit({ b">" + part(1) }), (loop { break 2 * b"z"; }).edit());
      let a: bytearray | bytes = b"a" + part(1);
      let b: bytearray | str = 2n * (b"x" + part(1));
      let c: bytes | bytearray = b"y" * 2;
      let d: bytearray | int = b"?" + tail;
      println(a is bytes, b is bytearray, c is bytes, d is bytearray);
      let n: int | bytearray = 2 * 3 + 4;
      let labels: [int] | bytearray = [7] * 2 + [3];
      let label: str | bytearray = "go" + "o";
      let byte_label: [int] | bytearray = b"go" + b"o";
      println(n, labels, label, byte_label);
    }
    "#,
    concat!(
      "bytes bytes bytes array\n",
      "@ok @ok\n",
      "bytearray(b'>ok') bytearray(b'zz')\n",
      "true true true true\n",
      "10 [7, 7, 3] goo bytearray(b'goo')\n",
    ),
  );
}

#[test]
fn binary_operators_preserve_effects_and_early_exits() {
  expect(
    r#"
    fn left() -> bytearray { print("L"); b"L" }
    fn right() -> memoryview { print("R"); memoryview(b"R") }
    fn times() -> int { print("T"); 2n }
    fn stop() -> bytearray { { return b"1"; } + right() }
    fn finish() -> bytearray { left() + { return b"2"; } }
    fn first() -> bytearray { { return b"3"; } * times() }
    fn last() -> bytearray { times() * { return b"4"; } }
    fn read(found: bool) -> Option<memoryview> {
      print("?");
      if found { Option::Some(right()) } else { Option::None }
    }
    fn try_line(found: bool) -> Option<bytearray> {
      let mut line: bytearray = b"[" + b"]";
      line += read(found)?;
      Option::Some(line + right())
    }
    fn main() {
      println(left() + right(), times() * left() + right(), left() * times());
      println(stop(), finish(), first(), last());
      println(try_line(false), try_line(true));
      let mut x: bytearray = b"!";
      let save = () => x;
      x += { x = b"&"; x.memoryview() };
      let changed = x.memoryview();
      x = { print("A"); b"a" } + { print("B"); changed };
      println(save(), changed.tobytes(), x);
    }
    "#,
    concat!(
      "LRTLRLTbytearray(b'LR') bytearray(b'LLR') bytearray(b'LL')\n",
      "LTbytearray(b'1') bytearray(b'2') bytearray(b'3') bytearray(b'4')\n",
      "??RROption::None Option::Some(bytearray(b'[]RR'))\n",
      "ABbytearray(b'!') b'!&' bytearray(b'a!&')\n",
    ),
  );
}

#[test]
fn binary_operators_apply_the_repeat_limit_only_to_repetition() {
  expect(
    r#"
    fn main() {
      let huge = 1n << 100;
      let full: bytearray = 8388608 * b"\x00\xff";
      let empty: bytearray = b"." * -huge;
      let zero: bytearray = huge * b"";
      let view = full.memoryview();
      let after: bytearray = b"!" + view;
      let bigger = b"=" + view;
      let twice: bytes = view[1..3] * 2;
      println(full.len(), empty, zero, after.len(), after[1], after[16777216]);
      println(bigger.len(), bigger[0], bigger[16777216], twice.hex());
    }
    "#,
    "16777216 bytearray(b'') bytearray(b'') 16777217 0 255\n16777217 61 255 ff00ff00\n",
  );
}

#[test]
fn binary_operators_reject_excess_repetition_once_both_arguments_run() {
  for (expr, effect) in [
    (r#"count() * { print("B"); b"x" }"#, "CB"),
    (r#"{ print("B"); b"y" } * count()"#, "BC"),
  ] {
    let program = format!(
      r#"
      fn count() -> int {{ print("C"); 16777217n }}
      fn main() {{ let bad: bytearray = {expr}; println(bad.len()); }}
      "#
    );
    for (host, out) in ["CPython", "Wasm"].into_iter().zip(run(&program)) {
      assert!(!out.status.success(), "{host} accepted {expr}");
      assert_eq!(out.stdout, effect.as_bytes(), "{host} evaluating {expr}");
    }
  }
}
