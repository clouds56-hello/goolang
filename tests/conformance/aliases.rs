use super::expect;

#[test]
fn generic_alias_guide() {
  let program = include_str!("../../rfcs/0018-generic-aliases.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, "a 5\nb 11\n9 absent None\n");
}

#[test]
fn alias_arguments_reorder_repeat_and_compose_in_constructors() {
  expect(
    r#"
    fn main() {
      let p: Rev<str, int> = Rev { first: 9, second: "abc" };
      let q = Rev { second: 3n, first: "xyz" };
      let Rev { first: a, second: b } = p;
      println(a, b, q.first, q.second);
      let y = Diag { first: "x", second: "y" };
      println(y.first, y.second);
      let empty: Absent<int> = Absent { value: None };
      if let Absent { value: None } = empty { println("empty"); }
      let full: Absent<int> = Absent { value: 99n };
      if let Absent { value: (n: int) } = full { println(n); }
      let b = Buffers { second: b"goo", first: "source" };
      let Buffers { second: mut buffer, .. } = b;
      buffer[0] = 71;
      println(b.first, b.second, buffer);
      let d: Doubled<i32> = Doubled { first: (4, 1), second: (5, 6) };
      println(d.first, d.second);
    }
    type Rev<A, B> = Two<B, A>;
    type Diag<T> = Two<T, T>;
    type Doubled<T> = Diag<Pair<T>>;
    type Buffers<T> = Rev<bytearray, T>;
    type Pair<T> = (T, T);
    struct Two<T, E> { first: T, second: E }
    struct Boxed<T> { value: T }
    type Absent<T> = Boxed<T | None>;
    "#,
    "9 abc xyz 3\nx y\nempty\n99\nsource bytearray(b'goo') bytearray(b'Goo')\n(4, 1) (5, 6)\n",
  );
}

#[test]
fn aliases_in_generic_functions_and_recursive_enums_preserve_parameter_order() {
  expect(
    r#"
    type Row<K, V> = (K, V);
    type Records<K, V> = Chain<Row<K, V>>;
    type Outcome<E, T> = Result<T, E>;
    type Checked<T> = Outcome<str, T>;
    type Func<A, B> = (A) => B;
    type Id<T> = T;
    type Table<K, V> = dict<K, V>;
    type ByName<V> = Table<str, V>;
    enum Chain<T> { Node(T, Chain<T>), End }

    fn lookup<T>(rows: Records<str, T>, key: str) -> Checked<T> {
      let mut rest = rows;
      while let Records::Node((name, value), tail) = rest {
        if name == key { return Checked::Ok(value); }
        rest = tail;
      }
      Checked::Err("missing")
    }
    fn apply<A, B>(rows: Records<str, A>, f: Func<A, B>, key: str) -> Checked<B> {
      let value = lookup(rows, key)?;
      Outcome::Ok(f(value))
    }
    fn first<T>(d: ByName<T>, name: str) -> Option<T> { d.get(name) }
    fn main() {
      let end: Records<str, int> = Records::End;
      let items = Records::Node(("b", 2n), Records::Node(("a", 1n), end));
      let factor: Id<int> = 4;
      for key in ["a", "b", "z"] {
        let value: Outcome<str, int> = apply(items, (n: int) => n * factor, key);
        match value {
          Outcome::Ok(n) => println(key, n),
          Outcome::Err(e) => println(key, e),
        }
      }
      let table: ByName<Id<[str]>> = {"a": ["one", "two"]};
      if let Option::Some(words) = first(table, "a") { println(words.len()); }
    }
    "#,
    "a 4\nb 8\nz missing\n2\n",
  );
}

#[test]
fn aliases_canonicalize_concrete_unions_and_defer_key_validation() {
  expect(
    r#"
    type Maybe<T> = T | None;
    type Either<A, B> = A | B;
    type Repeated<T> = Maybe<Maybe<T>>;
    type Keys<K> = frozenset<K>;
    type Index<K, V> = dict<K, V>;
    type Same<A> = Either<A, A>;
    type Packet<T> = (bytes, T);
    const ANSWER: Same<int> = 42n;
    fn display(v: Repeated<Either<int, str>>) -> str {
      match v { None => "-", n: int => str(n), s: str => s }
    }
    fn main() {
      let keys: Keys<str> = frozenset(["a", "b", "a"]);
      let items: Index<str, Packet<int>> = {"a": (b"test", 5)};
      let none: Maybe<None> = None;
      let value: Maybe<int | None> = ANSWER;
      println(display(none), display(value), display("yes"));
      println("b" in keys, items["a"]);
    }
    "#,
    "- 42 yes\ntrue (b'test', 5)\n",
  );
}
