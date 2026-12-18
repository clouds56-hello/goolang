use super::expect;

#[test]
fn keyed_updates_guide() {
  super::expect_guide(include_str!("../../rfcs/0118-keyed-updates.md"));
}

#[test]
fn destination_types_flow_into_keys_elements_and_values() {
  expect(
    r#"
    fn main() {
      let a: dict<int, bytearray> = insert(dict(), 1, b"go");
      let b: set<int> = add(set(), 2);
      let c: frozenset<int> = frozenset().add(3);
      let d: dict<int, bool> = dict().remove(0);
      let e: dict<int, [str]> = {}.insert(5, []);
      println(a[1n].decode(), b, c, d, e);
    }
    "#,
    "go {2,} frozenset({3,}) {} {5: []}\n",
  );
}

#[test]
fn an_argument_completes_only_the_missing_parts_of_a_receiver() {
  expect(
    r#"
    fn main() {
      let a = {"red": []}.insert("blue", [2n]);
      let b = dict([("old", [])]).insert("new", ["ok"]);
      let c = dict::fromkeys([], []).insert(2, [3]);
      let d = dict([]).insert(false, "off");
      println(a, b, c, d);
      println(set([]).add(1), frozenset([]).remove(2));
    }
    "#,
    concat!(
      "{\"red\": [], \"blue\": [2]} {\"old\": [], \"new\": [\"ok\"]} {2: [3]} {false: \"off\"}\n",
      "{1,} frozenset()\n",
    ),
  );
}

#[test]
fn a_dictionary_can_take_callback_types_or_infer_captures() {
  expect(
    r#"
    fn main() {
      let shift = 7;
      let f: dict<str, (int) => int> = dict().insert("inc", x => x + 1);
      let g = dict().insert("offset", (x: i32) => x + shift);
      println(f["inc"](2n), g["offset"](3));
      let b: dict<str, [bytearray]> = {"x": []}.insert("y", [b"go"]);
      println(b["y"][0]);
    }
    "#,
    "3 10\nbytearray(b'go')\n",
  );
}

#[test]
fn prechecking_a_key_or_value_preserves_receiver_first_order() {
  expect(
    r#"
    fn key(n: i32) -> i32 { print("k"); n }
    fn elem(n: i32) -> [i32] { print("v"); [n] }
    fn main() {
      let a = { print("d"); dict() }.insert(key(2), elem(4));
      let b = { key(1): [] }.insert(key(2), elem(5));
      let c = { print("s"); set() }.add(key(7));
      println(a, b, c);
    }
    "#,
    "dkvkkvsk{2: [4]} {1: [], 2: [5]} {7,}\n",
  );
}

#[test]
fn overloads_are_checked_once_in_written_order() {
  expect(
    r#"
    multi fn make(x: i32) -> int { print("i"); int(x) }
    multi fn make(x: bool) -> str { print("s"); "hi" }
    fn main() {
      let a = insert(dict(), make(true), make(3));
      let b = frozenset().add(make(4));
      let c = dict().insert(make(5), make(false));
      println(a, b, c);
    }
    "#,
    "siiis{\"hi\": 3} frozenset({4,}) {5: \"hi\"}\n",
  );
}

#[test]
fn result_types_reach_chains_and_branches() {
  expect(
    r#"
    fn main() {
      let xs: dict<str, [i32]> = dict().insert("a", []).insert("b", []);
      let ys: set<int> = set().add(1).add(2).remove(1);
      let zs: dict<str, [int]> = if true { dict().insert("a", []) } else { dict() };
      println(xs, ys, zs);
    }
    "#,
    "{\"a\": [], \"b\": []} {2,} {\"a\": []}\n",
  );
}

#[test]
fn a_generic_result_can_supply_the_update_receiver() {
  expect(
    r#"
    fn keep<T>(x: T) -> T { x }
    fn main() {
      let x = keep(dict()).insert("a", 7);
      let y = keep(set()).remove(1n);
      let z: dict<str, [int]> = keep({"a":[]}).insert("b", [4]);
      let s = keep(frozenset()).add("go");
      println(x, y, z, s);
    }
    "#,
    "{\"a\": 7} set() {\"a\": [], \"b\": [4]} frozenset({\"go\",})\n",
  );
}

#[test]
fn empty_braces_take_dictionary_context_in_either_spelling() {
  expect(
    r#"
    fn main() {
      let a = {}.insert("a", "b");
      let b = insert({}, "x", [1]);
      println(a, b);
    }
    "#,
    "{\"a\": \"b\"} {\"x\": [1]}\n",
  );
}

#[test]
fn typed_callbacks_keep_independently_inferred_types() {
  expect(
    r#"
    fn main() {
      let f = {"a": (x: i32) => x + 1}.insert("b", x => x + 2);
      let g = {"a": [(x: i32) => x + 1]}.insert("b", []);
      let h = dict().insert("a", w => w).insert("b", (z: i32) => z + 1);
      println(f["b"](3), g["a"][0](8), g["b"].len(), h["a"](2));
    }
    "#,
    "5 9 0 2\n",
  );
}

#[test]
fn a_later_update_or_query_can_complete_an_earlier_insert() {
  expect(
    r#"
    fn main() {
      let a = dict().insert("x", []).insert("y", [2]);
      let b: [[int]] = dict().insert("a", []).values();
      let c = dict().insert("x", []).get("x", [3n]);
      let d: frozenset<int> = {1,}.add(3);
      println(a, b, c, d);
    }
    "#,
    "{\"x\": [], \"y\": [2]} [[]] [] frozenset({1, 3})\n",
  );
}

#[test]
fn a_saved_value_captures_the_binding_after_the_key() {
  expect(
    r#"
    fn main() {
      let mut n = 0;
      let d = { n += 5; dict() }.insert({ n += 2; n }, (p: i32) => n + p);
      n += 1;
      println(d[7](2), n);
    }
    "#,
    "9 8\n",
  );
}

#[test]
fn an_exit_skips_the_rest_of_an_update() {
  expect(
    r#"
    fn base() -> i32 {
      { print("d"); return 7; }.insert({ print("k"); 1 }, { print("v"); 2 })
    }
    fn remove_base() -> i32 {
      { print("r"); return 5; }.remove({ print("k"); 2 })
    }
    fn add_base() -> i32 {
      { print("s"); return 4; }.add({ print("k"); 3 })
    }
    fn key(c: bool) -> i32 {
      let d: dict<i32, i32> = dict().insert({ if c { return 91; } 3 }, { print("v"); 4 });
      d[3]
    }
    fn value(c: bool) -> i32 {
      let d = dict().insert({ print("k"); 2n }, { if c { return 4; } 3 });
      d[2n]
    }
    fn elem(c: bool) -> i32 {
      let s: set<int> = set().add({ if c { return 7; } 3 });
      s.len()
    }
    fn main() {
      println(base(), remove_base(), add_base(), key(true), key(false));
      println(value(true), value(false), elem(true), elem(false));
    }
    "#,
    "drsv7 5 4 91 4\nkk4 3 7 1\n",
  );
}

#[test]
fn function_values_use_the_same_update_rules() {
  expect(
    r#"
    type D = dict<str, int>;
    type S = set<int>;
    type F = frozenset<int>;
    fn main() {
      let put: (D, str, int) => D = insert;
      let drop: (D, str) => D = remove;
      let plus: (S, int) => S = add;
      let minus: (F, int) => F = remove;
      let d = put(dict(), "x", 6);
      println(d, drop(d, "x"), plus(set(), 2), minus(frozenset(), 3));
    }
    "#,
    "{\"x\": 6} {} {2,} frozenset()\n",
  );
}

#[test]
fn a_computed_missing_part_keeps_the_other_column() {
  expect(
    r#"
    multi fn choose(x: i32) -> int { int(x) }
    multi fn choose(x: bool) -> str { "a" }
    fn main() {
      let a = dict::fromkeys([], choose(2)).insert("y", 3);
      let b = {choose(4): []}.insert(2, [1]);
      println(a, b);
    }
    "#,
    "{\"y\": 3} {4: [], 2: [1]}\n",
  );
}
