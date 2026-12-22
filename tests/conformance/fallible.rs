use super::{expect, run};

#[test]
fn fallible_iteration_guide() {
  super::expect_guide(include_str!("../../rfcs/0045-fallible-iteration.md"));
}

#[test]
fn evaluation_preserves_factory_effects_snapshots_and_early_propagation() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;

    fn positive(n: i32) -> Option<i32> {
      print(f"<{n}>");
      if n == 99 { assert(false); }
      if n < 0 { Option::None } else { Option::Some(n) }
    }
    fn convert() -> (i32) => Option<i32> {
      print("F");
      positive
    }
    fn source(empty: bool) -> [i32] {
      print("S");
      if empty { [] } else { [0, 2, -4, 99] }
    }
    fn init() -> i32 { print("I"); 3 }
    fn make_step() -> (i32, i32) => Checked<i32> {
      print("C");
      (a, b) => {
        print(f"[{a}+{b}]");
        if b < 0 { return Checked::Err(f"bad {b}"); }
        assert(b != 99);
        Checked::Ok(a + b)
      }
    }
    fn probe(items: [i32]) -> Checked<i32> {
      let nums: Checked<[i32]> = items.try_map(n => {
        print(n);
        if n < 0 { return Checked::Err("bad"); }
        Checked::Ok(n + 1)
      });
      let values = nums!;
      print("sum");
      Checked::Ok(values.sum())
    }
    fn mark(v: Option<i32>) -> Option<i32> { print("M"); v }
    fn main() {
      println(try_map(source(false), convert()));
      println(source(true).try_map(convert()));
      println(source(false).try_fold(init(), make_step()));
      println(try_fold(source(true), init(), make_step()));
      println(probe([1, 2, -1, 99]), probe([2, 3]));
      println([mark(Option::None), mark(Option::Some(1))].try_collect());
      let mut k = 4;
      println([k, 2].try_map({ k += 1; n => Option::Some(n + k) }), k);
      println([k].try_fold(k, { k += 1; (a, b) => Option::Some(a * 100 + b * 10 + k) }), k);
    }
    "#,
    concat!(
      "SF<0><2><-4>Option::None\n",
      "SFOption::Some([])\n",
      "SIC[3+0][3+2][5+-4]Result::Err(\"bad -4\")\n",
      "SICResult::Ok(3)\n",
      "12-123sumResult::Err(\"bad\") Result::Ok(7)\n",
      "MMOption::None\n",
      "Option::Some([9, 7]) 5\n",
      "Option::Some(556) 6\n",
    ),
  );
}

#[test]
fn item_shapes_aliases_and_literal_context_cross_collection_and_reduction() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    type Checked<T> = Result<T, str>;

    fn positive(n: i32) -> Maybe<i32> { if n >= 0 { Maybe::Some(n) } else { Maybe::None } }
    fn decode(x: str) -> Checked<int> { if x == "" { Checked::Err("empty") } else { Checked::Ok(1 << x.len()) } }
    fn digit(n: int, ch: str) -> Checked<int> { Checked::Ok(n * 10 + (ch.ord() - 48)) }
    fn advance(total: [int], n: int) -> Maybe<[int]> { Maybe::Some(append(total, n)) }
    fn keep<T>(x: T) -> Maybe<T> { Maybe::Some(x) }
    fn main() {
      println(try_collect([Option::Some(0), Option::Some(1)]));
      println([Option::Some(false), Option::Some(true)].try_collect());
      println([Checked::Ok(0), Checked::Err("first"), Checked::Err("later")].try_collect());
      println([Maybe::Some(Maybe::None), Maybe::Some(Maybe::Some(3))].try_collect());
      println([Maybe::Some(None), Maybe::Some(None)].try_collect());
      println(["a", "字A"].try_map(decode), try_map(["", "X"], decode));
      println("1234".try_fold(0, digit), [1, 2, 3].try_fold([], advance));
      println([].try_map(positive), [].try_fold(0, digit), [].try_fold([], advance));
      println("🌙aé".reversed().try_map(keep::<str>));
      println(b"\x00\xff".try_map(positive));
      println(bytearray(b"xyz").try_map(positive));
      println(memoryview(b"xyz").try_fold(0, (n, b) => Maybe::Some(n + b)));
      println({"c": 2, "a": 9, "b": 3}.try_map(keep::<str>));
      println({3, 1, 2}.try_fold("", (s, n) => Maybe::Some(f"{s}{n}")));
      println(frozenset(["b", "a"]).try_map(keep::<str>));
      let xs = range(8).enumerate(1).reversed().drop(2).take(4);
      println(xs.try_map(p => Maybe::Some(p.1)));
      println(zip(range(9), "abc").reversed().try_map(p => Maybe::Some(p.1)));
      let values: Option<[int]> = [Maybe::None].try_collect();
      let result: Checked<[int]> = [].try_collect();
      let one: Checked<[int]> = [1, 2].try_map(n => Result::Ok(1 << n));
      let empty: Checked<int> = [1, 2].try_fold(0, (a, n) => Result::Ok(a + n));
      println(values, result, one, empty);
      println([1].try_fold(0, (a, n) => Option::None));
      println([1].try_fold(0, (a, n) => Result::Err("bad")));
    }
    "#,
    concat!(
      "Option::Some([0, 1])\n",
      "Option::Some([false, true])\n",
      "Result::Err(\"first\")\n",
      "Option::Some([Option::None, Option::Some(3)])\n",
      "Option::Some([None, None])\n",
      "Result::Ok([2, 4]) Result::Err(\"empty\")\n",
      "Result::Ok(1234) Option::Some([1, 2, 3])\n",
      "Option::Some([]) Result::Ok(0) Option::Some([])\n",
      "Option::Some([\"é\", \"a\", \"🌙\"])\n",
      "Option::Some([0, 255])\n",
      "Option::Some([120, 121, 122])\n",
      "Option::Some(363)\n",
      "Option::Some([\"c\", \"a\", \"b\"])\n",
      "Option::Some(\"123\")\n",
      "Option::Some([\"a\", \"b\"])\n",
      "Option::Some([5, 4, 3, 2])\n",
      "Option::Some([\"c\", \"b\", \"a\"])\n",
      "Option::None Result::Ok([]) Result::Ok([2, 4]) Result::Ok(3)\n",
      "Option::None\n",
      "Result::Err(\"bad\")\n",
    ),
  );
}

#[test]
fn large_ranges_and_windows_stop_at_the_first_failure() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;
    fn limited(n: i32) -> Checked<i32> {
      if n == 4 { return Checked::Err(f"stop{n}"); }
      assert(n < 4);
      Checked::Ok(n * n)
    }
    fn main() {
      let n = 2147483647;
      println(range(n).try_map(limited));
      let fst: Checked<[i32]> = zip(range(n), range(n)).reversed().drop(3).try_map(p => limited(n - p.0 - 4));
      println(fst);
      let stop: Checked<i32> = range(n).enumerate().try_fold(0, (a, p) => Checked::Ok(a + limited(p.1)!));
      println(stop);
      println(range(n).reversed().try_fold(0, (a, i) => {
        if i == n - 4 { Option::None } else { Option::Some(a + 1) }
      }));
    }
    "#,
    "Result::Err(\"stop4\")\nResult::Err(\"stop4\")\nResult::Err(\"stop4\")\nOption::None\n",
  );
}

#[test]
fn a_visited_trap_is_never_converted_to_a_failure() {
  for (expr, trace) in [
    ("[1, 2, 3].try_map(fault)", "12"),
    ("[1, 2, 3].try_fold(0, (a, n) => fault(n))", "12"),
    ("[Option::None, fault(2)].try_collect()", "2"),
    ("[Option::None, fault(1), fault(2)].try_collect()", "12"),
  ] {
    let src = format!(
      "fn fault(n: i32) -> Option<i32> {{ print(n); assert(n != 2); Option::Some(n) }}
      fn main() {{ println({expr}); }}"
    );
    for out in run(&src) {
      assert!(!out.status.success(), "{expr}");
      assert_eq!(out.stdout, trace.as_bytes(), "{expr}");
    }
  }
}

#[test]
fn callable_fields_and_local_functions_keep_precedence() {
  expect(
    r#"
    struct Ops {
      try_collect: () => str,
      try_map: (i32) => i32,
      try_fold: (bool, i32) => i32,
    }
    fn main() {
      let obj = Ops {
        try_collect: () => "collected",
        try_map: n => 2 * n,
        try_fold: (yes, n) => if yes { n } else { 0 },
      };
      println(obj.try_collect(), obj.try_map(7), obj.try_fold(true, 9));
      {
        let try_map = (n: i32) => n + 1;
        let try_fold = () => 8;
        let try_collect = (n: i32) => str(n);
        println(try_map(3), try_fold(), 2.try_collect());
      };
      println([1].try_map(n => Option::Some(n)));
    }
    "#,
    "collected 14 9\n4 8 2\nOption::Some([1])\n",
  );
}

#[test]
fn declared_operations_keep_argument_names_and_defaults() {
  expect(
    r#"
    fn try_fold(n: i32, adjust: i32 = 1) -> i32 { n + adjust }
    fn try_collect(s: str) -> str { s.upper() }
    fn try_map<T>(val: T) -> T { val }
    fn main() {
      println(try_fold(5), 3.try_fold(adjust: 9), "hi".try_collect());
      println([1].try_map(), try_map::<bool>(val: false));
    }
    "#,
    "6 12 HI\n[1] false\n",
  );
}

#[test]
fn type_evidence_flows_across_folds_windows_collections_and_recovery() {
  expect(
    r#"
    type Outcome<T> = Result<T, str>;
    type Maybe<T> = Option<T>;
    type Data = Option<[bytearray]> | None;
    fn convert<T>(n: T) -> Maybe<T> { Maybe::Some(n) }
    fn pair(n: i32) -> Outcome<Maybe<i32>> {
      if n == 0 { Outcome::Ok(Maybe::None) } else { Outcome::Ok(Maybe::Some(n)) }
    }
    fn main() {
      let o: Option<[int]> = [].try_map((v: bool) => Option::Some(1 << 45));
      let s: Data = [Option::Some(b"abc")].try_collect();
      let q: Outcome<[int]> = [1, 2].try_map(n => Result::Ok(1 << (n + 60)));
      let w: Outcome<[bytearray]> = [1, 2].try_map(n => Result::Ok(b"x"));
      let x: Outcome<int> = [1, 2].try_fold(0, (a, b) => Result::Ok(a + b));
      let y: Outcome<[i32]> = [1,2,3].try_fold([], (a, b) => Result::Ok(append(a, b)));
      let b: Maybe<bytearray> = [].try_fold(b"x", (a, b: i32) => Maybe::Some(a));
      println(o, s, q, w, x, y, b);
      println([Option::None].try_collect().unwrap_or([3]));
      println([1,2].try_map(_ => Option::None).unwrap_or(["oops"]));
      println([Maybe::None, [1].try_map(convert::<i32>)]);
      println([Maybe::None, [1, 2].try_fold(0, (a, b) => Maybe::Some(a + b))]);
      println([Maybe::None, [Maybe::Some(1)].try_collect()]);
      println([0,1].try_map(pair));
      println([Maybe::Some([1]), Maybe::Some([])].try_collect());
      println([1, 2].try_fold(0n, (a, b) => Option::Some(1 << b)));
      println([1, 2].try_fold(0, (a, b) => if a == 0 { Outcome::Ok(a+b) } else { Outcome::Err("bad") }));
      println(zip([], []).reversed().try_map((p: (int, str)) => Maybe::Some(p.1)));
      println([].enumerate().drop(0).try_fold(0, (a, p: (i32, int)) => Option::Some(a+p.0)));
    }
    "#,
    concat!(
      "Option::Some([]) Option::Some([bytearray(b'abc')]) Result::Ok([2305843009213693952, 4611686018427387904]) Result::Ok([bytearray(b'x'), bytearray(b'x')]) Result::Ok(3) Result::Ok([1, 2, 3]) Option::Some(bytearray(b'x'))\n",
      "[3]\n",
      "[\"oops\"]\n",
      "[Option::None, Option::Some([1])]\n",
      "[Option::None, Option::Some(3)]\n",
      "[Option::None, Option::Some([1])]\n",
      "Result::Ok([Option::None, Option::Some(1)])\n",
      "Option::Some([[1], []])\n",
      "Option::Some(4)\n",
      "Result::Err(\"bad\")\n",
      "Option::Some([])\n",
      "Option::Some(0)\n",
    ),
  );
}

#[test]
fn callback_context_reaches_blocks_conditionals_and_match_branches() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    fn fresh() -> Maybe<[i32]> {
      [1, 2].try_map({ print("X"); n => Maybe::Some(n + 3) })
    }
    fn choice(flag: bool) -> Maybe<i32> {
      [1, 2].try_fold(4, if flag { (a, b) => Maybe::Some(a + b) } else { (a, b) => Maybe::Some(a * b) })
    }
    fn main() {
      let out: Maybe<[i32]> = [1].try_map(match true {
        true => x => Maybe::Some(x),
        false => _ => Maybe::None,
      });
      println(fresh(), choice(true), choice(false), out);
    }
    "#,
    "XOption::Some([4, 5]) Option::Some(7) Option::Some(8) Option::Some([1])\n",
  );
}

#[test]
fn one_layer_of_success_keeps_nested_errors_unit_and_false_values() {
  expect(
    r#"
    type Row<T> = Result<T, Option<str>>;
    fn allowed(v: bool) -> Row<()> { if v { Row::Ok(()) } else { Row::Err(Option::None) } }
    fn classify(n: i32) -> Row<Option<bool>> {
      if n == 3 { return Row::Err(Option::Some("bad")); }
      Row::Ok(if n == 0 { Option::None } else { Option::Some(n > 1) })
    }
    fn count(xs: [i32]) -> Row<i32> { Row::Ok(xs.try_map(classify)!.len()) }
    fn main() {
      println([true, true].try_map(allowed), [true, false].try_map(allowed));
      println([0, 1, 2].try_map(classify), [0, 1, 3].try_map(classify));
      println(count([0, 1, 2]), count([0, 1, 3]));
      let checked: Row<()> = [true, true].try_fold((), (_, v) => allowed(v));
      println(checked);
      let tokens: [Option<i32>] = [Option::Some(2), Option::None];
      let data: [Row<Option<i32>>] = tokens.map(v => Row::Ok(v));
      println(data.try_collect());
      let source: [bool | None] = [false, None, true];
      println(source.try_map(v => Option::Some(v)));
    }
    "#,
    concat!(
      "Result::Ok([None, None]) Result::Err(Option::None)\n",
      "Result::Ok([Option::None, Option::Some(false), Option::Some(true)]) Result::Err(Option::Some(\"bad\"))\n",
      "Result::Ok(3) Result::Err(Option::Some(\"bad\"))\n",
      "Result::Ok(None)\n",
      "Result::Ok([Option::Some(2), Option::None])\n",
      "Option::Some([false, None, true])\n",
    ),
  );
}
