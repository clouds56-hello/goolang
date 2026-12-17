use super::expect;

#[test]
fn indexed_updates_guide() {
  super::expect_guide(include_str!("../../rfcs/0080_indexed_updates.md"));
}

#[test]
fn element_context_handles_generic_rows_arrays_and_unions() {
  expect(
    r#"
    fn swap<T>(source: [T], i: i32, j: i32) -> [T] {
      let mut xs = source;
      xs[i] = source[j];
      xs[j] = source[i];
      xs
    }
    fn write<T>(source: dict<str, T>, name: str, value: T) -> dict<str, T> {
      let mut d = source;
      d[name] = value;
      d
    }
    fn main() {
      let mut parts: [bytearray] = [b"A", b"B"];
      parts[0] = b"tea";
      let mut labels: dict<str, bytearray> = dict();
      labels["x"] = b"old";
      let old = memoryview(labels["x"]);
      labels["x"] = b"new";
      println(swap(parts, 0, 1), labels, old.decode());
      let mut rows = [[1, 2], [3]];
      rows[0] = [];
      rows[1] += [6, 7];
      rows[1] *= 2;
      println(write({"sky": rows[1]}, "blue", rows[0]));
      let mut mixed: [str | i32] = ["first", 1];
      mixed[1] = "last";
      mixed[0] = 42;
      println(mixed);
    }
    "#,
    concat!(
      "[bytearray(b'B'), bytearray(b'tea')] {\"x\": bytearray(b'new')} old\n",
      "{\"sky\": [3, 6, 7, 3, 6, 7], \"blue\": []}\n",
      "[42, \"last\"]\n",
    ),
  );
}

#[test]
fn a_snapshot_precedes_key_and_right_operand_side_effects() {
  expect(
    r#"
    fn main() {
      let mut xs = [1, 2];
      xs[{ print("i"); xs = [10, 20]; 1 }] += { print("r"); xs = [50, 60]; 5 };
      println(xs);
      xs[{ print("i"); xs = [90, 80]; 0 }] = { print("r"); xs[1] };
      println(xs);
      let mut map = {"x": 1, "y": 2};
      map[{ print("k"); map = {"x": 100}; "x" }] += { print("v"); map["x"] };
      println(map);
      map["z"] = { map["x"] = 0; map["x"] };
      println(map);
      let mut buf: bytearray = b"ab";
      buf[{ print("i"); buf = b"CD"; 0 }] ^= { print("v"); 32 };
      println(buf);
      let old = memoryview(buf);
      buf[1] = { buf = b"XX"; buf[0] };
      println(old.decode(), buf.decode());
    }
    "#,
    concat!(
      "ir[1, 7]\n",
      "ir[80, 7]\n",
      "kv{\"x\": 101, \"y\": 2}\n",
      "{\"x\": 101, \"y\": 2, \"z\": 0}\n",
      "ivbytearray(b'Ab')\n",
      "Ab AX\n",
    ),
  );
}

#[test]
fn early_exits_skip_the_write_and_later_expressions() {
  expect(
    r#"
    fn index_exit() -> str {
      let mut xs = [1];
      xs[{ return "index"; }] = { print("bad"); 42 };
    }
    fn rhs_exit() -> str {
      let mut data: bytearray = b"x";
      data[0] += { return "value"; };
    }
    fn try_add(next: Option<i32>) -> Option<[i32]> {
      let mut xs = [1, 2];
      xs[1] += next?;
      Option::Some(xs)
    }
    fn main() {
      println(index_exit(), rhs_exit(), try_add(Option::None), try_add(Option::Some(5)));
      let mut rows = [10, 20];
      let stop = loop {
        rows[0] += { break rows; };
      };
      println(stop, rows);
      let mut counts = {"old": 4};
      let label = loop {
        counts[{ break "quit"; }] = 5;
      };
      println(label, counts);
    }
    "#,
    "index value Option::None Option::Some([1, 7])\n[10, 20] [10, 20]\nquit {\"old\": 4}\n",
  );
}

#[test]
fn compound_operators_use_the_element_type() {
  expect(
    r#"
    fn main() {
      let mut xs = [13];
      xs[0] *= 4;
      xs[0] /= 3;
      xs[0] %= 10;
      xs[0] += 8;
      xs[0] -= 2;
      xs[0] &= 7;
      xs[0] |= 8;
      xs[0] ^= 3;
      println(xs);
      let mut a = [2147483647];
      a[0] += 1;
      let mut big = [1n << 1024];
      big[0] += 1;
      println(a[0], big[0].bit_count());
      let mut bits: bytearray = b"z9";
      bits[0] -= 32;
      bits[1] += 1;
      println(bits.decode());
      let mut words = {"a": "tea", "b": "water"};
      words["a"] += "!";
      words["b"] *= 2;
      println(words);
      let mut weights = {true: 1.25, false: 0.5};
      weights[true] /= 2;
      weights[false] *= 3;
      let mut signals = [1j, 2j];
      signals[1] *= 3 - 4j;
      println(weights, signals);
    }
    "#,
    concat!(
      "[14]\n",
      "-2147483648 2\n",
      "Z:\n",
      "{\"a\": \"tea!\", \"b\": \"waterwater\"}\n",
      "{true: 0.625, false: 1.5} [1j, (8+6j)]\n",
    ),
  );
}

#[test]
fn updates_keep_snapshots_closures_and_key_order() {
  expect(
    r#"
    fn main() {
      let mut xs = [2, 4, 6];
      let mut calls = [() => 0 for n in xs];
      let original = calls;
      for (i, n) in xs.enumerate() {
        calls[i] = () => xs[i] + n;
        xs[i] *= 10;
      }
      println(xs, [f() for f in original], [f() for f in calls]);
      let mut words = {"a": "tea"};
      let keep = () => words["a"];
      words["b"] = "lime";
      words["a"] += " cup";
      words["b"] = "water";
      println(keep(), words.keys(), words.values());
      let mut vals: dict<float, str> = {-0.0: "first", 1.0: "second"};
      vals[0.0] += "!";
      println(vals.keys(), vals[-0.0]);
      let mut hooks: dict<str, (i32) => i32> = dict();
      hooks["apply"] = n => n + 5;
      println(hooks["apply"](7));
    }
    "#,
    concat!(
      "[20, 40, 60] [0, 0, 0] [4, 8, 12]\n",
      "tea [\"a\", \"b\"] [\"tea cup\", \"water\"]\n",
      "[-0.0, 1.0] first!\n",
      "12\n",
    ),
  );
}

#[test]
fn break_and_continue_cancel_a_pending_update() {
  expect(
    r#"
    fn main() {
      let mut xs = [0];
      let chosen = loop {
        xs[loop { break 0; }] = {
          if xs[0] >= 3 { break xs[0]; }
          xs[0] + 1
        };
      };
      let mut records = {"size": 2};
      for n in range(6) {
        records["size"] += { if n % 2 == 1 { continue; } n };
      }
      let result = 'outer: loop {
        for i in 0..3 {
          xs[{ if i == 2 { break 'outer (i, xs[0]); } 0 }] += 10;
        }
      };
      println(chosen, records, result);
    }
    "#,
    "3 {\"size\": 8} (2, 23)\n",
  );
}

#[test]
fn simple_writes_check_after_rhs_and_compound_reads_check_before_it() {
  for (operation, trace) in [
    ("xs[mark(-1)] = value(42);", "iv"),
    ("xs[mark(1)] = value(42);", "iv"),
    ("xs[mark(1)] += value(42);", "i"),
    ("xs[mark(-1)] *= value(42);", "i"),
    ("xs[mark(0)] /= value(0);", "iv"),
    ("xs[mark(1)] += { return; };", "i"),
    ("buf[mark(0)] -= value(1);", "iv"),
    ("buf[mark(1)] += value(1);", "iv"),
    ("buf[mark(2)] += value(0);", "i"),
    ("buf[mark(2)] = value(0);", "iv"),
    ("map[mark(1)] += value(42);", "i"),
    ("map[mark(1)] *= { return; };", "i"),
    ("other[nan()] = value(42);", "iv"),
    ("other[nan()] += value(42);", "i"),
  ] {
    let source = format!(
      r#"
      fn mark(n: i32) -> i32 {{ print("i"); n }}
      fn value(n: i32) -> i32 {{ print("v"); n }}
      fn nan() -> float {{ print("i"); float("nan") }}
      fn main() {{
        let mut xs = [9];
        let mut buf = bytearray([0, 255]);
        let mut map = {{0: 1}};
        let mut other = {{1.0: 0}};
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
