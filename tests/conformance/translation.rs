use super::{expect, run};

#[test]
fn translation_guide() {
  super::expect_guide(include_str!("../../rfcs/0087-translation-tables.md"));
}

#[test]
fn unicode_keys_remain_in_order_and_expansions_do_not_feed_back() {
  expect(
    r#"
    type Word = str;
    fn main() {
      let mut table = Word::maketrans("é🌙éxa", "bc界!b", "xx·");
      println(table.keys(), table[233], table[127769], table[120].len());
      let apply = (s: str) => s.translate(table);
      table[ord("é")] = "ab";
      table[ord("b")] = "a";
      let s = "aé🌙x·bé";
      println(apply(s), s.translate(table), translate(s, {97: "b", 98: "a"}));
      let names = str::maketrans({"a": "bb", "b": "🦀", "🦀": "", "A": "é"});
      println(names.keys(), "ab🦀A".translate(names));
      println("é".translate({-1: "q", 1114112: "r", 55296: "s"}));
      println("pass".translate({}), "keep".translate(str::maketrans(dict())));
      let many = str::maketrans("123456789a", "abcdefghi界");
      println("1aA90".translate(many), "".translate(many).len());
      println((chr(0) + chr(1114111)).translate({0: "zero", 1114111: "!"}));
    }
    "#,
    concat!(
      "[233, 127769, 120, 97, 183] 界 c 0\nb界cbé babcaé bé🌙x·aé\n",
      "[97, 98, 129408, 65] bb🦀é\né\npass keep\na界Ai0 0\nzero!\n",
    ),
  );
}

#[test]
fn translate_all_octets_and_only_visible_parts_of_views() {
  expect(
    r#"
    type Raw = bytes;
    type Mutable = bytearray;
    fn main() {
      let ramp = bytes(range(256));
      let reverse = bytes(range(255, -1, -1));
      let table = Raw::maketrans(ramp, bytearray(reverse));
      println(table.len(), ramp.translate(table) == reverse, reverse.translate(table) == ramp);
      let left = memoryview(b"+aba+")[1..4];
      let right = memoryview(bytearray(b".xya."))[1..][..3];
      let map = Mutable::maketrans(left, right);
      let tab = memoryview(b"?" + map + b"!")[1..257];
      let remove = memoryview(b"a!!b")[1..3];
      let mut data: bytearray = b"ab!+!\x00\xff";
      let view = data.memoryview()[..5][1..4];
      let result: bytearray = data.translate(tab, remove);
      let saved: bytes = translate(view, bytearray(table), bytearray(b"+"));
      data[..] = b"hello";
      println(result.hex(), saved.hex(), view.translate(None).hex(), data.decode());
      println(b"ab!\x00\xff".translate(None, bytearray(b"!\x00")).hex());
      println(b"ab".translate(Raw::maketrans(b"ab", b"bc"), b"b").decode());
      println(ramp.translate(None, ramp).len(), b"x".translate(bytes::maketrans(b"", b"")).hex());
    }
    "#,
    "256 true true\n61792b00ff 9dde 62212b hello\n6162ff\nb\n0 78\n",
  );
}

#[test]
fn binary_translation_folds_forward_constants_and_skips_dead_lengths() {
  expect(
    r#"
    type Data = bytes;
    const SHIFTED: bytes = b"a-bc".translate(TABLE, b"-");
    const RAW: bytes = translate(SHIFTED, None, b"b");
    const SWAP: bytes = b"\x00\xff".translate(bytearray::maketrans(b"\xff\x00", b"\x00\xff"));
    const SKIP: bool = true || b"".translate(b"") == bytes::maketrans(b"a", b"");
    const TABLE: bytes = Data::maketrans(b"abb", b"bcd");
    fn main() {
      println(SHIFTED.decode(), RAW.decode(), SWAP.hex(), SKIP, TABLE.len());
      println(SHIFTED == translate(b"a-bc", Data::maketrans(b"abb", b"bcd"), b"-"));
    }
    "#,
    "bdc dc ff00 true 256\ntrue\n",
  );
}

#[test]
fn operands_run_once_in_order_and_early_exits_and_snapshots_survive() {
  expect(
    r#"
    fn mark(n: i32, s: str) -> str { print(n); s }
    fn raw(s: str) -> bytes { print(s); s.encode() }
    fn exit_map() -> i32 {
      str::maketrans(mark(1, "a"), { return 7; }, mark(3, ""))
    }
    fn exit_raw() -> i32 {
      raw("s").translate({ return 8; }, raw("d"))
    }
    fn exit_text(m: Option<dict<i32, str>>) -> Option<str> {
      Option::Some(mark(2, "a").translate(m?))
    }
    fn exit_make() -> i32 { bytes::maketrans({ return 9; }, raw("to")) }
    fn exit_pairs() -> i32 { str::maketrans({ return 6; }) }
    fn main() {
      println(mark(0, "xy!").translate(str::maketrans(mark(1, "xy"), mark(2, "yx"), mark(3, "!"))));
      println(translate(raw("ab!"), bytes::maketrans(raw("a"), raw("z")), raw("!")).decode());
      println(exit_map(), exit_raw(), exit_make(), exit_pairs(), exit_text(Option::None));
      let mut a: bytearray = b"xy";
      let mut table = bytes::maketrans(b"x", b"X");
      let v = a.translate(table, { table = b""; a = b"a"; b"y" });
      println(a.decode(), table.len(), v.decode());
      let mut x = "before";
      let y = x.translate({ x = "after"; {98: "B"} });
      println(x, y);
    }
    "#,
    "0123yx\nab!az!zb\n1s27 8 9 6 Option::None\na 0 X\nafter Before\n",
  );
}

#[test]
fn translation_calls_follow_method_and_lexical_priority() {
  expect(
    r#"
    struct Badge { prefix: str }
    impl Badge {
      fn translate(self, text: str = "hello") -> str { self.prefix + text }
    }
    struct Holder { translate: (i32) => i32 }
    fn main() {
      let badge = Badge { prefix: "+" };
      println(badge.translate(), translate(badge, text: "world"));
      let h = Holder { translate: n => n + 2 };
      println(h.translate(4), "a".translate({97: "b"}));
      let translate = (s: str, n: i32) => s * n;
      println("a".translate(3), translate("b", 4), badge.translate("!"), translate(badge));
    }
    "#,
    "+hello +world\n6 b\naaa bbbb +! +hello\n",
  );
}

#[test]
fn translation_checks_dynamic_lengths_after_operand_effects() {
  for (expr, trace) in [
    (
      r#"str::maketrans(mark("é"), mark("ab"), mark("!"))"#,
      "éab!",
    ),
    (r#"str::maketrans({mark(""): mark("x")})"#, "x"),
    (r#"str::maketrans({mark("á"): mark("x")})"#, "áx"),
    (r#"bytes::maketrans(raw("xy"), raw("x"))"#, "xyx"),
    (r#"raw("").translate(raw("bad"), raw("!"))"#, "bad!"),
    (r#"bytearray(raw("abc")).translate(bytes(257))"#, "abc"),
    (r#"raw("a").memoryview().translate(bytes(255))"#, "a"),
  ] {
    let source = format!(
      r#"
      fn mark(s: str) -> str {{ print(s); s }}
      fn raw(s: str) -> bytes {{ mark(s).encode() }}
      fn main() {{ {expr}; println("past"); }}
      "#
    );
    for output in run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, trace.as_bytes(), "{expr}");
    }
  }
}
