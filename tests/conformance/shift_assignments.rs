use super::expect;

#[test]
fn shift_assignments_guide() {
  super::expect_guide(include_str!("../../rfcs/0081-shift-power-assignments.md"));
}

#[test]
fn compact_nested_types_keep_their_initializers_comparisons_and_arrows() {
  expect(
    r#"
    type Nested<T>=Option<Option<T>>;
    type Tables<T>=dict<str, list<T>>;
    fn main() {
      let mut xs: list<list<i32>>=[[1], [2]];
      let m: dict<str, list<list<i32>>>= {"a": xs};
      let maybe: Option<Option<i32>>=Option::Some(Option::Some(xs[0][0]));
      let sample: Nested<i32> | str = maybe;
      println(xs, m, maybe);
      println(sample is Option<Option<i32>>==true);
      assert(sample is (Option<Option<i32>>));
      let pair: (i32, bool) | str = (1, true);
      assert(pair is (i32, bool));
      match sample {
        item: Option<Option<i32>>=> println(item),
        _: str => println("str"),
      }
      println(f"{4 >> 1:>>4d} {2 ** 3:04d}");
    }
    "#,
    concat!(
      "[[1], [2]] {\"a\": [[1], [2]]} Option::Some(Option::Some(1))\n",
      "true\n",
      "Option::Some(Option::Some(1))\n",
      ">>>2 0008\n",
    ),
  );
}

#[test]
fn fixed_shifts_mask_counts_and_wide_powers_handle_large_exponents() {
  expect(
    r#"
    fn main() {
      let mut small = -2147483648;
      small >>= 63;
      let mut wrapped = 5;
      wrapped <<= -1;
      let mut mask = [255, -1];
      mask[0] <<= 32;
      mask[1] >>= -31;
      println(small, wrapped, mask);

      let huge = 1n << 128;
      let mut regs = {"a": -3n, "b": 0n, "c": 3n};
      regs["a"] >>= huge;
      regs["b"] <<= huge;
      regs["c"] <<= 70;
      println(regs);
      let mut a = [0n, -1n, -1n, 0n, 1n, -2n];
      a[0] **= 0;
      a[1] **= huge;
      a[2] **= huge + 1;
      a[3] **= huge;
      a[4] **= huge;
      a[5] **= 2 ** 2 ** 3;
      println(a);
    }
    "#,
    concat!(
      "-1 -2147483648 [255, -1]\n",
      "{\"a\": -1, \"b\": 0, \"c\": 3541774862152233910272}\n",
      "[1, 1, -1, 0, 1, 115792089237316195423570985008687907853269984665640564039457584007913129639936]\n",
    ),
  );
}

#[test]
fn read_once_before_effects_and_skip_writes_on_early_exit() {
  expect(
    r#"
    fn mark(label: str, value: i32) -> i32 {
      print(label);
      value
    }
    fn update(xs: [int], exponent: Option<i32>) -> Option<int> {
      let mut active = xs;
      active[mark("k", 0)] **= exponent?;
      print("p");
      Option::Some(active[0])
    }
    fn main() {
      let mut a = [3n, 5n];
      let initial = () => a;
      a[{ a = [91n]; mark("k", 0) }] **= { a = [90n]; mark("r", 3) };
      println(a, initial());
      let mut flags = 7;
      flags <<= { flags = 11; mark("b", 3) };
      println(flags);
      for count in [0, 1, 2, 3] {
        flags >>= if count == 0 { continue; } else if count == 3 { break; } else { count };
      }
      println(flags);
      println(update(a, Option::None));
      println(update(a, Option::Some(2)));
    }
    "#,
    "kr[27, 5] [3, 5]\nb56\n7\nkOption::None\nkpOption::Some(729)\n",
  );
}

#[test]
fn check_index_before_operand_and_reject_invalid_counts_or_results() {
  for (operation, trace) in [
    ("xs[at(1)] <<= count(2);", "i"),
    ("xs[at(0)] <<= count(-1);", "ic"),
    ("xs[at(0)] >>= count(-1);", "ic"),
    ("xs[at(0)] **= count(-1);", "ic"),
    ("xs[at(0)] **= count(2147483647);", "ic"),
    ("xs[at(0)] <<= count(2147483647);", "ic"),
    ("buf[at(0)] <<= count(1);", "ic"),
    ("buf[at(1)] >>= count(2);", "i"),
    ("map[at(1)] **= count(0);", "i"),
    ("map[at(0)] <<= count(-1);", "ic"),
    ("map[at(0)] **= count(-1);", "ic"),
  ] {
    let source = format!(
      r#"
      fn at(n: i32) -> i32 {{ print("i"); n }}
      fn count(n: i32) -> i32 {{ print("c"); n }}
      fn main() {{
        let mut xs = [2n];
        let mut buf = bytearray([128]);
        let mut map = {{0: 0n}};
        {operation}
      }}
      "#
    );
    for (host, out) in ["CPython", "Wasm"].into_iter().zip(super::run(&source)) {
      assert!(!out.status.success(), "{host} accepted {operation}");
      assert_eq!(out.stdout, trace.as_bytes(), "{host}: {operation}");
    }
  }
}
