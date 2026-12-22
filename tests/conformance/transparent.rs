use super::{expect, expect_guide};

#[test]
fn transparent_guide() {
  expect_guide(include_str!("../../rfcs/0300-transparent-enums.md"));
}

#[test]
fn transparent_variants_keep_nominal_methods_patterns_and_display() {
  expect(
    r#"
    #[transparent]
    enum Input { Missing, Text(str), Flag(bool), Pair((i32, str)) }
    type Alias = Input;
    impl Input {
      fn label(self) -> str {
        match self {
          Input::Text(s) => s,
          Alias::Flag(true) => "yes",
          Input::Flag(false) | Input::Missing => "no",
          Input::Pair((n, s)) => s + str(n),
        }
      }
    }
    fn as_input(x: str | bool) -> Input { x }
    fn main() {
      let values: [Input] = ["abc", true, None, Input::Pair((3, "pair")), false];
      for item in values { println(item.label()); }
      println(values[0] == Input::Text("abc"), as_input(false) == Alias::Flag(false));
      println(values[2] == Alias::Missing, values[1] != values[2], as_input("word"));
      if let Input::Pair((3, s)) = values[3] { println(s); }
    }
    "#,
    "abc\nyes\nno\npair3\nno\ntrue true\ntrue true Input::Text(\"word\")\npair\n",
  );
}

#[test]
fn transparent_union_fields_remap_only_the_selected_subset() {
  expect(
    r#"
    #[transparent]
    enum Item { Text(str), Number(i32 | int), Empty, Flag(bool) }
    fn tag(x: Item) -> str {
      match x {
        Item::Number(n: int) => "big " + str(n),
        Item::Number(n: i32) => "word " + str(n),
        Item::Text(s) => s,
        Item::Flag(v) => str(v),
        Item::Empty => "empty",
      }
    }
    fn value(x: bool | i32 | str | int | None) -> Item { x }
    fn main() {
      for x in [value(2), value(3n), value(true), value(None), value("text")] {
        println(x, tag(x));
      }
      println(value(2) == Item::Number(2), value(3n) == Item::Number(3n));
      let i: i32 | int = 9n;
      println(tag(i), tag(Item::Number(i)));
    }
    "#,
    concat!(
      "Item::Number(2) word 2\nItem::Number(3) big 3\nItem::Flag(true) true\n",
      "Item::Empty empty\nItem::Text(\"text\") text\ntrue true\nbig 9 big 9\n",
    ),
  );
}

#[test]
fn transparent_single_variants_and_disjoint_generic_payloads() {
  expect(
    r#"
    #[transparent]
    enum UserId<T> { Id(T) }
    #[transparent]
    enum Batch<T> { End, Many([T]) }
    fn read<T>(value: UserId<T>) -> T {
      let UserId::Id(t) = value;
      t
    }
    fn count<T>(b: Batch<T>) -> i32 {
      match b {
        Batch::Many(xs) => xs.len(),
        Batch::End => -1,
      }
    }
    fn main() {
      let a: UserId<int> = 7;
      let b = UserId::Id("seven");
      println(a, read(a), read(b), a == UserId::Id(7n), read("direct"));
      let xs: Batch<int> = [];
      let end: Batch<str> = None;
      println(count(xs), count(end), count(Batch::Many([false, true])), count([1, 2, 3]));
      println(xs == Batch::<int>::Many([]), end);
    }
    "#,
    "UserId::Id(7) 7 seven true direct\n0 -1 2 3\ntrue Batch::End\n",
  );
}

#[test]
fn public_recursive_enums_do_not_require_a_python_conversion() {
  expect(
    r#"
    #[transparent]
    enum Tree { Leaf(i32), Branch([Tree]) }
    pub fn sum_tree(node: Tree) -> i32 {
      match node {
        Tree::Leaf(i) => i,
        Tree::Branch(nodes) => nodes.map(sum_tree).sum(),
      }
    }
    fn main() {
      let pair: Tree = [Tree::Leaf(2), 3];
      println(sum_tree(Tree::Branch([pair, Tree::Leaf(7)])));
    }
    "#,
    "12\n",
  );
}

#[test]
fn transparent_payloads_can_fill_the_unique_present_alternative() {
  expect(
    r#"
    #[transparent]
    enum Item { Count(int), Label(str) }
    impl Item {
      fn display(self) -> str {
        match self {
          Item::Count(n) => str(n),
          Item::Label(s) => s,
        }
      }
    }
    fn choose(n: i32) -> Item? {
      match n { 0 => None, 1 => 12, _ => "found" }
    }
    fn read(item: Item?) -> str? { item?.display() }
    fn main() {
      println(read(None), read(3), read("x"));
      for n in 0..3 { println(read(choose(n))); }
    }
    "#,
    "None 3 x\nNone\n12\nfound\n",
  );
}

#[test]
fn transparent_payloads_allow_more_specific_overloads() {
  expect(
    r#"
    #[transparent]
    enum Input { Binary(bytes), Text(str) }
    multi fn classify(x: str) -> str { "str" }
    multi fn classify(x: Input) -> str { "input" }
    multi fn classify(x: bool) -> str { "bool" }
    fn choose(flag: bool) -> Input {
      if flag { "raw" } else { Input::Binary(b"x") }
    }
    fn main() {
      println(classify("str"), classify(b"x"), classify(true), classify(choose(true)));
      println("str".classify(), b"x".classify(), choose(false));
    }
    "#,
    "str input bool input\nstr input Input::Binary(b'x')\n",
  );
}
