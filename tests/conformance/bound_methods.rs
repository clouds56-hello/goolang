use super::expect;

#[test]
fn bound_methods_guide() {
  super::expect_guide(include_str!("../../rfcs/0058-bound-methods.md"));
}

#[test]
fn methods_supply_callback_context_including_for_empty_inputs() {
  expect(
    r#"
    impl<T> Metric<T> {
      fn build(v: T) -> Self { Self { v } }
      fn read(self) -> T { self.v }
      fn pair<U>(self, extra: U) -> (T, U) { (self.v, extra) }
      fn present(self, name: str) -> (str, T) { (name, self.v) }
      fn same(self, value: T) -> T { value }
    }
    struct Metric<T> { v: T }
    type Weight = Metric<int>;

    fn bind<T>(m: Metric<T>) -> (str) => (str, T) { m.present }
    fn extract<T>(m: Metric<T>) -> () => T { m.read }
    fn main() {
      let m = Weight::build(7);
      let f = bind(m);
      let things = ["lime", "pear"].map(f);
      let empty = [].map(m.present);
      let pairs = [[], [1, 2].map(m.pair::<i32>)];
      println(things, empty, pairs);
      let mixed = [Option::None, Option::Some(m.same)];
      println(mixed[1].unwrap_or(m.same)(4));
      println([1, 2].map(m.same), [5, 6].map(m.pair::<i32>));
      let more = [Option::None, Option::Some(m.pair::<str>)];
      println(more[1].map(f => f("box")));
      let keep = extract(m);
      println(keep(), Option::None.unwrap_or_else(keep));
    }
    "#,
    concat!(
      "[(\"lime\", 7), (\"pear\", 7)] [] [[], [(7, 1), (7, 2)]]\n",
      "4\n",
      "[1, 2] [(7, 5), (7, 6)]\n",
      "Option::Some((7, \"box\"))\n",
      "7 7\n",
    ),
  );
}

#[test]
fn bound_receivers_run_at_selection_and_arguments_keep_source_order() {
  expect(
    r#"
    struct Shift { factor: i32 }
    impl Shift {
      fn add(self, x: i32, extra: i32 = self.factor) -> i32 { x + self.factor + extra }
      fn constant(self) -> i32 { self.factor }
      fn factory(self) -> (i32) => i32 { x => self.factor + x }
      fn with<T>(self, item: T) -> (i32, T) { (self.factor, item) }
      fn decorate(self, f: () => i32 = self.constant) -> i32 { f() + self.factor }
    }
    fn note(n: i32) -> i32 { print(n); n }
    fn shift(n: i32) -> Shift { print(n); Shift { factor: n } }
    fn main() {
      let saved = shift(2).add;
      println(saved(4, 6), saved(3, 4));
      println(shift(7).add(3));
      let input = note(1);
      println(shift(2).add(input, note(3)));
      let f = shift(4).constant;
      println(f(), f());
      let make = shift(5).factory;
      println(make()(8), make()(9));
      let first = note(3);
      println(shift(4).with::<i32>(first));
      println(shift(8).decorate());
      let callback = shift(3).with::<bytearray>;
      println(callback(b"goo"));
      let deferred = () => shift(6).constant;
      let read = deferred();
      println(read(), read());
    }
    "#,
    "212 9\n717\n1236\n44 4\n513 14\n34(4, 3)\n816\n3(3, bytearray(b'goo'))\n66 6\n",
  );
}

#[test]
fn plain_fields_package_functions_and_methods_have_distinct_roles() {
  expect(
    r#"
    fn main() {
      let w = Word { score: x => x + 30, value: 4 };
      let score = w.score;
      let double = w.double;
      println(w.score(2), score(2), w.double(2), double(2), Word::double(w, 2), main::double(w, 2));
      let other = w.score::<str>;
      println(other("a"), w.score::<bool>(false));
      let choose = w.select::<i32>;
      println(choose(6), w.select("hello"));
      let size = w.len;
      println(size(), [1, 2, 3].len());
    }
    struct Word { score: (i32) => i32, value: i32 }
    impl Word {
      fn len(self) -> i32 { self.value }
      fn double(self, n: i32) -> i32 { self.value * n }
      fn score<T>(self, x: T) -> i32 { self.value }
      multi fn select(self, x: str) -> i32 { x.len() }
      multi fn select<T>(self, x: T) -> i32 { self.value }
    }
    fn double(w: Word, n: i32) -> i32 { w.value + n }
    "#,
    "4 32 8 8 8 6\n4 4\n4 5\n4 3\n",
  );
}
