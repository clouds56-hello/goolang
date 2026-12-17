use super::{expect, run};

#[test]
fn binary_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0101_binary_result_context.md"));
}

#[test]
fn binary_context_preserves_source_order_and_snapshot_values() {
  expect(
    r#"
    fn mark(s: str, n: i32) -> i32 { print(s); n }
    fn key() -> bytes { print("k"); b":" }
    fn fill() -> memoryview { print("p"); b"(.)".memoryview()[1..2] }
    fn main() {
      let mut raw: bytearray = ({ print("a"); b"xy" } + b":z")
        .upper()[mark("b", 0)..mark("c", 4)]
        .split(key())[mark("i", 0)].rjust(mark("w", 4), fill());
      let saved = raw.memoryview();
      raw[0] = 33;
      println(raw.decode(), saved.decode(), saved.readonly);
      let head: bytearray = partition({ print("l"); b"tm:code" }, key()).0.title();
      println(head.decode());
      let last: bytearray = b"old:end".rpartition(b":").2.upper().append(33);
      println(last.decode());
      let keep: bytearray = ({ let s = 4; b"ab".center(s, b"!") }).upper();
      println(keep.decode());
    }
    "#,
    "abckiwp!.XY ..XY false\nlkTm\nEND!\n!AB!\n",
  );
}

#[test]
fn binary_context_distinguishes_union_members_and_defaults() {
  expect(
    r#"
    type Blob = bytearray;
    type Parts = [Blob];
    type Triple = (Blob, Blob, Blob);
    multi fn kind(x: bytes) -> str { "bytes" }
    multi fn kind(x: Blob) -> str { "array" }
    fn word(s: Blob) -> str { kind(s) }
    fn triple() -> Triple { b"a:b:c".rpartition(b":") }
    fn main() {
      let mut raw = b" w ".strip();
      let first: Blob | None = b"a".upper();
      let ambiguous: bytes | Blob = b"c".upper();
      let choices: Parts | bool = b"hi\nok".splitlines();
      let both: [bytes] | Parts = b"a:b".rsplit(b":");
      let row: Triple | None = partition(b"1=2", b"=");
      let headers: (bytes, bytes, bytes) | Triple = partition(b"1=2", b"=");
      println(kind(raw), kind(b" a ".strip()), word(b" a ".strip()));
      println(first is Blob, ambiguous is bytes, choices is Parts, both is [bytes]);
      println(row is Triple, headers is Triple);
      let parts: Parts = b"hi\nok".splitlines();
      let named: Blob = b" a:b".split(b":")[0].strip();
      println(kind(parts[0]), kind(named), kind(triple().2));
      let label: str | Blob = "key=45".partition("=").0.upper();
      let value: str | Blob = "key=45".split("=")[1][..];
      println(label, value);
    }
    "#,
    concat!(
      "bytes bytes array\n",
      "true true true true\n",
      "true false\n",
      "array array array\n",
      "KEY 45\n",
    ),
  );
}

#[test]
fn binary_context_respects_bindings_inside_receiver_expressions() {
  expect(
    r#"
    fn source() -> bytes { b"xyz" }
    fn main() {
      let tag: str | bytearray = ({ let source = () => " local "; source() }).strip();
      let id: str | bytearray = (if true {
        let source = () => "x123";
        source()
      } else { "n" })[1..];
      let key: str | bytearray = (match true {
        true => { let source = () => "k=v"; source() },
        false => "other",
      }).partition("=").0;
      let fields: str | bytearray = (loop {
        let source = () => "A|B";
        break source();
      }).split("|")[1];
      let text: str | bytearray = ({ let source = () => "/"; source() }).join(["a", "b"]);
      println(tag, id, key, fields, text, source().decode());
      let outer: bytearray = ({ let source = () => true; if source() { b"up" } else { b"down" } }).upper();
      println(outer.decode());
    }
    "#,
    "local 123 k B a/b xyz\nUP\n",
  );
}

#[test]
fn binary_context_follows_nested_editable_results() {
  expect(
    r#"
    fn sample<T>(x: T) -> T { x }
    fn main() {
      let mut values: [bytearray] = [
        b"Hello".lower(), b"Hello".swapcase(), capitalize(b"hi!"),
        b"...hi...".lstrip(b"."), rstrip(b"...hi...", b"."),
        b"x".ljust(3), b"Hi".removeprefix(b"H"), removesuffix(b"Hi", b"i"),
        b"+2".zfill(4), expandtabs(b"A\tB", 4), translate(b"Q!", None, b"Q"),
        replace(b"X.Y", b".", b"+"), (b"?" * 3)[1..], b":".join([b"A", b"B"]),
      ];
      let view = values[0].memoryview();
      values[0] = b"other".title();
      println(view.decode(), "|".join(values.map(item => item.decode())));
      let flag = true;
      let nested: Option<bytearray> = Option::Some(sample(b"[ok]")[1..3].upper());
      let mixed: [bytearray] = [
        (if flag { b"a" } else { b"b" }).upper(),
        (match flag { true => b"B", false => b"b" }).lower(),
        (loop { break b"cd"; })[..1],
        b"read".capitalize().with_byte(3, ord(b"l")),
      ];
      let mut group = mixed;
      group[2] = b"c".upper().extend([33]);
      println(nested.unwrap_or(b"?").decode(), ",".join(group.map(x => x.decode())));
    }
    "#,
    "hello Other|hELLO|Hi!|hi...|...hi|x  |i|H|+002|A   B|!|X+Y|??|A:B\nOK A,b,C!,Real\n",
  );
}

#[test]
fn binary_context_handles_early_returns_and_the_size_limit() {
  expect(
    r#"
    fn token() -> bytes { print("x"); b":" }
    fn prefix(stop: bool) -> bytearray {
      ({ print("p"); b" ab :xy" })
        .partition({ if stop { return b"end"; } token() }).0.strip()
    }
    fn slice(stop: bool) -> bytearray {
      b"abc"[{ print("s"); if stop { return b"-"; } 1 }..{ print("e"); 3 }]
    }
    fn main() {
      println(prefix(true).decode(), prefix(false).decode());
      println(slice(true).decode(), slice(false).decode());
      let mut wide: bytearray = b"z".rjust(16777216, b"!");
      let mut data: bytearray = b"+".replace(b"+", b"Y" * 16777216);
      let before = data.memoryview();
      data[0] = 88;
      println(wide.len(), wide[0], data.len(), before[0], data[0]);
    }
    "#,
    "ppxend ab\nsse- bc\n16777216 33 16777216 89 88\n",
  );
}

#[test]
fn binary_context_preserves_checks_on_sizes_and_fill_bytes() {
  for call in [
    r#"b"z".rjust(16777217)"#,
    r#"b"ab".replace(b"a", b"c" * 16777216)"#,
    r#"b"\t".expandtabs(16777217)"#,
    r#"center(b"abc", 8, b"--")"#,
  ] {
    let src =
      format!(r#"fn main() {{ println("ready"); let a: bytearray = {call}; println(a.len()); }}"#);
    for out in run(&src) {
      assert!(!out.status.success(), "{call}");
      assert_eq!(out.stdout, b"ready\n", "{call}");
    }
  }
}
