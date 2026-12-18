use super::expect;

#[test]
fn type_argument_placeholders_guide() {
  super::expect_guide(include_str!(
    "../../rfcs/0137-type-argument-placeholders.md"
  ));
}

#[test]
fn explicit_types_reach_inside_a_partly_known_argument() {
  expect(
    r#"
    fn read<X, Y>(pair: (X, Y)) -> (X, Y) { pair }

    struct Tag<X, Y> { fields: [(X, Y)] }
    enum Data<X, Y> { Pair((X, Y)), Empty }

    fn main() {
      let (n, text) = read::<int, _>((1 << 68, "ok"));
      let tag = Tag::<_, bytearray> { fields: [(text, b"goo")] };
      let mut code = tag.fields[0].1;
      code[0] = 71;
      let item = Data::<_, [str]>::Pair((n, []));
      if let Data::Pair((wide, rows)) = item {
        println(wide >> 67, rows, code.decode());
      }
    }
    "#,
    "2 [] Goo\n",
  );
}

#[test]
fn alias_order_owner_and_member_have_distinct_positions() {
  expect(
    r#"
    struct Duo<L, R> { left: L, right: R }
    type Swap<A, B> = Duo<B, A>;

    impl<L, R> Duo<L, R> {
      fn make<T>(a: L, b: R, f: (R) => T) -> (L, T) { (a, f(b)) }
      fn note<T, U>(self, label: T, mark: U) -> (R, T, U) { (self.right, label, mark) }
    }

    fn main() {
      let (x, n) = Swap::<_, int>::make::<_>(1 << 70, "abc", s => s.len());
      let pair = Swap::<str, _> { right: "id", left: x };
      let tag: (i32, str) => (str, i32, str) = pair.note::<_, str>;
      println(x >> 69, tag(n, "*"), pair.note::<str, _>("tag", true));
    }
    "#,
    "2 (\"id\", 3, \"*\") (\"id\", \"tag\", true)\n",
  );
}

#[test]
fn a_fixed_position_can_select_a_result_or_callback_in_a_union() {
  expect(
    r#"
    type Answer = Result<i32, str> | Result<str, i32>;
    type Text = (str, i32) => str;
    type Number = (i32, str) => i32;

    fn first<A, B>(a: A, b: B) -> A { a }
    fn fail<A, B>(reason: B) -> Result<A, B> { Result::Err(reason) }

    fn main() {
      let value: Answer = Result::<_, str>::Err("none");
      let other: Answer = fail::<_, i32>(3);
      let f: Text | Number = first::<_, str>;
      if value is Result<i32, str> { println(value.unwrap_or(5)); }
      if other is Result<str, i32> { println(other.unwrap_or("absent")); }
      if f is Number { println(f(8, "ok")); }
    }
    "#,
    "5\nabsent\n8\n",
  );
}

#[test]
fn placeholders_count_for_the_generic_arity_of_an_overload() {
  expect(
    r#"
    multi fn pick<T>(x: T, y: i32) -> str { "one" }
    multi fn pick<T, U>(x: T, y: U) -> str { "two" }

    fn main() {
      let both: (str, i32) => str = pick::<_, _>;
      println(pick::<_>("a", 2), "a".pick::<_, i32>(2), both("a", 2));
    }
    "#,
    "one two two\n",
  );
}

#[test]
fn named_argument_order_and_omitted_callbacks_are_preserved() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { println(n); n }
    fn doubled(n: i32) -> i32 { mark(n * 2) }

    fn combine<A, B, C>(
      a: A, b: A, f: (B, B) => C, using doubled: (A) => B
    ) -> C {
      f(a.doubled(), b.doubled())
    }

    fn main() {
      let out = combine::<_, _, str>(b: mark(3), f: (x, y) => str(x + y), a: mark(2));
      println(out);
    }
    "#,
    "3\n2\n4\n6\n10\n",
  );
}

#[test]
fn a_record_update_or_projection_can_fill_an_open_position() {
  expect(
    r#"
    struct Entry<T, U> { key: T, values: [U] }

    fn main() {
      let row = Entry { key: "a", values: [5] };
      let empty = Entry::<str, _> { values: [], ..row };
      let err = Result::<_, str>::Err("missing").unwrap_or(9);
      let values = list::<_>().append(err);
      println(row.values, empty.key, empty.values, values);
    }
    "#,
    "[5] a [] [9]\n",
  );
}

#[test]
fn either_dictionary_column_can_contextualize_a_computed_source() {
  expect(
    r#"
    fn keep<X>(x: X) -> X { x }
    type Fields<A, B> = dict<str, (A, B)>;

    fn main() {
      let a = dict::<int, _>(keep({1: "x"}));
      let b = dict::<_, bytearray>(if true { [("y", b"goo")] } else { [] });
      let keys: [int] = a.keys();
      let mut code = b["y"];
      code[0] = 71;
      let c = Fields::<_, int>::fromkeys(["z"], (true, 1 << 67));
      let d: dict<str, bool> = dict::<str, _>();
      println(a[keys[0]], code.decode(), c["z"].1 >> 65, d.len());
    }
    "#,
    "x Goo 4 0\n",
  );
}

#[test]
fn partial_collection_references_are_typed_at_the_use_site() {
  expect(
    r#"
    fn main() {
      let make: () => set<str> = set::<_>;
      let pairs = [[("a", 1)], [("b", 2)]].map(dict::<_, i32>);
      let words = ["a", "to"].map(list::<_>);
      let fill: ([str], i32) => dict<str, i32> = dict::<_, i32>::fromkeys;
      println(make().len(), pairs[0]["a"], words[1], fill(["z"], 4)["z"]);
    }
    "#,
    "0 1 [\"t\", \"o\"] 4\n",
  );
}

#[test]
fn an_in_scope_underscore_is_still_a_type_parameter() {
  expect(
    r#"
    fn pair<A, B>(a: A, b: B) -> (A, B) { (a, b) }
    fn tag<_>(x: _) -> (_, str) { pair::<_, str>(x, "ok") }
    fn reverse<X, Y>(a: X, b: Y) -> (Y, X) { pair::<_, X>(b, a) }

    fn main() {
      println(tag(4), reverse("t", true));
    }
    "#,
    "(4, \"ok\") (true, \"t\")\n",
  );
}

#[test]
fn a_method_wins_over_a_free_function_with_compatible_placeholders() {
  expect(
    r#"
    struct Row { n: i32 }
    impl Row {
      fn render<T>(self, value: T) -> str { "method" }
    }
    fn render<U>(row: Row, value: U) -> str { "free" }
    fn main() {
      let row = Row { n: 3 };
      let show: (str) => str = row.render::<_>;
      println(render::<_>(row, 1), row.render::<_>(true), show("ok"));
    }
    "#,
    "method method method\n",
  );
}
