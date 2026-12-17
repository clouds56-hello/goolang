use super::{expect, run};

#[test]
fn iterable_join_guide() {
  super::expect_guide(include_str!("../../rfcs/0100_iterable_join.md"));
}

#[test]
fn join_keeps_scalar_boundaries_ordered_keys_and_projected_windows() {
  expect(
    r#"
    fn same<T>(value: T) -> T { value }
    fn words<T>() -> [T] { [] }
    multi fn read(n: bool) -> str { "世界" }
    multi fn read(n: i32) -> dict<str, i32> { {"second": n, "first": 1} }
    fn main() {
      let samples = ["", "a", "é", "海", "🍐", "é", "a\0b", "海A🍐é"];
      for sep in samples {
        for word in samples {
          let fields = list(word);
          assert(sep.join(word) == sep.join(fields));
          assert(join(sep, same(word)) == sep.join(fields));
          assert(sep.join(word.reversed()) == sep.join(fields.reversed()));
        }
      }
      println("|".join("A海🍐bc森".reversed().drop(1).step_by(2)));
      println(",".join({"b", "a", "b"}), "·".join(frozenset(["x", "a", "x"])));
      println(":".join({"q": 0, "b": 1}), ".".join(same(read(2))), ".".join(read(false)));
      let words_by_id = {2: "pear", 5: "", 4: "plum", 7: "tea"};
      println("|".join(words_by_id.values().reversed()[1..]), "/".join(words_by_id.values().step_by(2)));
      println("a".join(set()).len(), "a".join(frozenset()).len(), "a".join(words()).len());
      println("x".join(if true { [] } else { [] }).len(), "x".join(["", "a", ""]));
    }
    "#,
    "c|🍐|A\na,b a·x\nq:b second.first 世.界\nplum||pear pear/plum\n0 0 0\n0 xax\n",
  );
}

#[test]
fn join_mixed_binary_chunks_preserves_views_result_kinds_and_snapshots() {
  expect(
    r#"
    fn main() {
      let mut source: bytearray = b"[red]";
      let middle = source.memoryview()[1..][..3];
      let save: [bytes | bytearray | memoryview] = [b"x", middle, source];
      let mut result: bytearray = join(b":", [b"x", middle, source]);
      let saved = () => b":".join(save);
      source[2] = 88;
      result[0] = 88;
      println(result.decode(), source.decode(), middle.decode(), saved().decode());
      let chunks: dict<i32, bytes | memoryview> = {9: middle, 1: b"go", 2: middle[0..0]};
      println(b"-".join(chunks.values()).decode(), b"/".join(chunks.values().reversed()).decode());
      let raw: bytes = middle.join([source, b"!"]);
      let other: [memoryview | bytearray] = [middle[1..3], source];
      let m: bytearray = b"/".join(other.reversed());
      println(raw.decode(), m.decode(), b"!".join([middle, b"", middle[1..]]).decode());
      println(b"|".join({b"b": 1, b"a": 2}).decode(), b",".join({b"go", b"up", b"go"}).decode());
      let data: [bytes | bytearray] = [b"\0", bytearray(b"\xff")];
      println(b"\x80".join(data).hex(), b"x".join(set()).len(), b"".join(if false { [] } else { [] }).len());
    }
    "#,
    concat!(
      "X:red:[red] [rXd] red x:red:[red]\n",
      "red-go- /go/red\n",
      "[rXd]red! [rXd]/ed red!!ed\n",
      "b|a go,up\n",
      "0080ff 0 0\n",
    ),
  );
}

#[test]
fn join_measures_saved_rows_without_repeating_effects_or_exits() {
  expect(
    r#"
    fn sep() -> str { print("s"); ":" }
    fn words() -> dict<i32, str> { print("w"); {0:"A", 1:"B", 2:"C"} }
    fn width() -> i32 { print("n"); 2 }
    fn parts() -> memoryview { print("v"); b"cat".memoryview()[1..] }
    fn packet() -> bytes { print("b"); b"go" }
    fn local(stop: bool) -> str {
      sep().join({ if stop { return "exit"; } words().values() })
    }
    fn main() {
      println(join(sep(), words().values().reversed().take(width())));
      println(sep().join(words().keys().map(n => { print(n); str(n) })));
      println(packet().join([parts(), packet(), parts()]).decode());
      println(local(true), local(false));
    }
    "#,
    "swnC:B\nsw0120:1:2\nbvbvatgogogoat\nsswexit A:B:C\n",
  );
}

#[test]
fn join_counts_every_utf8_byte_and_only_visible_view_bytes_at_the_limit() {
  expect(
    r#"
    fn main() {
      let wide = "🐟" * 4194303 + "xy";
      println(wide.join("ab").encode().len(), wide.join("a"), wide.join("").len());
      let view = bytes(8388609).memoryview()[1..];
      println(b"".join([view, view]).len());
      println(b"x".join([view, bytes(8388607)]).len());
      println("".join("z" * 16777216).len());
    }
    "#,
    "16777216 a 0\n16777216\n16777216\n16777216\n",
  );
  for call in [
    r#"("🐟" * 4194303 + "xyz").join("ab")"#,
    r#"("x" * 1048576).join("海" * 8193)"#,
    r#"b"-".join([bytes(8388608).memoryview(), bytes(8388608)])"#,
    r#"("x" * 8388608).join({"1", "2", "3"})"#,
  ] {
    let source = format!(r#"fn main() {{ println("ready"); println({call}.len()); }}"#);
    for out in run(&source) {
      assert!(!out.status.success(), "{call}");
      assert_eq!(out.stdout, b"ready\n", "{call}");
    }
  }
}

#[test]
fn join_resolves_binary_overloads_and_saves_each_value_in_written_order() {
  expect(
    r#"
    fn same<T>(v: T) -> T { v }
    multi fn fetch(k: i32) -> bytes { print("b"); b"B" }
    multi fn fetch(k: bool) -> bytearray { print("a"); b"A" }
    multi fn fetch(k: str) -> memoryview { print("v"); b"/V/".memoryview()[1..2] }
    fn main() {
      let mut data: bytearray = b"old";
      let result = b"-".join([
        data,
        same(fetch(1)),
        fetch(true),
        { data[0] = 78; fetch("part") },
        data,
        { let piece = b"end"; piece },
        same(if false { b"new" } else { data }),
      ]);
      println(result.decode());
      let vs: [bytes | memoryview] = [b"N", b"[2]".memoryview()[1..2]];
      let list: [bytearray | memoryview] = [bytearray(b"Y"), b":3".memoryview()[1..]];
      println(b"".join([vs[0], list[0], vs[1], list[1]]).decode());
    }
    "#,
    "bavold-B-A-V-Nld-end-Nld\nNY23\n",
  );
}
