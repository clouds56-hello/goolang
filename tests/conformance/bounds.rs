use super::{expect, run};

#[test]
fn search_bounds_guide() {
  super::expect_guide(include_str!("../../rfcs/0052-search-bounds.md"));
}

#[test]
fn bounds_preserve_absolute_positions_and_distinguish_invalid_windows() {
  expect(
    r#"
    fn main() {
      let s = "🐟.é🐟.é";
      println(s.find("é", 2), s.rfind("é", 0, -1), s.index("🐟", 1), s.rindex("🐟", 1, 4));
      println(find(s, ".", -4), s |> count("🐟", -4, None), s.find("é🐟", 2, 3));
      println(s.startswith("🐟.", -3, -1), s.endswith(".é", None, 3), s.endswith("é", None, -1));
      println(s.find("", 6), s.rfind("", 6), s.count("", 6), s.startswith("", 6), s.endswith("", 6));
      println(s.find("", 7), s.rfind("", 7), s.count("", 7), s.startswith("", 7), s.endswith("", 7));
      println(s.find("", 1, 0), s.rfind("", 2, 1), s.count("", 1, -6), s.startswith("", 3, 0));
      println(s.count("", -2147483648, 2147483647), s.rindex("", None, 0), "".index("", -1, None));
      println("aaa".index("aa", 1), "aaaaa".count("aa", 1, 4), "e\u{301}é".find("é", -1));
    }
    "#,
    concat!(
      "2 2 3 3\n",
      "4 1 -1\n",
      "true true false\n",
      "6 6 1 true true\n",
      "-1 -1 0 false false\n",
      "-1 -1 0 false\n",
      "7 0 0\n",
      "1 1 2\n",
    ),
  );
}

#[test]
fn replacement_counts_select_the_first_matches_and_preserve_snapshots() {
  expect(
    r#"
    fn main() {
      println("aaaaa".replace("aa", "!", 1), "aaaaa".replace("aa", "!", -2147483648));
      println("abc".replace("", "·", 0), "abc".replace("", "·", 2), "".replace("", "x", 2));
      println("🍎茶".replace("", "🍐", 2147483647), "aaa".replace("a", "aa", 2));
      let mut data: bytearray = b"\xff\0\xff\0";
      let view = memoryview(data);
      let old = bytearray(b"\xff");
      let new = memoryview(b"\x00\x01");
      let saved: bytearray = data.replace(old, new, 0);
      let changed: bytearray = data.replace(old, new, 1);
      let trimmed: bytes = view.replace(new[0..1], b"", -2);
      data[0] = 10;
      println(saved.hex(), changed.hex(), trimmed.hex(), data.hex());
      println(view.index(old, 1, -1), data.rindex(b"\0", -3), saved.count(new[0..1], -3, -1));
      println(data.find(old, None, None), view.rfind(old, 3), view.startswith(old, 0, 1));
    }
    "#,
    "!aaa !!a\nabc ·a·bc x\n🍐🍎🍐茶🍐 aaaaa\nff00ff00 000100ff00 ffff 0a00ff00\n2 3 1\n2 -1 true\n",
  );
}

#[test]
fn operands_run_in_order_before_search_or_replacement() {
  expect(
    r#"
    fn log(s: str) -> str { print(s); s }
    fn n(i: i32) -> i32 { print(i); i }
    fn omit() -> None { print("N"); None }
    fn early() -> i32 {
      "bad".find("a", { return 91; }, n(5))
    }
    fn main() {
      println(log("a:b:c").find(log(":"), n(2), n(5)));
      println(log("xxy") |> rindex(log("x"), omit(), n(2)));
      println(count(log("xx"), log(""), n(1), omit()));
      println(replace(log("aaa"), log("a"), log("Z"), n(1)));
      let mut s = "a:b:c";
      let idx = s.find({ s = "x"; ":" }, 2, 4);
      println(idx, s, early());
      println(3.index(4), index(1, 2));
      let rows = [[], ["a".find("a", None, 0), "y".rindex("y")]];
      println(rows);
    }
    fn index(a: i32, b: i32) -> i32 { a * 10 + b }
    "#,
    "a:b:c:253\nxxyxN21\nxx1N2\naaaaZ1Zaa\n3 x 91\n34 12\n[[], [-1, 0]]\n",
  );
}

#[test]
fn only_selected_replacements_count_toward_the_byte_limit() {
  expect(
    r#"
    fn main() {
      let text = "🍐" * 4096;
      let many = "🍎" * 1025;
      let partial = text.replace("🍐", many, 4092);
      println(partial.len(), partial.find("🍐", -5), partial.count("🍐", -8));
      println(text.replace("🍐", many, 0) == text);
      let data = b"a" * 1048576;
      let full = data.replace(b"", b"x" * 15, 1048576);
      println(full.len(), full.rfind(b"a", -3), full.count(b"", -32));
      println(data.replace(b"miss", b"x" * 65536, 2147483647).len());
    }
    "#,
    "4194304 4194300 4\ntrue\n16777216 16777215 33\n1048576\n",
  );
}

#[test]
fn search_within_valid_windows_agrees_with_offset_adjusted_slices() {
  expect(
    r#"
    fn at(pos: i32, start: i32) -> i32 { if pos < 0 { -1 } else { pos + start } }
    fn main() {
      for s in ["", "a", "aaa", "abababa", "a🍐b🍐", "e\u{301}", "\0a\0"] {
        for i in 0..=s.len() {
          for j in i..=s.len() {
            let window = s[i..j];
            for p in ["", "a", "b", "aa", "aba", "🍐", "e", "\u{301}", "é", "\0"] {
              assert(s.find(p, i, j) == at(window.find(p), i));
              assert(s.rfind(p, i, j) == at(window.rfind(p), i));
              assert(s.count(p, i, j) == window.count(p));
              assert(s.startswith(p, i, j) == window.startswith(p));
              assert(s.endswith(p, i, j) == window.endswith(p));
              if window.find(p) >= 0 {
                assert(s.index(p, i, j) == s.find(p, i, j));
                assert(s.rindex(p, i, j) == s.rfind(p, i, j));
              }
            }
          }
        }
      }
    }
    "#,
    "",
  );
}

#[test]
fn required_search_misses_and_excessive_replacements_fail() {
  for body in [
    r#""a".index("x")"#,
    r#""abc".rindex("b", -1)"#,
    r#""".index("", 1)"#,
    r#""abc".rindex("", 1, 0)"#,
    r#"b"abc".index(b"ab", 0, 1)"#,
    r#"bytearray(b"\xff").rindex(b"\xff", -2, -1)"#,
    r#"memoryview(b"x").index(b"", 2, None)"#,
    r#"("🍐" * 4096).replace("🍐", "🍎" * 1025, 4093)"#,
    r#"(b"a" * 1048576).replace(b"", b"x" * 15, 1048577)"#,
    r#"(b"a" * 1048576).replace(b"", b"x" * 15, -2147483648)"#,
    r#"("a" * 65536).replace("a", "x" * 65536, 2147483647)"#,
  ] {
    for output in run(&format!("fn main() {{ {body}; println(42); }}")) {
      assert!(!output.status.success(), "{body} should fail");
      assert!(output.stdout.is_empty(), "{body} continued after failure");
    }
  }
}

#[test]
fn searches_cross_word_and_block_boundaries_without_overlaps() {
  expect(
    r#"
    fn main() {
      let block = 65536;
      for shift in [-7, -5, -4, -3, -2, -1, 0, 1, 2, 3, 5] {
        let pos = block + shift;
        let s = "a" * pos + "🍐é|" + "a" * (block - shift);
        assert(s.find("🍐é|") == pos);
        assert(s.rindex("🍐é|", 2, -1) == pos);
        assert(s.index("🍐é|", 3, -4) == pos);
        assert(s.rfind("é|a") == pos + 1);
        assert(s.count("a🍐é|a") == 1);
        assert(s.count("a🍐é|a", 0, pos + 3) == 0);
        assert(s.endswith("a🍐é|", None, pos + 3));
      }
      let octets = b"\x80\0\xff\x7f" * 4097;
      for p in [b"\x80", b"\0", b"\xff", b"\x7f"] {
        assert(octets.count(p, 1, -3) == 4096);
        assert(octets.index(p, 3, 7) == octets.rindex(p, 3, 7));
        assert(octets.rfind(p, 1, -2) == octets.find(p, -6, -2));
      }
      assert(octets.find(b"\x01") == -1);
      assert(octets.rfind(b"\xfe") == -1);
      let data = b"a" * (block * 3 + 1);
      assert(data.count(b"aaa") == block);
      assert(data.count(b"aaa", 1, -1) == block - 1);
      let long = b"ab" * 35000;
      let seq = b"?" + long * 4 + b"a";
      assert(seq.find(long, 2) == 3);
      assert(seq.rfind(long) == 210001);
      assert(seq.count(long) == 4);
      assert(seq.count(long, 2) == 3);
      assert(seq.count(long, 1, 70001) == 1);
      assert(seq.startswith(long, 1));
      assert(seq.endswith(long, 0, -1));
    }
    "#,
    "",
  );
}
