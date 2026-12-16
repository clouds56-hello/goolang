use super::expect;

#[test]
fn explicit_type_argument_guide() {
  let program = include_str!("../../rfcs/0019-explicit-type-arguments.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(
    program,
    "empty\n[1, 2, 3] Goo 1208925819614629174706176\n3 4\n",
  );
}

#[test]
fn generic_callables_keep_the_callers_parameters_and_alias_order() {
  expect(
    r#"
    type Swapped<A, B> = Two<B, A>;
    struct Two<X, Y> { first: X, second: Y }
    type Checked<T> = Result<T, str>;
    type Pair<T> = (T, T);
    fn rev<X, Y>(a: X, b: Y) -> Swapped<X, Y> {
      Swapped::<X, Y> { second: a, first: b }
    }
    fn same<A>(x: A) -> A { x }
    fn use_second<A, B>(unused: A, value: B) -> B {
      let f = same::<B>;
      let one = Option::<B>::Some(f(value));
      if let Option::Some(n) = one { n } else { value }
    }
    fn fail<T>() -> Checked<T> { Checked::<T>::Err("failed") }
    fn main() {
      let row = rev::<str, Pair<int>>("abc", (1, 1 << 70));
      println(row.first, row.second);
      let f = same::<(i32) => int>(n => int(n + 3));
      println(f(5), use_second::<int, str>(111, "ok"));
      let x = Result::<Pair<int>, str>::Ok((5, 6));
      if let Checked::Ok((a, b)) = x { println(a + b); }
      if let Checked::Err(text) = fail::<dict<str, Pair<int>>>() { println(text); }
    }
    "#,
    "(1, 1180591620717411303424) abc\n8 ok\n11\nfailed\n",
  );
}

#[test]
fn overload_selection_method_pipe_and_callback_inference() {
  expect(
    r#"
    multi fn pick<T>(x: T) -> T { x }
    multi fn pick<A, B>(x: (A, B)) -> B { x.1 }
    multi fn kind<T>(x: T) -> str { "scalar" }
    multi fn kind<T>(x: [T]) -> str { "list" }
    fn transform<A, B>(value: A, f: (A) => B) -> B { f(value) }
    fn merge<A, B, C>(a: A, b: B, f: (A, B) => C) -> C { f(a, b) }
    fn trace(n: i32) -> i32 { print(n); n }
    fn main() {
      let f = pick::<int, str>;
      println(f((8, "xyz")), 123.pick::<int>(), (34, "abc") |> pick::<int, str>);
      println(kind::<i32>(3), kind::<i32>([3]));
      println(trace(1) |> merge::<i32, i32, str>(trace(2), (a, b) => str(a + b)));
      println(trace(3).merge::<i32, i32, i32>(trace(4), (a, b) => a * b));
      println(transform(7, n => str(n)), 40 |> transform(n => n + 2));
      println(merge(2, "a", (n, s) => s * n));
      let v = 8 >> 2;
      println(v < 3, pick::<int>(8) >> 2, 5 > pick::<i32>(3));
    }
    "#,
    "xyz 123 abc\nscalar list\n123\n3412\n7 42\naa\ntrue 2 true\n",
  );
}

#[test]
fn typed_collections_enforce_value_context_and_keep_union_tags() {
  expect(
    r#"
    fn id<T>(x: T) -> T { x }
    fn main() {
      let empty = list::<(str, int)>();
      let d = [] |> dict::<str, int>;
      println(empty, d);
      let s = [1, 2] |> set::<int>;
      println(s, [("key", 1)].dict::<str, int>());
      let buffers = list::<bytearray>([b"goo", b"abc"]);
      let mut b = buffers[1];
      b[0] = 65;
      println(buffers[1].decode(), b.decode());
      let flags = frozenset::<bool>();
      println(flags.len(), list::<int>().append(1n));
      let v = id::<None | int>(None);
      println(v, id::<None | int>(2n), id::<(i32,)>((1,)));
      let numbers = list::<int | str>([1n, "x"]);
      println(numbers);
    }
    "#,
    "[] {}\n{1, 2} {\"key\": 1}\nabc Abc\n0 [1]\nNone 2 (1,)\n[1, \"x\"]\n",
  );
}

#[test]
fn specialized_values_and_direct_calls_reuse_recursive_functions() {
  expect(
    r#"
    fn forever<T>(n: i32, value: T) -> T {
      if n == 0 { value } else { forever::<T>(n - 1, value) }
    }
    fn transform<A, B>(value: A, f: (A) => B) -> B { f(value) }
    fn main() {
      let copy = forever::<str>;
      let xs = [copy, forever::<str>];
      println(xs[0](50000, "done"), forever::<bool>(50000, true));
      let twice = transform::<int, (int) => int>(2, factor => n => n * factor);
      println(twice(6));
    }
    "#,
    "done true\n12\n",
  );
}
