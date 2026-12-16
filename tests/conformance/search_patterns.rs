use super::{expect, run};

#[test]
fn search_patterns_guide() {
  super::expect_guide(include_str!("../../rfcs/0053-search-patterns.md"));
}

#[test]
fn every_octet_agrees_with_a_one_byte_pattern() {
  expect(
    r#"
    fn main() {
      let raw = bytes(range(256)) * 2;
      let data = bytearray(raw);
      let view = memoryview(b"!" + raw)[1..];
      for x in 0..256 {
        let n = int(x);
        let p = bytes([x]);
        assert(x in raw && raw.find(x) == x && raw.rfind(n) == x + 256);
        assert(raw.count(x) == 2 && raw.index(n, 1 + x) == x + 256);
        assert(data.rindex(x, None, -256) == x && data.count(n, -256) == 1);
        assert(view.index(n) == x && view.rindex(x, 0, 256) == x);
        for i in [-513, -255, 0, x, 256, 513] {
          assert(view.find(n, i) == view.find(p, i));
          assert(data.rfind(x, 0, i) == data.rfind(p, 0, i));
          assert(raw.count(n, i, -1) == raw.count(p, i, -1));
        }
      }
      assert(b"".count(0) == 0 && b"".count(b"") == 1);
      assert(b"\0".find(0, 1) == -1 && b"\0".find(b"", 1) == 1);
    }
    "#,
    "",
  );
}

#[test]
fn affix_tuples_keep_aliases_and_contextual_results() {
  expect(
    r#"
    type Header = (bytearray, memoryview, bytes);
    fn matches(h: Header, input: bytes) -> bool {
      input.startswith(h)
    }
    fn main() {
      let view = memoryview(b"xyz")[1..];
      let h: Header = (b"A", view, b"\0");
      println(matches(h, b"yz!"), matches(h, b"\0"), matches(h, b"x"));
      let prefixes = [("𝄞", "Ａ"), ("a", "b")];
      println(prefixes.map(ps => "𝄞music".startswith(ps)));
      let chosen = if true { ("hi", "") } else { ("", "x") };
      println("𝄞".startswith(chosen, 1), "𝄞".endswith(chosen, 2), "".endswith(()));
      let xs = [[], [b"hi".rindex(105n), view.count(121)]];
      let ys = [[], ["abc".startswith(("x", "a")), view.endswith((b"x", b"z"))]];
      println(xs, ys);
    }
    "#,
    "true true false\n[true, false]\ntrue false false\n[[], [1, 1]] [[], [true, true]]\n",
  );
}

#[test]
fn search_arguments_preserve_order_and_early_exits() {
  expect(
    r#"
    fn mark(x: str) -> str { print(x); x }
    fn n(x: i32) -> i32 { print(x); x }
    fn empty() { print("E"); }
    fn early() -> i32 { b"".count(2 ** 80, { return 27; }, n(3)) }
    fn exit_pattern() -> i32 { b"bad".find({ return 42; }, n(1)) }
    fn exit_candidate() -> i32 {
      "x".startswith((mark("x"), { return 88; }, mark("no")), n(3));
      0
    }
    fn main() {
      println(mark("red") |> startswith((mark("r"), mark("no")), n(0), n(2)));
      println(endswith(mark("x"), empty(), n(1), n(2)));
      println(find(mark("aa").encode(), n(97), n(0), n(2)));
      println(early(), exit_pattern(), exit_candidate());
      let mut s = "pear";
      let mut choices = ("p", "t");
      let hit = s.startswith(choices, {
        s = "tea";
        choices = ("tea", "q");
        0
      });
      println(hit, s, choices, ["A", "te"].any(p => s.startswith((p,))));
      let mut data: bytearray = b"\xff!\0";
      let aliases = (data, memoryview(data)[1..]);
      let original = data.startswith(aliases, { data[0] = 42; 0 });
      println(original, data.startswith(aliases), data.endswith(aliases));
      println(data.find(data[0]), data.rindex(int(data[2])), data |> count(42));
    }
    "#,
    concat!(
      "redrno02true\n",
      "xE12false\n",
      "aa97020\n",
      "x27 42 88\n",
      "true tea (\"tea\", \"q\") true\n",
      "true false true\n",
      "0 2 1\n",
    ),
  );
}

#[test]
fn out_of_range_octets_fail_even_without_searchable_data() {
  for body in [
    r#"b"".find(256)"#,
    r#"b"".rfind(-1n, 2, 1)"#,
    r#"bytearray(b"x").count(2 ** 128 + 120n, 2)"#,
    r#"memoryview(b"a").index(353)"#,
    r#"b"".rindex(256n)"#,
    r#"b"a".count(-2147483648, 2, 1)"#,
    r#"b"a".index(97, 1)"#,
    r#"memoryview(b"a").rindex(0n)"#,
    r#"b"".startswith((), 1 / 0)"#,
    r#""a".endswith(("a", chr(-1)))"#,
  ] {
    for output in run(&format!("fn main() {{ {body}; println(42); }}")) {
      assert!(!output.status.success(), "{body} should fail");
      assert!(output.stdout.is_empty(), "{body} continued after failure");
    }
  }
}

#[test]
fn declarations_still_take_precedence_for_octets_and_affix_tuples() {
  expect(
    r#"
    fn main() {
      println(b"x".find(120), find(b"x", 1), b"" |> find(3));
      println("x".endswith(("x", "a")), endswith("y", ("b", "z")));
    }
    fn find(s: bytes, n: i32) -> i32 { s.len() + n }
    fn endswith(s: str, p: (str, str)) -> str { s + p.1 }
    "#,
    "121 2 3\nxa yz\n",
  );
}

#[test]
fn sliced_view_searches_stay_relative_after_edits_and_across_blocks() {
  expect(
    r#"
    fn main() {
      let mut data: bytearray = b"xx\xff\0\xffabc\xff\0\xff!";
      let view = memoryview(data)[1..][1..10];
      let needle = view[0..3];
      data[2] = 9;
      assert(view.find(needle) == 0 && view.rfind(needle) == 6);
      assert(view.index(255n, 1) == 2 && view.rindex(0, -3) == 7);
      assert(view.startswith((b"z", needle)) && view.endswith((needle, b"x")));
      assert(!data.startswith((needle, b"z"), 2));
      assert(view.count(needle) == 2 && view.count(needle[3..]) == 10);
      assert(view.rfind(needle[1..], 0, -1) == 1);
      let long = memoryview(b"!" + b"a" * 65535 + b"\xff\0\xff" + b"x" * 65536)[1..];
      assert(long.index(needle) == 65535);
      assert(long.rfind(needle, 2) == 65535);
      assert(long.count(needle[1..]) == 1);
    }
    "#,
    "",
  );
}
