use super::{expect, run};

#[test]
fn literal_selection_guide() {
  super::expect_guide(include_str!("../../rfcs/0106-literal-selection.md"));
}

#[test]
fn indexes_follow_all_members_once_and_captures_keep_their_values() {
  expect(
    r#"
    struct Stamp { offset: i32 }

    impl Stamp {
      multi fn add(self, n: i32) -> i32 { self.offset + n }
      multi fn add(self, s: str) -> str { s * self.offset }
    }

    fn stamp(k: i32) -> Stamp {
      print(f"s{k} ");
      Stamp { offset: k }
    }

    fn key(k: i32) -> i32 {
      print(f"k{k} ");
      k
    }

    fn main() {
      let pick: (i32) => i32 = [stamp(3).add, stamp(9).add][key(0)];
      println(pick(1), pick(2));
      let repeat: (str) => str = {key(2): stamp(1).add, key(2): stamp(3).add}[key(2)];
      println(repeat("a"));
      let mut n = 4;
      let saved: (i32) => i32 = (key(5), x => x + n, key(6)).1;
      n = 17;
      println(saved(2), n);
      let answer: [bytearray] = [{key(1): [b"one"], key(2): [b"two"]}][key(0)][key(2)];
      println(answer[0].decode());
    }
    "#,
    concat!(
      "s3 s9 k0 4 5\n",
      "k2 s1 k2 s3 k2 aaa\n",
      "k5 k6 6 17\n",
      "k1 k2 k0 k2 two\n",
    ),
  );
}

#[test]
fn nested_fields_preserve_buffer_snapshots_and_infer_empty_values() {
  expect(
    r#"
    fn main() {
      let mut part: bytearray = [b" goo ".strip(), b"tea"][0];
      let original = part.memoryview();
      part[0] = 71;
      println(original.decode(), part.decode());
      let mut selected: bytearray = [{"東": (false, b"east")}][0]["東"].1;
      selected[0] = 69;
      println(selected.decode());
      let flags: dict<str, bool> = (22, {}).1;
      let sizes: [int] | None = [[]][0];
      let answer: Option<int> | None = [Option::None][0];
      println(flags, sizes, answer);
      let record: ([int], bytearray) = [([], b"123")][0];
      println(record.0.append(42), record.1.decode());
      let queue: [int] = [[], [1]][1];
      let table: dict<int, str> = [{"X": dict()}][0]["X"];
      println(queue, table);
    }
    "#,
    "goo Goo\nEast\n{} [] Option::None\n[42] 123\n[1] {}\n",
  );
}

#[test]
fn projection_outputs_see_the_generator_bindings() {
  expect(
    r#"
    fn sign(n: i32) -> i32 { n + 100 }
    fn main() {
      let total: int = [2147483647 + 1 for i in range(2)][1];
      let codes: [bytearray] = {i: [b"ID"] for i in range(4)}[3];
      println(total, codes[0].decode());
      let pick: (i32) => i32 = [(x => i + x, sign) for i in range(3)][2].0;
      let choose: (i32) => i32 = {i: x => i * x for i in range(6) if i > 2}[4];
      println(pick(3), choose(5));
      let f: (i32) => [int] = [n => [] for k in range(1)][0];
      println(f(7).append(8));
    }
    "#,
    "2147483648 ID\n5 20\n[8]\n",
  );
}

#[test]
fn callbacks_use_lexical_scope_partial_inputs_and_shared_parameters() {
  expect(
    r#"
    multi fn decode(n: i32) -> str { f"n{n}" }
    multi fn decode(s: str) -> str { s.upper() }

    fn apply<A, B>(f: (A) => B, x: A) -> B { f(x) }
    fn id<T>(x: T) -> T { x }
    multi fn show(k: str, f: (i32) => str) -> str { k + f(1) }
    multi fn show(k: i32, f: (i32) => str) -> str { f(k) }

    fn main() {
      println([3, 4].map([decode][0]), [1, 2].map({true: id}[true]));
      println(["a"].map((true, decode).1), [1, 2].map([{0: x => x * 3}][0][0]));
      println(show(8, [decode][0]), show(f: {"k": decode}["k"], k: "x"));
      println(apply([decode][0], "yes"), ([id][0]).apply(5));
      let decode = (n: i32) => f"local{n}";
      println([1].map([decode][0]));
    }
    "#,
    concat!(
      "[\"n3\", \"n4\"] [1, 2]\n",
      "[\"A\"] [3, 6]\n",
      "n8 xn1\n",
      "YES 5\n",
      "[\"local1\"]\n",
    ),
  );
}

#[test]
fn independently_typed_values_and_peers_keep_their_widths() {
  expect(
    r#"
    fn id<T>(x: T) -> T { x }
    fn save<A>(step: (A) => int) -> (A) => int { step }

    fn main() {
      let first: int = [2147483647 + 1 + 0n][0];
      let other: int = {"x": 2147483647 + 1 + 0n}["x"];
      let last: int = (0, 2147483647 + 1 + 0n).1;
      println(first, other, last);
      let a = save([(x: i32) => 2147483647 + 1 + 0n][0]);
      let b = save({true: (x: i32) => 2147483647 + 1 + 0n}[true]);
      let c = save(((x: i32) => 2147483647 + 1 + 0n, 0).0);
      println(a(0), b(0), c(0));
      let data: [int] | [i32] = [[], [1]][0];
      let raw: [bytearray] | [bytes] = {1: [], 2: [b"go"]}[2];
      let option: Option<int> | None = [(id(Option::None), 0), (Option::Some(1n), 1)][0].0;
      println(data is [i32], raw is [bytes], option);
    }
    "#,
    concat!(
      "-2147483648 -2147483648 -2147483648\n",
      "-2147483648 -2147483648 -2147483648\n",
      "true true Option::None\n",
    ),
  );
}

#[test]
fn selected_sets_can_use_the_frozen_form() {
  expect(
    r#"
    multi fn total(xs: frozenset<int>, bonus: bool) -> int { xs.sum() }
    multi fn total(xs: frozenset<int>, bonus: int) -> int { xs.sum() + bonus }

    fn main() {
      let single: frozenset<int> = [{1, 2}][0];
      let direct: frozenset<int> = (0, {3, 4}).1;
      let nested: Option<frozenset<int>> = [Option::Some({1, 2})][0];
      let generated: frozenset<int> = {"row": {n for n in [1n, 2n, 2n]}}["row"];
      println(single, direct, generated, nested);
      println(total([{1, 2}][0], true), total({1, 2}, 3n));
    }
    "#,
    "frozenset({1, 2}) frozenset({3, 4}) frozenset({1, 2}) Option::Some(frozenset({1, 2}))\n3 6\n",
  );
}

#[test]
fn early_exits_skip_the_index() {
  expect(
    r#"
    fn slot() -> i32 { print("index "); 0 }

    fn run(stop: bool) -> [int] {
      let xs: [int] = [if stop { return [4]; } else { [] } for i in range(1)][slot()];
      xs.append(5)
    }

    fn entry(saved: Option<i32>) -> Option<int> {
      let xs: [int] = [[], { let n = saved!; [int(n)] }][slot()];
      Option::Some(xs.len().int())
    }

    fn main() {
      println(run(true));
      println(run(false));
      println(entry(Option::None));
      println(entry(Option::Some(4)));
    }
    "#,
    "[4]\nindex [5]\nOption::None\nindex Option::Some(0)\n",
  );
}

#[test]
fn required_access_still_checks_bounds_and_missing_keys() {
  for bad in [
    "let x: int = [][0];",
    "let x: [int] = [[]][-1];",
    r#"let x: bytearray = {"a": b"tea"}["b"];"#,
    "let x: [int] = [([], true) for n in range(0)][0].0;",
    "let x: [int] = {n: [] for n in range(0)}[0];",
  ] {
    let src = format!("fn main() {{ {bad} println(42); }}");
    for output in run(&src) {
      assert!(!output.status.success(), "{bad} should fail");
      assert!(output.stdout.is_empty(), "{bad} continued after failure");
    }
  }
}
