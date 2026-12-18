use super::{expect, run};

#[test]
fn sequence_remove_guide() {
  super::expect_guide(include_str!("../../rfcs/0119-sequence-remove.md"));
}

#[test]
fn remove_omits_only_the_first_match_and_can_infer_an_empty_list() {
  expect(
    r#"
    fn main() {
      let list = [3, 7, 3];
      let copy = () => list;
      println(list.remove(3), remove(list, 7), list.remove(2));
      println(copy(), list.remove(3).remove(3).remove(3));
      let empty: [int] = [].remove(7);
      println(empty, [].remove(2n), [None, None].remove(None));
      println([[]].remove([2]), [[], [1n], []].remove([]));
    }
    "#,
    "[7, 3] [3, 3] [3, 7, 3]\n[3, 7, 3] [7]\n[] [] [None]\n[[]] [[1], []]\n",
  );
}

#[test]
fn numeric_comparisons_and_union_tags_follow_value_search() {
  expect(
    r#"
    fn main() {
      let xs = [1n, 2n, 3n];
      println(xs.remove(2.0), xs.remove(2.25), xs.remove(1 + 0j));
      println([9007199254740993n, 9007199254740992n].remove(9007199254740992.0));
      let nan = float("nan");
      println([nan, 1.0].remove(nan).len(), [-0.0, 0.0].remove(0.0));
      let words: [str | None] = [None, "a", None];
      println(words.remove(None), words.remove("a"));
    }
    "#,
    "[1, 3] [1, 2, 3] [2, 3]\n[9007199254740993]\n2 [0.0]\n[\"a\", None] [None, None]\n",
  );
}

#[test]
fn removal_supports_structural_equality() {
  expect(
    r#"
    struct Part { id: i32, tags: [str] }
    fn main() {
      let a = Part { id: 4, tags: ["a"] };
      let b = Part { id: 9, tags: [] };
      let parts = [a, b, a].remove(Part { id: 4, tags: ["a"] });
      println(parts.map(p => p.id));
      println([{1: 2}, {1: 3}].remove({1: 2}));
      println([{1,}, {2,}].remove(frozenset([1])));
      let buffers: [bytearray] = [b"a", b"b"].remove(b"a");
      println(buffers);
    }
    "#,
    "[9, 4]\n[{1: 3}]\n[{2,}]\n[bytearray(b'b')]\n",
  );
}

#[test]
fn removing_a_byte_preserves_snapshots_and_handles_both_integer_widths() {
  expect(
    r#"
    fn main() {
      let mut packet: bytearray = b"gooo";
      let old = packet.memoryview();
      packet = packet.remove(111n);
      println(packet, old.tobytes());
      println(remove(b"goo", ord("g")), b"ab".remove(97).remove(98).append(99));
      let input = bytearray([0, 255, 0, 255]);
      println(input.remove(255n).hex(), input.remove(0).hex(), input.remove(7).hex());
      println(bytearray().remove(255));
    }
    "#,
    concat!(
      "bytearray(b'goo') b'gooo'\n",
      "bytearray(b'oo') bytearray(b'c')\n",
      "0000ff ff00ff 00ff00ff\n",
      "bytearray(b'')\n",
    ),
  );
}

#[test]
fn expected_types_overloads_and_callback_values_can_select_removal() {
  expect(
    r#"
    fn keep<T>(x: T) -> T { x }
    multi fn key(n: i32) -> int { int(n) }
    multi fn key(n: bool) -> str { "a" }
    fn main() {
      let drop: ([int], i32) => [int] = remove;
      let strip: (bytearray, int) => bytearray = remove;
      println(drop([1, 2], 1), strip(b"aa", 97));
      let d: [int] = keep([1, 2]).remove(2);
      println(d, keep([]).remove("x"), [1, 2].remove(key(1)), [].remove(key(false)));
      let xs: [[int]] = [[]].remove([]);
      println(xs, [[]].remove([2]).append([]));
    }
    "#,
    "[2] bytearray(b'a')\n[1] [] [2] []\n[] [[], []]\n",
  );
}

#[test]
fn direct_rows_keep_logical_order_on_hits_and_misses() {
  expect(
    r#"
    fn main() {
      for i in [-2147483648, -1, 0, 1, 2, 4, 9, 2147483647] {
        let rows = (0..11).reversed().step_by(2);
        assert(rows.remove(i) == (0..11).reversed().step_by(2).remove(i));
        let pairs = zip(0..9, "茶竹茶").reversed();
        assert(pairs.remove((i, "茶")) == zip(0..9, "茶竹茶").reversed().remove((i, "茶")));
      }
      let words = "竹茶竹芽";
      println(words.reversed().remove("竹"));
      println(words.enumerate().remove((2, "竹")));
      println({1: 9, 2: 2, 3: 9}.values().remove(9));
      println((2, 3, 2)[..].remove(2), b"goo".reversed().remove(111));
      println(range(2147483647).reversed().take(4).remove(2147483645));
    }
    "#,
    concat!(
      "[\"芽\", \"茶\", \"竹\"]\n",
      "[(0, \"竹\"), (1, \"茶\"), (3, \"芽\")]\n",
      "[2, 9]\n",
      "[3, 2] [111, 103]\n",
      "[2147483646, 2147483644, 2147483643]\n",
    ),
  );
}

#[test]
fn receiver_probe_and_early_exits_keep_their_order() {
  expect(
    r#"
    fn key(n: i32) -> i32 { print("k"); n }
    fn test(c: bool) -> i32 {
      let a = [1, 2].remove({ if c { return 7; } 2 });
      a.len()
    }
    fn main() {
      let mut n = 0;
      let x = { n += 2; [n, n + 1] }.remove({ n += 1; n });
      println(x, n);
      let y = { print("s"); [] }.remove(key(2));
      let z = range(key(7)).reversed().remove(key(5));
      println(y, z);
      let w = loop {
        let d = [1].remove({ break 47; });
        break d.len();
      };
      println(test(true), test(false), w);
    }
    "#,
    "[2] 3\nskkk[] [6, 4, 3, 2, 1, 0]\n7 1 47\n",
  );
}

#[test]
fn exiting_from_a_probe_keeps_the_sequence_type_for_other_branches() {
  expect(
    r#"
    multi fn width(xs: [i32]) -> i32 { 32 }
    multi fn width(xs: [int]) -> i32 { 64 }
    fn check(skip: bool) -> i32 {
      let a = if skip { [1n].reversed().remove({ return 1; }) } else { [4] };
      let b = if skip { [1n].remove({ return 2; }) } else { [4] };
      width(a) + width(b)
    }
    fn main() { println(check(false), check(true)); }
    "#,
    "128 1\n",
  );
}

#[test]
fn one_match_can_bring_a_long_list_within_the_output_limit() {
  expect(
    r#"
    fn main() {
      let xs = range(4194305).reversed().remove(3);
      println(xs.len(), xs[0], xs[4194301], xs[4194303]);
      let data = bytearray(16777216).remove(1);
      println(data.len(), data[16777215]);
    }
    "#,
    "4194304 4194304 2 0\n16777216 0\n",
  );
}

#[test]
fn invalid_bytes_and_oversized_lists_fail_after_the_probe() {
  for (source, item) in [
    ("range(2147483647).reversed()", "1"),
    ("range(4194305).reversed()", "-1"),
    ("[1] * 4194304 + [2]", "0"),
    ("bytearray()", "-1"),
    (r#"b"x""#, "256n"),
    (r#"b"x""#, "1n << 99"),
  ] {
    let program = format!(
      r#"fn main() {{
        print("s");
        ({source}).remove({{ print("v"); {item} }});
        print("never");
      }}"#
    );
    for result in run(&program) {
      assert!(!result.status.success(), "{program}");
      assert_eq!(result.stdout, b"sv", "{program}");
    }
  }
}
