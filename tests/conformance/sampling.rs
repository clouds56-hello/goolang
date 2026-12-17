use super::expect;

#[test]
fn sampling_guide() {
  super::expect_guide(include_str!("../../rfcs/0076-step-by.md"));
}

#[test]
fn sampling_keeps_collection_order_and_element_context() {
  expect(
    r#"
    fn every<T>(xs: [T], k: i32) -> [T] { xs.step_by(k) }
    fn main() {
      let empty: [str] = [].step_by(1);
      let missing: Option<(int, str)> = zip([], "").step_by(2).last();
      let inferred = [[], range(5).step_by(2)];
      let buffers: [bytearray] = [b"hi", b"x", b"bye"].step_by(2);
      println(empty, missing, inferred, buffers);
      println(every([None, None], 9), every([1n, 2n, 3n], 2));
      println(b"\0\xffxy".step_by(2), bytearray(b"abc").step_by(2));
      let data: bytearray = b"abcde";
      println(memoryview(data)[1..4].step_by(2));
      println({"a": 1, "c": 3, "b": 2}.step_by(2));
      println({5, 1, 4, -2}.step_by(2), frozenset([1, 2, -1]).step_by(2));
      println("ab海🌟\u{301}".step_by(2).enumerate(9));
      println([1, 2, 3, 4].step_by(1), range(8, 0, -2).step_by(3));
    }
    "#,
    concat!(
      "[] Option::None [[], [0, 2, 4]] [bytearray(b'hi'), bytearray(b'bye')]\n",
      "[None] [1, 3]\n",
      "[0, 120] [97, 99]\n",
      "[98, 100]\n",
      "[\"a\", \"b\"]\n",
      "[-2, 4] [-1, 2]\n",
      "[(9, \"a\"), (10, \"海\"), (11, \"́\")]\n",
      "[1, 2, 3, 4] [8, 2]\n",
    ),
  );
}

#[test]
fn sampling_preserves_argument_order_and_snapshot_semantics() {
  expect(
    r#"
    fn items() -> [i32] { print("i"); [1, 2, 3] }
    fn mark(n: i32) -> i32 { print(n); n }
    fn exit_early() -> i32 {
      let xs = items().step_by({ return 7; }).drop(mark(4));
      xs.len()
    }
    fn main() {
      println(items().step_by(mark(2)).take(mark(3)));
      println(step_by(items(), mark(1)).step_by(mark(2)).last());
      println(items() |> step_by(mark(3)) |> first);
      println(items().map(n => mark(n)).step_by(mark(2)).first());
      println(range(0).step_by(mark(2)).len());
      let mut xs = [3, 4, 5];
      let old = xs.step_by({ xs = [9]; 2 });
      println(old, xs);
      println(false && items().step_by(0).len() > 0, exit_early());
      println(range(1000000).step_by(3).any(n => mark(n) == 6));
    }
    "#,
    concat!(
      "i23[1, 3]\n",
      "i12Option::Some(3)\n",
      "i3Option::Some(1)\n",
      "i1232Option::Some(1)\n",
      "20\n",
      "[3, 5] [9]\n",
      "ifalse 7\n",
      "036true\n",
    ),
  );
}

#[test]
fn package_functions_and_local_values_take_precedence() {
  expect(
    r#"
    fn main() {
      println(step_by(4, 3), 4.step_by(3), 4 |> step_by(3));
      let step_by = (s: str) => s.len();
      println(step_by("hello"));
    }
    fn step_by(x: i32, y: i32) -> i32 { x * y }
    "#,
    "12 12 12\n5\n",
  );
}

#[test]
fn range_positions_and_reductions_survive_extreme_steps() {
  expect(
    r#"
    fn main() {
      let n = 2147483647;
      let r = range(n);
      println(r.step_by(2).len(), r.step_by(2).last(), r.step_by(2)[1073741823]);
      println(r.step_by(2).get(1073741824), r.step_by(2).get(-1));
      println(r.step_by(2).drop(1073741824).step_by(n).reversed().first());
      println(r.step_by(n).reversed().step_by(n), r.step_by(46341).step_by(46341));
      println(r.reversed().step_by(46341).step_by(46341), r.step_by(2)[1073741824..]);
      let a = range(-2147483648, 2147483647, 2147483647);
      println(a.step_by(2), a.step_by(2).sum(0n), a.step_by(2).min(), a.step_by(2).max());
      let b = range(2147483647, -2147483648, -2147483647);
      println(b.step_by(2).all(), b.step_by(2).sum(), b.step_by(1).all());
      println(range(-2147483648, 1, 2).step_by(2).all());
      println(r.step_by(2).sum(0n), r.step_by(2).sum(), r.step_by(2).all());
      println(r.reversed().step_by(2).take(2), r.step_by(7).drop(300000000).first());
    }
    "#,
    concat!(
      "1073741824 Option::Some(2147483646) 2147483646\n",
      "Option::None Option::None\n",
      "Option::None\n",
      "[0] [0]\n",
      "[2147483646] []\n",
      "[-2147483648, 2147483646] -2 Option::Some(-2147483648) Option::Some(2147483646)\n",
      "true 0 false\n",
      "false\n",
      "1152921503533105152 -1073741824 false\n",
      "[2147483646, 2147483644] Option::Some(2100000000)\n",
    ),
  );
}

#[test]
fn strides_compose_with_unicode_slices_reversal_and_numbering() {
  expect(
    r#"
    fn main() {
      let s = "abé海🌙cd";
      for k in 1..10 {
        let saved = s.step_by(k);
        for lo in 0..saved.len()+1 {
          for hi in lo..saved.len()+1 {
            assert(s.step_by(k)[lo..hi].reversed() == saved[lo..hi].reversed());
            assert(s.step_by(k).reversed()[lo..hi] == saved.reversed()[lo..hi]);
            assert(s.reversed().step_by(k).drop(lo).take(hi-lo).reversed()
              == list(s).reversed().step_by(k)[lo..hi].reversed());
            for j in 1..5 {
              assert(s.step_by(k).reversed()[lo..hi].step_by(j)
                == saved.reversed()[lo..hi].step_by(j));
            }
          }
        }
      }
      let xs = s.enumerate(1).step_by(2).zip("X🌍YZ".reversed()).step_by(3);
      println(xs);
      let mut out: [str] = [];
      for (i, c) in s.step_by(2).enumerate() {
        if i == 1 { continue; }
        out = out + [c];
      }
      println(out);
      println(s.step_by(2).position(c => c == "🌙"), s.step_by(3).find_first(c => c == "海"));
      let fs = [() => (i, c) for (i, c) in s.enumerate(1).step_by(2).reversed()];
      println([f() for f in fs]);
    }
    "#,
    concat!(
      "[((1, \"a\"), \"Z\"), ((7, \"d\"), \"X\")]\n",
      "[\"a\", \"🌙\", \"d\"]\n",
      "Option::Some(2) Option::Some(\"海\")\n",
      "[(7, \"d\"), (5, \"🌙\"), (3, \"é\"), (1, \"a\")]\n",
    ),
  );
}

#[test]
fn callable_fields_share_the_method_spelling() {
  expect(
    r#"
    struct Reader { step_by: (str) => str }
    fn reader() -> Reader {
      print("r");
      Reader { step_by: s => s + "!" }
    }
    fn main() {
      println(reader().step_by("x"), [1, 2, 3].step_by(2));
    }
    "#,
    "rx! [1, 3]\n",
  );
}

#[test]
fn invalid_steps_and_sampled_bounds_fail_before_later_arguments() {
  for (expr, trace) in [
    ("range(0).step_by(mark(0)).len()", "0"),
    ("zip().step_by(mark(-1)).first()", "-1"),
    ("range(3).step_by(mark(0)).take(mark(3))", "0"),
    ("range(mark(2)).step_by(mark(-3)).get(mark(0))", "2-3"),
    ("range(6).step_by(mark(3))[mark(2)]", "32"),
    ("range(6).step_by(mark(3))[mark(0)..mark(3)].last()", "303"),
    ("range(0).step_by(mark(4)).step_by(mark(0))", "40"),
    ("range(7).step_by(-2147483648).sum()", ""),
  ] {
    let src = format!(
      "fn mark(n: i32) -> i32 {{ print(n); n }}
      fn main() {{ let result = {expr}; }}"
    );
    for (target, out) in ["CPython", "Wasm"].into_iter().zip(super::run(&src)) {
      assert!(!out.status.success(), "{target} accepted {expr}");
      assert_eq!(out.stdout, trace.as_bytes(), "{target} evaluating {expr}");
    }
  }
}

#[test]
fn later_arguments_cannot_reassign_an_earlier_stride_or_input() {
  expect(
    r#"
    fn main() {
      let mut k = 2;
      let old = range(13).step_by(k).take({ k = 3; 4 });
      println(old, k);
      let pairs = zip("ab🌙cde茶".step_by(k), range({ k = 1; 4 }));
      println(pairs, k);
      let mut words = "海星空鳥";
      let items = words.step_by({ words = "🌙"; 2 });
      println(items, words);
      let mut letters: bytearray = b"Hello!";
      let buf = memoryview(letters).step_by({ letters[0] = 88; 3 });
      println(buf, letters);
      let mut xs = [2, 4, 6, 8];
      let first = xs.step_by(2).get({ xs = []; 1 });
      println(first, xs);
    }
    "#,
    concat!(
      "[0, 2, 4, 6] 3\n",
      "[(\"a\", 0), (\"c\", 1), (\"茶\", 2)] 1\n",
      "[\"海\", \"空\"] 🌙\n",
      "[72, 108] bytearray(b'Xello!')\n",
      "Option::Some(6) []\n",
    ),
  );
}
