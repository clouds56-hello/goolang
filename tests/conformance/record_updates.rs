use super::{expect, run};

#[test]
fn update_guide() {
  super::expect_guide(include_str!("../../rfcs/0047-record-updates.md"));
}

#[test]
fn written_values_then_base_run_once_and_stop_on_exit() {
  expect(
    r#"
    struct Triple { a: i32, b: i32, c: i32 }

    fn mark(tag: str, n: i32) -> i32 { print(tag); n }
    fn produce(x: i32) -> Triple { print("B"); Triple { a: x, b: x + 1, c: x + 2 } }
    fn check(tag: str, ok: bool, n: i32) -> Option<i32> {
      print(tag);
      if ok { Option::Some(n) } else { Option::None }
    }
    fn trial(n: i32) -> Option<Triple> {
      Option::Some(Triple {
        c: check("C", n > 0, 30)!,
        a: check("A", n > 1, 10)!,
        ..produce(check("V", n > 2, 5)!),
      })
    }
    fn from_base(n: i32) -> Option<Triple> {
      let base = if n > 0 { Option::Some(produce(n)) } else { Option::None };
      Option::Some(Triple { b: mark("W", 9), ..base! })
    }
    fn early(stop: bool) -> Triple {
      Triple {
        a: mark("A", 10),
        c: { if stop { return produce(8); } mark("C", 30) },
        ..produce(4)
      }
    }
    fn exit_from_base() -> Triple {
      Triple { a: mark("A", 11), ..{ return produce(9); } }
    }
    fn main() {
      let mut base = Triple { a: 0, b: 1, c: 2 };
      let snapshot = base;
      let c = 22;
      let changed = Triple { c, a: { base = produce(4); mark("A", 10) }, ..base };
      println(snapshot, base, changed);
      let next = Triple {
        b: base.b,
        c: mark("C", base.c),
        ..{ base = produce(11); base }
      };
      println(base, next);
      println(Triple { c: mark("C", 3), a: mark("A", 1), b: mark("D", 2), ..produce(0) });
      println(Triple { ..produce(6), });
      println(Triple { c: mark("C", 41), ..Triple { a: mark("A", 43), ..produce(9) } });
      println(trial(0), trial(1), trial(2), trial(3));
      println(from_base(0), from_base(1));
      println(early(false), early(true), exit_from_base());
    }
    "#,
    concat!(
      "BATriple { a: 0, b: 1, c: 2 } Triple { a: 4, b: 5, c: 6 } Triple { a: 10, b: 5, c: 22 }\n",
      "CBTriple { a: 11, b: 12, c: 13 } Triple { a: 11, b: 5, c: 6 }\n",
      "CADBTriple { a: 1, b: 2, c: 3 }\n",
      "BTriple { a: 6, b: 7, c: 8 }\n",
      "CABTriple { a: 43, b: 10, c: 41 }\n",
      "CCACAVCAVBOption::None Option::None Option::None Option::Some(Triple { a: 10, b: 6, c: 30 })\n",
      "WBWOption::None Option::Some(Triple { a: 1, b: 9, c: 3 })\n",
      "ACBABABTriple { a: 10, b: 5, c: 30 } Triple { a: 8, b: 9, c: 10 } Triple { a: 9, b: 10, c: 11 }\n",
    ),
  );
}

#[test]
fn generic_bases_supply_context_across_aliases_calls_and_defaults() {
  expect(
    r#"
    struct Row<T, U> { id: i32, key: T, values: [U], tag: Option<T> }
    type Entry<A, B> = Row<B, A>;
    type Packet = Entry<int, bytearray>;
    struct Model<T> { label: str, row: T }
    struct Op<T> { seed: T, apply: (T) => T }
    struct Empty {}

    fn clear<T, U>(row: Row<T, U>) -> Row<T, U> {
      let empty = Entry { tag: Option::None, values: [], ..row };
      empty
    }
    fn fresh() -> Packet {
      Row { key: b"old", id: 2, values: [1, 2], tag: Option::Some(b"tag") }
    }
    fn replace<T>(original: T, row: Model<T> = Model { label: "old", row: original },
      new: Model<T> = Model { label: "new", ..row }) -> Model<T> {
      new
    }
    fn main() {
      let saved = fresh();
      let next = Entry { key: b"new", tag: Option::None, ..saved };
      let after = Row { values: [], key: b"ok", ..fresh() };
      println(saved.key, saved.tag, next.key, next.tag, after.key, after.values);
      let explicitly = Entry::<int, bytearray> { values: [1 << 70], ..after };
      println(explicitly.values, clear(explicitly).values);
      let a = Model { label: "first", row: saved };
      let b = Model { row: Packet { id: 3, ..a.row }, ..a };
      println(b.row.id, a.row.id, b.row.key == a.row.key);
      let updated: Packet | None = Row { values: [], ..saved };
      if updated is Packet { println(updated.id, updated.values); }
      println(replace(2), replace(saved).row.key);
      let add: Op<i32> = Op { seed: 8, apply: n => n + 1 };
      let factor = 4;
      let mul = Op { apply: n => n * factor, ..add };
      println(add.apply(add.seed), mul.apply(mul.seed));
      println(Empty { ..Empty {} } == Empty {});
      println(Row { ..saved } == saved, Entry { ..saved } == fresh());
      let items = [Model { label: "A", row: Option::None }, Model { ..replace(Option::Some(5)) }];
      println(items);
    }
    "#,
    concat!(
      "bytearray(b'old') Option::Some(bytearray(b'tag')) bytearray(b'new') Option::None bytearray(b'ok') []\n",
      "[1180591620717411303424] []\n",
      "3 2 true\n",
      "2 []\n",
      "Model { label: \"new\", row: 2 } bytearray(b'old')\n",
      "9 32\n",
      "true\n",
      "true true\n",
      "[Model { label: \"A\", row: Option::None }, Model { label: \"new\", row: Option::Some(5) }]\n",
    ),
  );
}

#[test]
fn traps_preserve_prior_effects_even_when_all_fields_are_written() {
  for (fail, trace) in [(1, "1"), (2, "12"), (3, "123")] {
    let source = format!(
      "struct Pair {{ a: i32, b: i32 }}
      fn mark(n: i32) -> i32 {{ print(n); assert(n != {fail}); n }}
      fn base() -> Pair {{ Pair {{ a: mark(3), b: 0 }} }}
      fn main() {{ println(Pair {{ b: mark(1), a: mark(2), ..base() }}); }}"
    );
    for out in run(&source) {
      assert!(!out.status.success(), "{fail}");
      assert_eq!(out.stdout, trace.as_bytes(), "{fail}");
    }
  }
}

#[test]
fn base_preview_respects_scope_narrowing_and_recursive_values() {
  expect(
    r#"
    struct Cell<T> { values: [T], name: str }
    struct Link { number: i32, next: Option<Link> }

    fn adjust(old: Cell<int> | None, backup: Cell<int>) -> Cell<int> {
      let empty = Cell { values: [], ..if old is None { backup } else { old } };
      empty
    }
    fn guarded(fallback: Cell<int>) -> Cell<int> {
      let empty = Cell {
        values: [],
        ..{
          let Option::Some(old) = Option::Some(fallback) else { return fallback; };
          old
        }
      };
      empty
    }
    fn main() {
      let old = Cell { values: [3n], name: "outer" };
      let a = Cell { values: [], ..{ print("A"); old } };
      let b = Cell { values: [], ..{
        let old = Cell { values: ["x"], name: "inner" };
        print("B");
        old
      } };
      let c = Cell { values: [], ..match Option::Some((3, old)) {
        Option::Some((n, old)) if n == 3 => { print("C"); old },
        _ => old,
      } };
      let d = Cell { values: [], ..if let Option::Some(old) = Option::Some(b) { old } else { b } };
      let ints: [[int]] = [a.values, c.values];
      let texts: [[str]] = [b.values, d.values];
      println(a.name, b.name, c.name, d.name, ints, texts);
      println(guarded(old), adjust(None, old), adjust(old, a));
      let end = Link { number: 3, next: Option::None };
      let node = Link { number: 2, next: Option::Some(end) };
      let start = Link { number: 1, ..node };
      println(node, start);
    }
    "#,
    concat!(
      "ABCouter inner outer inner [[], []] [[], []]\n",
      "Cell { values: [], name: \"outer\" } Cell { values: [], name: \"outer\" } Cell { values: [], name: \"outer\" }\n",
      "Link { number: 2, next: Option::Some(Link { number: 3, next: Option::None }) } Link { number: 1, next: Option::Some(Link { number: 3, next: Option::None }) }\n",
    ),
  );
}
