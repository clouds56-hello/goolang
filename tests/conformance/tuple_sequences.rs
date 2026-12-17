use super::expect;

#[test]
fn tuple_sequences_guide() {
  super::expect_guide(include_str!("../../rfcs/0114-tuple-sequences.md"));
}

#[test]
fn singletons_and_mixed_lengths_keep_their_positional_fields() {
  expect(
    r#"
    fn main() {
      let t = (4, 9, 1, 9);
      let single = (10,);
      println(t.len(), len(t), single.len(), single[0], single.sum());
      println(t.2, t[t[2]], t.get(2), t.get(4), get(t,-1,7));
      println(t.first(), t.last(), t[1..3], t[..=1], t[2..2]);
      let snapshot: [i32] = t[..];
      println(list(t), snapshot == list(t), t[1..].reversed());
      let labels = ("Tea", t, true);
      let (name, marks, _) = labels;
      println(labels.len(), name, marks.1, labels.1[3]);
      println(((), ()).len(), ((), ()).count(()), list((None,)));
    }
    "#,
    concat!(
      "4 4 1 10 10\n",
      "1 9 Option::Some(1) Option::None 7\n",
      "Option::Some(4) Option::Some(9) [9, 1] [4, 9] []\n",
      "[4, 9, 1, 9] true [9, 1, 9]\n",
      "3 Tea 9 9\n",
      "2 2 [None]\n",
    ),
  );
}

#[test]
fn tuple_membership_and_bounded_search_compare_whole_items() {
  expect(
    r#"
    struct Point { x: i32, y: i32 }
    fn main() {
      let ns = (1, 4, 1, 1, 3);
      println(1 in ns, 9 in ns, contains(ns, 3), ns.contains(5));
      println(ns.count(1), ns.count(1, -3, -1), ns.index(1, 1));
      println(ns.index(1, -2), ns.count(1, -2147483648, 2147483647));
      let p = Point { x: 1, y: 2 };
      let pts = (p, Point { x: 2, y: 1 }, p);
      println(p in pts, pts.index(p), pts.count(p, 1));
      println((1, "x") in ((0, "y"), (1, "x")), ([1], [2]).count([2]));
      let items: (i32 | str, i32 | str, i32 | str) = ("tea", 9, "tea");
      println(items[1], items.count("tea"), 9 in items, "Tea" in items);
      println(items.reversed().get(0), items.index(9));
    }
    "#,
    concat!(
      "true false true false\n",
      "3 2 2\n",
      "3 3\n",
      "true 0 1\n",
      "true 1\n",
      "9 2 true false\n",
      "Option::Some(\"tea\") 1\n",
    ),
  );
}

#[test]
fn queries_and_comprehensions_use_the_declared_field_order() {
  expect(
    r#"
    fn main() {
      let ns = (2, 5, 3, 7);
      let mut total = 0;
      for (i, n) in ns.enumerate(1) {
        if n == 5 { continue; }
        total += i * n;
      }
      println(total, [n*n for n in ns if n > 2]);
      println(ns.zip("abc"), ns.step_by(2), ns.drop(2).take(1));
      println(ns.reversed().step_by(2), ns[1..].enumerate().reversed()[1]);
      let pairs = ((1, "x"), (3, "z"));
      for (code, label) in pairs { print(label, code); }
      println();
      println(ns[..].sum(), ns.sum(1n), ns.fold(0, (s,x) => s*10+x));
      println(ns.min(), ns.max(), ns.sorted(), (0, 1).any(), (0, 1).all());
      println((2147483647, 1).sum(), (2147483647, 1).sum(0n));
      println((0.5, 1.5).sum(), (1j, 3j).sum());
    }
    "#,
    concat!(
      "39 [25, 9, 49]\n",
      "[(2, \"a\"), (5, \"b\"), (3, \"c\")] [2, 3] [3]\n",
      "[7, 5] (1, 3)\n",
      "x 1z 3\n",
      "17 18 2537\n",
      "Option::Some(2) Option::Some(7) [2, 3, 5, 7] true false\n",
      "-2147483648 2147483648\n",
      "2.0 4j\n",
    ),
  );
}

#[test]
fn conversions_joins_and_set_relations_accept_typed_tuple_inputs() {
  expect(
    r#"
    fn main() {
      let pairs = (("x", 1), ("y", 2), ("x", 3));
      println(dict(pairs), list((1, 2)), [1].extend((1, 2)));
      println(set((2,1,2)), frozenset((1,3)), dict::fromkeys((3,1,3),"x"));
      println({1,2}.issubset((2,1,2)), {5,}.isdisjoint((2,1)), {1,2}.issuperset((1,1)));
      println("".join(("a", "b")), "-".join(("π", "猫", "ok")));
      println(b"-".join((b"a",b"b")), b".".join((memoryview(b"x"), memoryview(b"y"))));
      println(bytes((0, 65, 255)).hex(), bytearray((67n, 68n)), b"X".extend((89, 90)));
      println(int::from_bytes((1,2)), int::from_bytes((255,0), "little"));
      println(b"abc".startswith((bytearray(b"z"), memoryview(b"a"))), "xyz".endswith(("z",)), "xyz".endswith(()));
    }
    "#,
    concat!(
      "{\"x\": 3, \"y\": 2} [1, 2] [1, 1, 2]\n",
      "{1, 2} frozenset({1, 3}) {3: \"x\", 1: \"x\"}\n",
      "true true true\n",
      "ab π-猫-ok\n",
      "b'a-b' b'x.y'\n",
      "0041ff bytearray(b'CD') bytearray(b'XYZ')\n",
      "258 255\n",
      "true true false\n",
    ),
  );
}

#[test]
fn consumers_and_peers_complete_tuple_fields() {
  expect(
    r#"
    fn main() {
      let big: int = (2147483648, 2)[0];
      let nums: [int] = (1, 2).reversed();
      let text: [str] = ([], [])[1];
      let data: Option<bytearray> = (b"a", b"b").first();
      let f: (i32) => i32 = (x => x*2, x => x+1)[0];
      println(big, nums, text, data, f(6));
      let zipped: [(int,str)] = (1,2).zip(("a", "b"));
      let read: Option<int> = (1, 2).get(1);
      let result: dict<int, [int]> = dict(((1, []), (2, [])));
      println(zipped, read, result, [3n].extend((4, 5)));
      println(([], [1]).map(len), ([1], []).map(len), ([], []).count([1]));
      println([2] in ([], []), ([], []).get(0, [1]), dict(((1, []),(2,[2]))).values());
      let buffer: bytearray = ((b"a", b"b"), (b"c", b"d"))[1][0];
      let entry: [int] = dict((("k", []), ("j", [])))["j"];
      println(buffer, entry, ((x => x+1), (y => y*3)).get(0, (n: i32) => n)(4));
    }
    "#,
    concat!(
      "2147483648 [2, 1] [] Option::Some(bytearray(b'a')) 12\n",
      "[(1, \"a\"), (2, \"b\")] Option::Some(2) {1: [], 2: []} [3, 4, 5]\n",
      "[0, 1] [1, 0] 0\n",
      "false [] [[], [2]]\n",
      "bytearray(b'c') [] 5\n",
    ),
  );
}

#[test]
fn an_editable_literal_can_supply_each_partition_field() {
  expect(
    r#"
    fn main() {
      let mut first: bytearray = b"key=abc".partition(b"=")[0];
      first[0] = 75;
      let last: Option<bytearray> = b"a=b".rpartition(b"=").last();
      let read: Option<bytearray> = b"a=b".partition(b"=").get(1);
      let data: [bytearray] = list(b"p:q".partition(b":"));
      println(first, last, read);
      println(data);
      let parts = "a:b".partition(":");
      println(parts, parts.0, parts[2], " | ".join(parts));
      println(divmod(17,5).sum(), 1.25.as_integer_ratio()[1]);
      let route: (bytearray,bytearray) = (b"ab",b"cd");
      let mut saved = route[1];
      let snapshot = route[..];
      saved[0] = 88;
      println(saved, route[1], snapshot[1]);
    }
    "#,
    concat!(
      "bytearray(b'Key') Option::Some(bytearray(b'b')) Option::Some(bytearray(b'='))\n",
      "[bytearray(b'p'), bytearray(b':'), bytearray(b'q')]\n",
      "(\"a\", \":\", \"b\") a b a | : | b\n",
      "5 4\n",
      "bytearray(b'Xd') bytearray(b'cd') bytearray(b'cd')\n",
    ),
  );
}

#[test]
fn generics_and_row_callbacks_use_the_tuple_as_one_argument() {
  expect(
    r#"
    type Pair<T> = (T, T);
    fn at<T>(pair: Pair<T>, i: i32) -> T { pair[i] }
    fn swapped<T>(pair: Pair<T>) -> [T] { pair.reversed() }
    fn width<A,B>(record: (A,B)) -> i32 { record.len() }
    fn main() {
      let pairs = ((1,2), (3,4));
      let reduce: (Pair<i32>) => i32 = sum;
      println(width(("x", 3)), at(("x","y"), 1), swapped((true, false)));
      println(pairs.map(reduce), pairs.map(sum), pairs.map(list));
      println([(3, "kite"), (4, "tree")].map(len));
      println(pairs.map(((a,b)) => a*b), pairs.map(p => p[0]+p[1]));
      println((1,2,3).zip(("x","y")).map(len));
      println((1,2,3).enumerate(1).map(sum));
      println((1,2).zip((3,4)).map(p => p[1]));
      let choose = (i:i32) => (n:i32) => pairs[i][n];
      let saved = choose(1);
      println(saved(1), saved(0));
    }
    "#,
    concat!(
      "2 y [false, true]\n",
      "[3, 7] [3, 7] [[1, 2], [3, 4]]\n",
      "[2, 2]\n",
      "[2, 12] [3, 7]\n",
      "[2, 2]\n",
      "[2, 4, 6]\n",
      "[3, 4]\n",
      "4 3\n",
    ),
  );
}

#[test]
fn receivers_fields_and_arguments_run_once_in_source_order() {
  expect(
    r#"
    fn mark(x: i32) -> i32 { print(x); x }
    fn read(t: (i32, i32, i32)) -> (i32,i32,i32) { print("r"); t }
    fn main() {
      println((mark(3), mark(5), mark(7)).len());
      println(read((mark(2),mark(4),mark(6)))[mark(1)]);
      println(read((mark(2),mark(4),mark(6))).get(mark(2),mark(5)));
      println(mark(4) in (mark(2), mark(4), mark(6)));
      println((mark(1), mark(2), mark(3)).contains(mark(2)));
      println((mark(1), mark(2), mark(3)).any(n => mark(n) == 1));
      println((mark(1), mark(2), mark(3)).reversed()[mark(0)..=mark(1)]);
      println((mark(1), mark(2), mark(3)).count(mark(1),mark(0),mark(2)));
      let mut pair = (7, 9);
      println(pair[{ pair = (1,2); 1 }], pair);
      for n in pair {
        print(n);
        pair = (4, 5);
      }
      println(pair);
    }
    "#,
    concat!(
      "3573\n",
      "246r14\n",
      "246r256\n",
      "4246true\n",
      "1232true\n",
      "1231true\n",
      "12301[3, 2]\n",
      "1231021\n",
      "9 (1, 2)\n",
      "12(4, 5)\n",
    ),
  );
}

#[test]
fn early_exits_stop_construction_and_keep_outer_results() {
  expect(
    r#"
    fn note(x: i32) -> i32 { print(x); x }
    fn direct() -> i32 {
      let v = (note(1), {return 7;}, note(2));
      v.sum()
    }
    fn early() -> i32 { (note(3), {return 9;}, note(4)).len() }
    fn selected(v: Option<i32>) -> Option<i32> {
      Option::Some((note(5), note(6), note(7))[v?])
    }
    fn no_index() -> i32 { (1, 2)[{ return 42; }] }
    fn main() {
      println(direct(), early(), no_index());
      println(selected(Option::None), selected(Option::Some(1)));
      let stop = loop {
        let data = (3,4,5)[..={break 8;}];
        break data.sum();
      };
      println(stop);
      let maybe: Option<[int]> = (Option::Some(1), Option::None).try_collect();
      println(maybe, (1,2).try_map(n => Option::Some(n+1)));
      println((1,2,3).find_first(n => n > 1), (1,2,3).position(n => n == 2));
    }
    "#,
    concat!(
      "137 9 42\n",
      "567567Option::None Option::Some(6)\n",
      "8\n",
      "Option::None Option::Some([2, 3])\n",
      "Option::Some(2) Option::Some(1)\n",
    ),
  );
}

#[test]
fn lexical_functions_and_methods_keep_priority_for_tuple_queries() {
  expect(
    r#"
    struct Score { n: i32 }
    impl Score {
      fn sum(self) -> i32 { self.n + 10 }
      fn len(self) -> i32 { self.n + 20 }
    }
    fn partition<T>() -> [T] { [] }
    fn main() {
      let grades = (Score { n: 2 }, Score { n: 4 });
      let a: Option<bytearray> = partition().get(0);
      let b: Option<bytearray> = partition().first();
      println(a, b);
      println(grades.len(), grades[0].sum(), sum(grades[1]));
      println(grades.map(Score::sum), grades.map(Score::len));
      let p = (3,5);
      println(p.sum(), sum(p), [p].map(sum));
      {
        let sum = (ns: (i32,i32)) => ns.0 * ns.1;
        let len = (ns: (i32,i32)) => ns[0];
        println(p.sum(), sum(p), [p].map(sum), p.len(), len(p));
        println(grades[1].sum(), sum(grades[1]), grades[1].len(), len(grades[1]));
      };
      println(p.sum(), p.len());
    }
    "#,
    concat!(
      "Option::None Option::None\n",
      "2 12 14\n",
      "[12, 14] [22, 24]\n",
      "8 8 [8]\n",
      "15 15 [15] 3 3\n",
      "14 14 24 24\n",
      "8 2\n",
    ),
  );
}

#[test]
fn saved_functions_results_and_projections_survive_collection() {
  expect(
    r#"
    fn operations(n: i32) -> ((i32) => i32, (i32) => i32) {
      (x => x + n, x => x - n)
    }
    fn main() {
      let saved = operations(7);
      let pair = (saved[1], saved[0]);
      println(pair[0](13), pair[1](13), pair.map(f => f(20)));
      let callbacks = [operations(i) for i in 0..10000];
      let slice = callbacks[7777][..];
      println(slice[0](8), slice[1](8));
      let cases: (Option<i32>, Option<i32>) = (Option::None, Option::Some(8));
      println(cases.get(0), cases[1].unwrap_or(0));
      let seq = ((1, 2), (3, 4), (5, 6));
      let [first, ..rest] = seq[1..] else { return; };
      println(first[0], rest, seq[1..].map(sum));
      match seq { ((x,y), b, c) => println(x+y, b.sum(), c[1]) };
    }
    "#,
    concat!(
      "6 20 [13, 27]\n",
      "7785 -7769\n",
      "Option::Some(Option::None) 8\n",
      "3 [(5, 6)] [7, 11]\n",
      "3 7 6\n",
    ),
  );
}

#[test]
fn a_generic_wrapper_preserves_the_shape_of_its_iterable_argument() {
  expect(
    r#"
    struct Marker { index: i32 }
    multi fn show(tag: bool) -> Marker { Marker { index: 3 } }
    multi fn show<T>(v: T) -> T { v }
    multi fn show(n: i32) -> (i32, i32) { (n, n + 1) }
    multi fn show(x: str) -> [str] { [x] }
    fn id<T>(x: T) -> T { x }
    fn main() {
      let data: [i32] = id(show(3)).reversed();
      let labels: [str] = id(show("x")).reversed();
      let words: [str] = id([]).take(2);
      let pairs: [(i32, i32)] = id((1, 2)).zip(id((3, 4)));
      println(data, labels, words, pairs, id(show(true)).index);
      let high: Option<i32> = id((3, 4)).first();
      println(high, id((1, 2)).map((n: i32) => n + 1));
      println([1].extend(id((3, 4))), id((1, 2)).count(2));
      let numbers: [i32] = id(1..4).reversed();
      let typed: [str] = id("雪!").take(1);
      println(numbers, typed);
      let bytes_read: [i32] = id(memoryview(b"hi")).reversed();
      let marks: [i32] = id({2, 1}).reversed();
      let keys: [str] = id({"a": 1, "b": 2}).reversed();
      println(bytes_read, marks, keys);
    }
    "#,
    concat!(
      "[4, 3] [\"x\"] [] [(1, 3), (2, 4)] 3\n",
      "Option::Some(3) [2, 3]\n",
      "[1, 3, 4] 1\n",
      "[3, 2, 1] [\"雪\"]\n",
      "[105, 104] [2, 1] [\"b\", \"a\"]\n",
    ),
  );
}

#[test]
fn overloaded_branches_keep_context_for_empty_lists_and_callbacks() {
  expect(
    r#"
    fn id<T>(v: T) -> T { v }
    fn missing<T>() -> T { loop {} }
    fn supply<T>(f: () => T) -> T { f() }
    multi fn pick(n: i32) -> [i32] { [n, n + 1] }
    multi fn pick(x: bool) -> (i32, i32) { (1, 2) }
    fn main() {
      let enabled = false;
      let first: [i32] = id(if enabled { missing() } else { pick(5) }).reversed();
      let other: [i32] = id(if enabled { [] } else { id(pick(8)) }).take(1);
      let values: [i32] = supply(() => match 2 {
        0 => pick(1),
        _ => [],
      }).reversed();
      let keep: [i32] = id(pick(enabled)).reversed();
      println(first, other, values, keep);
    }
    "#,
    "[6, 5] [8] [] [2, 1]\n",
  );
}

#[test]
fn invalid_positions_slices_and_searches_fail_after_argument_evaluation() {
  for (expr, log) in [
    ("input()[note(-1)]", "12-1"),
    ("input()[note(2)]", "122"),
    ("input()[note(-2147483648)]", "12-2147483648"),
    ("input()[note(2147483647)]", "122147483647"),
    ("input()[note(-1)..note(2)]", "12-12"),
    ("input()[note(1)..note(0)]", "1210"),
    ("input()[note(0)..=note(2)]", "1202"),
    ("input()[note(0)..=note(2147483647)]", "1202147483647"),
    ("input().reversed()[note(2)]", "122"),
    ("input().index(note(3))", "123"),
    ("bytes((note(-1), note(2)))", "-12"),
    ("bytearray((note(1), note(256)))", "1256"),
  ] {
    let source = format!(
      r#"fn note(n: i32) -> i32 {{ print(n); n }}
      fn input() -> (i32, i32) {{ (note(1), note(2)) }}
      fn main() {{
        let result = {expr};
        print("finished");
      }}"#
    );
    for output in super::run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, log.as_bytes(), "{expr}");
    }
  }
}

#[test]
fn an_index_can_reach_fields_beyond_one_byte() {
  let fields = (0..1025)
    .map(|i| i.to_string())
    .collect::<Vec<_>>()
    .join(", ");
  expect(
    &format!(
      "fn main() {{
        let data = ({fields});
        let last = data.len() - 1;
        println(data[last], data.get(1025, -1), data.sum(0n), data.reversed()[0]);
      }}"
    ),
    "1024 -1 524800 1024\n",
  );
}
