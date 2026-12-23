use super::expect;

#[test]
fn macro_guide() {
  super::expect_guide(include_str!("../../rfcs/0152-compile-time-macros.md"));
}

#[test]
fn chained_macros_receive_syntax_in_the_callers_scope() {
  expect(
    r#"
    use std::logging::debug as inspect;
    macro choose($value, $ready, $fallback) {
      if $ready { $value } else { $fallback }
    }
    macro twice($expr) { $expr + $expr }
    macro convert<$T>($expr) { $expr.as::<$T>() }
    macro double($x) { $x.#twice() }
    const START: i32 = (1 + 2).#twice();
    fn next(x: i32) -> i32 { print(x); x }
    fn main() {
      let mut x = START;
      println(next(7).#choose(false, fallback: x));
      println(next(2).#double());
      let value = { x += 1; x }.#inspect().#convert::<int>();
      println(x, value + 1n);
      println("goo".#std::logging::debug().upper());
    }
    "#,
    "6\n224\ndebug 7\n7 8\ndebug goo\nGOO\n",
  );
}

#[test]
fn arguments_retain_grouping_control_flow_and_literal_context() {
  expect(
    r#"
    const FACTOR: i32 = #square(1 + 2);
    fn next(n: i32) -> i32 { print(n); n }
    fn main() {
      println(FACTOR);
      println(#twice(next(2)));
      println(#once(next(3)));
      println(#choose(false, yes: next(8), no: next(7)));
      let bytes: bytearray = #identity(b"goo");
      let values: [i32] = #identity([]);
      println(bytes.decode(), values.append(5));
      println([1, 2].map(#identity(x => x + 1)));
      println(#identity(#identity("x")).upper());
      println(#square(x: 1 + 3));
    }
    macro square($x: Expr) { $x * $x }
    macro twice($x) { $x + $x }
    macro once($x) { let v = $x; v + v }
    macro choose($cond, $yes, $no) { if $cond { $yes } else { $no } }
    macro identity($arg) { $arg }
    "#,
    "9\n224\n36\n77\ngoo [5]\n[2, 3]\nX\n16\n",
  );
}

#[test]
fn template_bindings_and_captures_do_not_shadow_each_other() {
  expect(
    r#"
    fn main() {
      let base = 4;
      let value = 10;
      let plus = #make(value);
      println(plus(5), #add(#add(base)));
      println(#rows(value), #select(value));
      println(#change({ let mut value = 7; value += 1; value }));
      let pair = (1, 2);
      let whole @ (x, y) = pair;
      println(whole, #identity(x + y));
    }
    macro make($x) {
      let value = 2;
      (base: i32) => value * base + $x
    }
    macro add($x) {
      let base = 7;
      base + $x
    }
    macro rows($arg) { [value + $arg for value in [1, 2]] }
    macro select($x) { match (1, 2) { (value, base) => value + base + $x } }
    macro change($x) {
      let mut value = 1;
      value += $x;
      value
    }
    macro identity($expr) { $expr }
    "#,
    "20 18\n[11, 12] 13\n9\n(1, 2) 3\n",
  );
}

#[test]
fn stacked_attributes_keep_method_names_generic_defaults_and_cleanup() {
  expect(
    r#"
    struct Stage<T> { id: T }
    impl<T> Stage<T> {
      #[trace(label: "opening")]
      #[protocol(enter)]
      fn open(self) -> T { self.id }

      #[protocol(exit)]
      #[trace("closing")]
      fn close(self) { println("done"); }
    }
    macro trace($f: FunctionDecl, $label) {
      println($label, $f.name);
      $f.body
    }
    macro scope($f: FunctionDecl) {
      with name = (Stage { id: $f.name }) {
        println(name);
        $f.body
      }
    }
    #[trace("one")]
    #[trace("two")]
    #[scope]
    fn train<T>(name: [T], skip: bool = true) {
      if skip { println(len(name)); return; }
      println("staying");
    }
    fn main() {
      train([1, 2, 3]);
      train([false], skip: false);
      with id = #stage(3) { println(id); }
    }
    macro stage($x) { Stage { id: $x } }
    "#,
    concat!(
      "one train\ntwo train\nopening open\ntrain\n3\nclosing close\ndone\n",
      "one train\ntwo train\nopening open\ntrain\nstaying\nclosing close\ndone\n",
      "opening open\n3\nclosing close\ndone\n"
    ),
  );
}

#[test]
fn macros_in_defaults_interpolation_indexing_guards_and_labeled_loops() {
  expect(
    r#"
    fn main() {
      let mut numbers = [1, 2, 3];
      numbers[#value(1)] = #value(5);
      let x = 20;
      println(f"{#value(numbers[1])} {plus(x)}");
      println(numbers[#value(0)..#value(2)]);
      let mut n = 0;
      while #value(n < 3) { n += 1; }
      println([#value(a) for a in #value(numbers) if #value(a > 2)], n);
      println(#find(numbers));
    }
    fn plus(x: i32, n: i32 = #offset(x)) -> i32 { n }
    macro value($x) { $x }
    macro offset($arg) { let x = 2; #value($arg) + x }
    macro find($xs) {
      'found: loop {
        for x in $xs { if x > 1 { break 'found x; } }
        break 0;
      }
    }
    "#,
    "5 22\n[1, 5]\n[5, 3] 3\n5\n",
  );
}

#[test]
fn kernels_keep_their_exported_signature_after_expansion() {
  expect(
    r#"
    #[scale(by: 3.0)]
    #[kernel(grad)]
    pub fn predict(x: float) -> float { #square(x) }
    macro scale($item: FunctionDecl, $by) { $item.body * $by }
    macro square($value) { $value * $value }
    fn main() { println(predict(2.0)); }
    "#,
    "12.0\n",
  );
}

#[test]
fn macro_documentation_examples() {
  let guide = include_str!("../../docs/macros.md");
  let mut count = 0;
  for example in guide.split("```rust\n").skip(1) {
    let (source, rest) = example.split_once("```").unwrap();
    let (_, output) = rest.split_once("```text\n").unwrap();
    expect(source, output.split_once("```").unwrap().0);
    count += 1;
  }
  assert_eq!(count, 2);
}

#[test]
fn standard_logging_guide_and_gradient_example() {
  super::expect_guide(include_str!("../../rfcs/0153-logging-macros.md"));
  expect(
    include_str!("../../examples/trace_training.goo"),
    concat!(
      "call update\ncall open\ndebug 2.0\ncall close\n1.5\n",
      "call update\ncall open\ncall close\nNone\n"
    ),
  );
}

#[test]
fn standard_logging_is_lexical_and_observes_an_expression_once() {
  expect(
    r#"
    use mod std::logging as log;
    #[log::trace]
    fn countdown(value: i32, println: bool) -> i32 {
      if value == 0 { return 0; }
      1 + countdown(value - 1, println)
    }
    fn main() {
      let mut n = 0;
      let value = 4;
      let saved = #observe({ n += 1; countdown(value - 2, false) });
      println(saved, n, value);
      use std::logging::debug as observe;
    }
    "#,
    "call countdown\ncall countdown\ncall countdown\ndebug 2\n2 1 4\n",
  );
}
