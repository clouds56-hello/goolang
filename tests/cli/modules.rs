use super::*;

#[test]
fn standard_reexports_keep_their_identity_across_packages_and_local_aliases() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nhelpers = { path = 'helpers' }",
  );
  write(root, "helpers/Goo.toml", "[package]\nname = 'helpers'");
  write(
    root,
    "helpers/src/exports.goo",
    "pub use std::iter::sum as total; pub use std::num::int as Count;",
  );
  write(
    root,
    "src/fees.goo",
    "fn sum(xs: [i32]) -> i32 { xs.std::iter::sum() + 2 }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use helpers::{Count, total};
    use mod helpers::exports as h;
    use mod std::iter as it;
    fn total_in_file(xs: [i32]) -> i32 { xs.std::iter::sum() }
    fn main() {
      let xs = [1, 2, 3];
      let n: Count = h::Count(xs.h::total());
      println(n, xs.total(), total_in_file(xs));
      {
        println(xs.it::sum(), it::sum(xs), xs.h::total());
        use mod fees as it;
      }
      println(xs.it::sum(), std::iter::sum(xs));
    }
    "#,
  );
  both(root, ".", "6 6 6\n8 8 6\n6 6\n");
}

#[test]
fn explicit_selectors_use_aliases_and_block_imports_without_flattening() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'scores'");
  write(
    root,
    "src/metrics.goo",
    r#"
    struct Score { n: i32 }
    impl Score { fn total(self) -> i32 { self.n } }
    fn adjusted(x: Score, by: i32 = 1) -> i32 { x.n + by }
    fn twice<T>(x: T) -> (T, T) { (x, x) }
  "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use metrics::Score;
    fn total(x: Score) -> i32 { x.n + 5 }
    fn main() {
      let x = Score { n: 7 };
      println(x.total(), x.::total(), ::total(x), x.metrics::adjusted());
      {
        println(x.total(), x.::total(by: 2), x.m::adjusted().m::twice::<i32>());
        use metrics::adjusted as total;
        use mod metrics as m;
      }
      println(x.::total());
    }
  "#,
  );
  both(root, ".", "7 12 12 8\n7 9 (8, 8)\n12\n");
}

#[test]
fn byte_extrema_use_builtins_only_in_their_lexical_file() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'measure'");
  write(
    root,
    "src/limits.goo",
    r#"
    pub fn min(data: bytes) -> i32 { data.len() }
    pub fn max(data: bytes) -> i32 { data.len() + 10 }
    fn local(data: bytes) -> (i32, i32) { (data.min(), max(data)) }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let data: bytes = b"az";
      println(min(data), data.max(), limits::local(data));
      {
        use limits::min;
        println(data.min(), max(data));
      }
    }
    "#,
  );
  both(
    root,
    "src/main.goo",
    "Option::Some(97) Option::Some(122) (2, 12)\n2 Option::Some(122)\n",
  );
}

#[test]
fn qualified_members_and_imports_work_in_their_lexical_file() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'modules'");
  write(
    root,
    "src/module_a.goo",
    r#"
    fn func(x: i32) -> i32 { x + 10 }
    fn sum(xs: [i32]) -> i32 { 91 }
    const n: i32 = 42;
    struct Point { x: i32 }
    impl Point {
      fn new(x: i32) -> Self { Self { x } }
      fn score(self) -> i32 { func(self.x) }
    }
    enum State<T> { Value(T), Empty }
    type Wrapper<T> = State<T>;
    fn identity<T>(x: T) -> T { x }
    "#,
  );
  write(
    root,
    "src/module_b.goo",
    r#"
    use module_a::func;
    fn wrapper() -> i32 { 1.func() }
    fn helper() -> i32 { func(3) }
    struct Point { x: i32 }
    impl Point { fn score(self) -> i32 { -self.x } }
    fn build() -> Point { Point { x: 7 } }
    "#,
  );
  write(
    root,
    "src/cfg/labels.goo",
    r#"
    const code: i32 = module_a::n + 1;
    fn saved(x: i32) -> i32 { x * 4 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use module_b::{wrapper, helper};
    use cfg::labels::{code, saved as four};
    fn main() {
      println(module_a::func(0), wrapper(), helper(), code, 2.four(), [1,2].sum());
      let a: module_a::Point = module_a::Point::new(5);
      let b = module_b::build();
      println(a.score(), b.score());
      let c: module_a::Wrapper<module_a::Point> = module_a::State::Value(a);
      let f = module_a::identity::<i32>;
      match c {
        module_a::State::Value(module_a::Point { x }) => println(f(x)),
        module_a::State::Empty => println("empty"),
      }
      println([1,2].map(module_a::func));
    }
    "#,
  );
  both(
    root,
    "src/cfg/labels.goo",
    "10 11 13 43 8 3\n15 -7\n5\n[11, 12]\n",
  );
}

#[test]
fn repeated_public_names_and_test_names_have_distinct_exports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'scores'");
  for (module, offset) in [("east", 1), ("west", 2)] {
    write(
      root,
      &format!("src/{module}.goo"),
      &format!(
        r#"
      pub fn score(x: i32) -> i32 {{ x + OFFSET }}
      pub const OFFSET: i32 = {offset};
      #[test] fn calculate() {{ assert(score(7) == 7 + {offset}); }}
    "#
      ),
    );
  }
  assert_eq!(
    success(root, &["test", "--list"]),
    "east::calculate\nwest::calculate\n"
  );
  assert!(success(root, &["test"]).contains("2 passed, 0 failed"));
  assert!(success(root, &["test", "--filter", "west::"]).contains("1 passed, 0 failed"));
  success(root, &["build"]);
  let program = r#"
import importlib.util
spec = importlib.util.spec_from_file_location("scores", "build/scores.pyc")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
for name, offset in [("east", 1), ("west", 2)]:
  assert getattr(m, name + "::score")(7) == 7 + offset
  assert getattr(m, name + "::OFFSET") == offset
assert not hasattr(m, "score") and not hasattr(m, "OFFSET")
"#;
  let check = Command::new(goolang::python::interpreter())
    .current_dir(root)
    .args(["-I", "-S", "-c", program])
    .output()
    .unwrap();
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  for engine in ["bun", "node"] {
    let check = Command::new(engine)
      .current_dir(root)
      .args([
        "-e",
        r#"
      const assert = require('node:assert/strict')
      const bytes = require('node:fs').readFileSync('build/scores.wasm')
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      for (const [name, offset] of [['east', 1], ['west', 2]]) {
        assert.equal(api[name + '::score'](7), 7 + offset)
        assert.equal(api[name + '::OFFSET'].value, offset)
      }
      assert.equal(api.score, undefined)
      assert.equal(api.OFFSET, undefined)
    "#,
      ])
      .output()
      .unwrap();
    assert!(
      check.status.success(),
      "{engine}: {}",
      String::from_utf8_lossy(&check.stderr)
    );
  }
}

#[test]
fn visible_types_keep_priority_over_same_named_files() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "Goo.toml", "[package]\nname = 'types'");
  write(root, "src/Record.goo", "fn helper() -> i32 { 2 }");
  write(root, "src/Imported.goo", "const number: i32 = 9;");
  write(root, "src/Option.goo", "fn flag() -> bool { true }");
  write(root, "src/int.goo", "fn twice(n: int) -> int { n * 2 }");
  write(root, "src/other.goo", "enum Choice { Count(i32), Empty }");
  let main = r#"
    fn main() {
      let value = Record::new(package::Record::helper());
      let state = Imported::Count(package::Imported::number);
      let n = match state {
        Imported::Count(n) => n,
        Imported::Empty => 0,
      };
      let bytes = int::from_bytes(b"B");
      println(value.n, n, package::int::twice(bytes), Option::Some(package::Option::flag()));
    }
    "#;
  let definitions = "
    use other::Choice as Imported;
    struct Record { n: i32 }
    impl Record { fn new(n: i32) -> Self { Self { n } } }
    ";
  for text in [
    format!("{main}{definitions}"),
    format!("{definitions}{main}"),
  ] {
    write(root, "src/main.goo", &text);
    both(root, ".", "2 9 132 Option::Some(true)\n");
  }
}

#[test]
fn receiver_priority_is_local_to_each_call_and_keeps_explicit_paths() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'cart'");
  write(
    root,
    "src/pricing.goo",
    r#"
    struct Cart { prices: [i32] }
    impl Cart {
      fn sum(self) -> i32 { self.prices.sum() }
    }
    fn total(cart: Cart) -> i32 { cart.sum() + 1 }
    fn fee(value: i32) -> i32 { value + 2 }
    "#,
  );
  write(
    root,
    "src/checkout.goo",
    r#"
    use pricing::{Cart, total as sum, fee};
    fn applied(cart: Cart) -> i32 { cart.sum().fee() }
    fn both(cart: Cart) -> (i32, i32) { (sum(cart), pricing::total(cart)) }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use pricing::{Cart, total as with_fee};
    use checkout::{applied, both};
    fn main() {
      let cart = Cart { prices: [1, 2, 3] };
      println(sum(cart), cart.sum(), both(cart), applied(cart));
      println(with_fee(cart), cart.with_fee(), pricing::fee(cart.sum()));
      let with_fee = (c: Cart) => sum(c) + 4;
      println(cart.with_fee(), with_fee(cart), pricing::total(cart));
      println([2, 3].sum(), sum([2, 3]));
    }
    "#,
  );
  both(root, ".", "6 6 (6, 7) 8\n7 7 8\n10 10 7\n5 5\n");
}

#[test]
fn nested_files_leave_qualified_types_and_their_members_intact() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname = 'nested'");
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let cell = model::Cell::new(8);
      let f = model::Cell::read;
      let pick = model::Alias::id::<i32>;
      let other = model::Cell::id::<str>;
      let v: model::Tag = model::Tag::Value(cell);
      let value = match v {
        model::Tag::Value(model::Cell { x }) => x,
        model::Tag::Empty => 0,
      };
      println(value, f(cell), cell.read(), read(cell), pick(2), other("ok"));
      println(model::Cell::value(), package::model::Cell::value(), from_file());
      println(model::Alias::value(), package::model::Alias::value());
      println(model::Tag::Empty, package::model::Tag::Empty());
    }
    use model::Cell::value as from_file;
    "#,
  );
  write(
    root,
    "src/model.goo",
    "
    impl Cell {
      fn new(x: i32) -> Self { Self { x } }
      fn read(self) -> i32 { self.x }
      fn value() -> i32 { 9 }
      fn id<T>(x: T) -> T { x }
    }
    type Alias = Cell;
    enum Tag { Empty, Value(Cell) }
    struct Cell { x: i32 }
    ",
  );
  write(root, "src/model/Cell.goo", "fn value() -> i32 { 40 }");
  write(root, "src/model/Alias.goo", "fn value() -> i32 { 41 }");
  write(root, "src/model/Tag.goo", "fn Empty() -> i32 { 42 }");
  both(root, ".", "8 8 8 8 2 ok\n9 40 40\n9 41\nTag::Empty 42\n");
}

#[test]
fn dependency_keys_and_directories_named_package_do_not_redirect_calls() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    "
    [package]
    name = 'client'
    [dependencies]
    package = { path = 'dep' }
    inner = { path = 'helper' }
    ",
  );
  write(root, "helper/Goo.toml", "[package]\nname = 'helper'");
  write(root, "helper/src/lib.goo", "pub fn read() -> i32 { 7 }");
  write(root, "dep/Goo.toml", "[package]\nname = 'dep'");
  write(
    root,
    "dep/src/inner.goo",
    "pub fn read() -> i32 { 4 }
    pub fn remote() -> i32 { inner::read() }
    pub struct Mark { x: i32 }
    pub const code: i32 = 5;",
  );
  write(
    root,
    "dep/src/package/group.goo",
    "pub fn read() -> i32 { 6 }
    pub struct Mark { x: i32 }
    pub const code: i32 = 8;",
  );
  write(root, "dep/src/group.goo", "pub fn read() -> i32 { 99 }");
  write(
    root,
    "src/inner.goo",
    "pub fn read() -> i32 { 1 }
    pub struct Mark { x: i32 }
    pub const code: i32 = 3;",
  );
  write(
    root,
    "src/local.goo",
    "pub fn read() -> i32 { 2 }
    pub struct Mark { x: i32 }
    pub const code: i32 = 9;",
  );
  write(
    root,
    "src/main.goo",
    "
    use inner::read as helper;
    use package::inner::{read, Mark, code};
    use package::remote;
    use package::package::group::{read as nested, Mark as Tag, code as ext};
    use mod package::inner as own;
    use mod package::package::group as group;
    use mod inner::lib as helper_file;
    fn main() {
      println(own::read(), group::read(), group::code, helper_file::read());
      let a = Mark { x: code };
      let b = Tag { x: ext };
      println(read(), local::read(), remote(), nested(), helper(), a.x, b.x);
    }
    ",
  );
  both(root, ".", "1 6 8 7\n1 2 4 6 7 3 8\n");
}

#[test]
fn block_import_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0086-block-imports.md");
  let mut files = guide
    .split("```rust\n")
    .skip(1)
    .map(|part| part.split_once("```").unwrap().0);
  let main = files.next().unwrap();
  write(root, "Goo.toml", "[package]\nname = 'invoices'");
  write(root, "src/main.goo", main);
  write(root, "src/store.goo", files.next().unwrap());
  let expected = guide
    .split_once("```text\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  both(root, "src/store.goo", expected);
  write(
    root,
    "src/main.goo",
    &main.replace("invoice(prices)", "prices.discounted()"),
  );
  fails(root, &["check"], "use store::discounted;");
}

#[test]
fn block_imports_keep_callbacks_defaults_and_dependencies_in_their_own_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = 'blocks'
    [dependencies]
    fees = { path = 'fees' }
    "#,
  );
  write(
    root,
    "fees/Goo.toml",
    r#"
    [package]
    name = 'fees'
    "#,
  );
  write(
    root,
    "fees/src/updates.goo",
    r#"
    pub fn scale(n: i32, by: i32 = 4) -> i32 { n * by }
    pub fn charge(n: i32, fee: i32 = { use local::amount; n.amount() }) -> i32 { n + fee }
    pub const limit: i32 = 5;
    pub struct Bill { price: i32 }
    impl Bill { pub fn scale(self) -> i32 { self.price + 100 } }
    "#,
  );
  write(
    root,
    "fees/src/local.goo",
    "fn amount(n: i32) -> i32 { n * 2 }",
  );
  write(
    root,
    "src/local.goo",
    "fn amount(n: i32) -> i32 { n * 500 }",
  );
  write(
    root,
    "src/extra.goo",
    r#"
    multi fn scale(n: i32) -> i32 { n + 10 }
    multi fn scale(s: str) -> i32 { s.len() }
    fn identity<T>(x: T) -> T { x }
    fn echo(n: i32) -> i32 { n * n }
    fn inc(n: i32) -> i32 { n + 1 }
    const limit: i32 = 80;
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use extra::inc as scale;

    fn callback(base: i32) -> (i32) => i32 {
      let f = (x: i32) => {
        let y = { use extra::scale; x.scale() + scale("go") };
        x.scale() + y + base
      };
      return f;
      use fees::updates::scale;
    }

    fn apply(scale: (i32) => i32, x: i32) -> i32 {
      use extra::scale;
      scale(x) + x.scale()
    }

    fn main() {
      let f = callback(5);
      println(3.scale(), f(3), apply(x => x * 3, 2));
      {
        let b = Bill { price: 5 };
        println(3.scale(), scale(4, by: 3), b.scale(), scale(b), charge(7), limit);
        use fees::updates::{scale, limit, Bill, charge};
        {
          println(3.scale(), limit, copy::<str>("ok"), [3, 4].map(f));
          use extra::{scale, identity as copy, limit};
        }
        println(3.scale(), limit);
      }
      if 3.scale() == 4 {
        use extra::echo as scale;
        println(3.scale());
      } else { println(scale(3)); }
      let actions = [(n: i32) => { use extra::scale; n.scale() + i } for i in [1,2]];
      println(actions[0](2), actions[1](2));
      for x in [scale(1), 2.scale()] {
        print(x.scale());
        use extra::scale;
      }
      println(3.scale());
      println(match 3.scale() {
        4 => { use fees::scale; 2.scale() },
        x => { use extra::scale; x.scale() },
      });
      println(f"{ { use extra::scale; 3.scale() } } {3.scale()}");
    }
    "#,
  );
  both(
    root,
    ".",
    "4 32 12\n12 12 105 105 21 5\n13 80 ok [32, 37]\n12 5\n9\n13 14\n12134\n8\n13 4\n",
  );
}

#[test]
fn block_imports_hide_same_named_modules_only_in_their_own_region() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = 'bindings'
    "#,
  );
  write(root, "src/Cell.goo", "fn value() -> i32 { 99 }");
  write(root, "src/State.goo", "fn Key(n: i32) -> i32 { n + 90 }");
  write(
    root,
    "src/west.goo",
    r#"
    struct Cell { n: i32 }
    impl Cell {
      fn value() -> i32 { 10 }
      fn local(self) -> Self {
        use east::add;
        Self { n: self.n.add() }
      }
    }
    type Alias = Cell;
    enum State<T> { Key(T), Null }
    "#,
  );
  write(
    root,
    "src/east.goo",
    r#"
    struct Cell {}
    impl Cell { fn value() -> i32 { 20 } }
    fn add(n: i32) -> i32 { n + 1 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      println(Cell::value(), State::Key(3));
      {
        let c: Cell = Cell { n: Cell::value() };
        let y: State<Cell> = State::Key(c.local());
        println(match y {
          State::Null => -1,
          State::Key(Cell { n }) => n,
        });
        {
          println(Cell::value(), package::Cell::value());
          {
            use west::Alias as Cell;
            println(Cell::value());
          }
          println(Cell::value());
          use east::Cell;
        }
        println(Cell::value(), package::State::Key(2));
        use west::{Alias as Cell, State};
      }
      println(Cell::value(), State::Key(1));
      println(f"{ { use east::Cell; Cell::value() } } {Cell::value()}");
      println(({ use west::Cell; Cell::value() }, Cell::value()));
    }
    "#,
  );
  both(
    root,
    "src/Cell.goo",
    "99 93\n11\n20 99\n10\n20\n10 92\n99 91\n20 99\n(10, 99)\n",
  );
}

#[test]
fn block_imports_leave_use_as_a_contextual_word() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'words'");
  write(root, "src/use.goo", "fn inc(n: i32) -> i32 { n + 100 }");
  write(
    root,
    "src/main.goo",
    r#"
    fn use(n: i32) -> i32 { n + 1 }
    fn main() {
      use(1);
      use::inc(0);
      println(use(4), 4.use(), use::inc(4));
      {
        use use::inc as use;
        println(use(4), 4.use(), package::use::inc(4));
      }
      println(use(4));
      let mut use = 3;
      use += 2;
      use in [3, 4, 5];
      println(use);
    }
    "#,
  );
  both(root, ".", "5 5 104\n104 104 104\n5\n5\n");
}

#[test]
fn get_default_uses_the_defining_scope_of_defaults_and_imported_callbacks() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'desk'\n[dependencies]\nstore = { path = 'store' }",
  );
  write(root, "store/Goo.toml", "[package]\nname = 'store'");
  write(
    root,
    "store/src/prices.goo",
    r#"
    pub struct Line { cents: i32 }
    impl Line { pub fn get(self) -> i32 { self.cents } }
    pub fn price(
      menu: dict<str, Line>, name: str,
      amount: i32 = menu.get(name, Line { cents: 12 }).get()
    ) -> i32 { amount }
    pub fn surcharge(m: dict<str, i32>, k: str, d: i32) -> i32 { m.get(k, d) + 4 }
    "#,
  );
  write(root, "src/unrelated.goo", "fn get(s: str) -> i32 { 90 }");
  write(
    root,
    "src/main.goo",
    r#"
    use store::prices::{Line, price};
    fn main() {
      let data = {"tea": 5};
      let tea = Line { cents: 7 };
      let quote = {
        let f = (s: str) => data.get(s, 3);
        println(tea.get(), get(tea), get(data, "tea", 3));
        use store::prices::surcharge as get;
        f
      };
      println(quote("tea"), quote("coffee"), data.get("coffee", 3));
      let get = (s: str) => 42;
      println(price({"tea": tea}, "tea"), price({}, "water"), get(tea), "x".get());
    }
    "#,
  );
  both(root, ".", "7 7 9\n9 7 3\n7 12 7 42\n");
}

#[test]
fn module_aliases_switch_between_files_and_types_inside_nested_blocks() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='switches'");
  write(root, "src/stages.goo", "fn river(x: i32) -> i32 { x * 2 }");
  write(
    root,
    "src/stages/river.goo",
    r#"
    fn next() -> i32 { 10 }
    struct Gate { n: i32 }
    fn sum(xs: [i32]) -> i32 { xs.len() }
    multi fn size(x: str) -> i32 { x.len() }
    multi fn size(x: i32) -> i32 { 4 }
    "#,
  );
  write(
    root,
    "src/stages/garden.goo",
    r#"
    fn next() -> i32 { 20 }
    struct Gate { n: i32 }
    impl Gate { fn next() -> i32 { 30 } }
    "#,
  );
  write(root, "src/mod.goo", "fn next() -> i32 { 40 }");
  write(root, "src/current.goo", "fn next() -> i32 { 50 }");
  write(
    root,
    "src/main.goo",
    r#"
    use stages::river as twice;
    use mod::next as mod;

    impl current::Gate {
      fn open(n: i32) -> Self { Self { n } }
      fn sum(self) -> i32 { self.n }
    }

    fn main() {
      let xs = [1, 2, 3];
      let g = current::Gate::open(7);
      println(current::next(), twice(2), mod(), package::current::next());
      println(xs.sum(), current::sum(xs), sum(g), current::size(3), current::size("go"));
      {
        println(current::next(), current::Gate::next());
        let action = (x: i32) => current::next() + x;
        {
          println(current::next(), action(3));
          println({ use mod stages::river as current; current::next() }, current::next());
          use stages::garden::Gate as current;
        }
        use mod stages::garden as current;
        println(current::next(), action(5));
      }
      println(current::next(), { use mod stages::river; river::next() });
      println(f"{ { use mod mod as current; current::next() } } {current::next()}");
    }
    use mod stages::river as current;
    "#,
  );
  both(
    root,
    ".",
    "10 4 40 50\n6 3 7 4 2\n20 30\n30 23\n10 30\n20 25\n10 10\n40 10\n",
  );
}

#[test]
fn module_aliases_preserve_dependency_types_patterns_and_defaults() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "client"
    [dependencies]
    shop = { path = "dep" }
    "#,
  );
  write(root, "dep/Goo.toml", "[package]\nname = \"shop\"");
  write(
    root,
    "dep/src/model.goo",
    r#"
    pub struct Row { n: i32 }
    impl Row {
      pub fn new(n: i32) -> Row { Row { n } }
      pub fn sum(self) -> i32 { self.n }
    }
    pub type Alias = Row;
    pub enum Side { Left(Row), Right }
    pub const STEP: i32 = 7;
    pub fn add(x: i32, n: i32 = { use mod model as src; src::STEP }) -> i32 { x + n }
    pub fn sum(row: Row) -> i32 { row.n + 91 }
    pub fn keep<T>(x: T) -> T { x }
    "#,
  );
  write(
    root,
    "dep/src/model/Row.goo",
    "pub fn new(n: i32) -> i32 { n + 88 }",
  );
  write(
    root,
    "src/shop/model.goo",
    "fn add(n: i32) -> i32 { n + 500 }",
  );
  write(root, "src/stock.goo", "fn add(n: i32) -> i32 { n * 2 }");
  write(root, "src/stock/Row.goo", "fn new(n: i32) -> i32 { n - 4 }");
  write(
    root,
    "src/main.goo",
    r#"
    use mod shop::model as stock;
    use mod package::shop::model as mine;
    use mod shop::model::Row as extra;
    const X: i32 = stock::STEP;
    fn main() {
      let a: stock::Alias = stock::Row::new(3);
      println(X, a.sum(), sum(a), stock::sum(a), stock::add(1));
      println(mine::add(2), package::stock::add(3), extra::new(3), package::stock::Row::new(10));
      let f = stock::keep::<i32>;
      println([1, 2].map(f));
      let side = stock::Side::Left(a);
      match side {
        stock::Side::Left(stock::Row { n }) => println(n),
        stock::Side::Right => println(0),
      };
    }
    "#,
  );
  both(root, ".", "7 3 3 94 8\n502 6 91 6\n[1, 2]\n3\n");
}

#[test]
fn from_keys_keeps_type_aliases_and_free_functions_in_their_declaring_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = 'press'
    [dependencies]
    store = { path = 'store' }
    "#,
  );
  write(root, "store/Goo.toml", "[package]\nname = 'store'");
  write(
    root,
    "store/src/posts.goo",
    r#"
    pub type Letters<T> = dict<str, T>;
    pub struct Page { title: str }
    impl Page { pub fn fromkeys(self) -> i32 { self.title.len() } }
    pub fn fromkeys(page: Page) -> i32 { 100 + page.title.len() }
    pub fn labels(keys: str, data: Letters<i32> = Letters::fromkeys(keys, 2)) -> i32 {
      data.values().sum()
    }
    "#,
  );
  write(
    root,
    "src/scoring.goo",
    "fn score(s: str) -> i32 { s.len() * 3 }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod store::posts as library;
    use store::posts::fromkeys;

    fn main() {
      let page = library::Page { title: "Hey" };
      println(fromkeys(page), page.fromkeys(), library::fromkeys(page));
      let labels = library::Letters::<bytearray>::fromkeys("aba", b"ok");
      println(labels.keys(), labels["a"].decode(), library::labels("soo"));
      {
        let n = "code".fromkeys();
        use scoring::score as fromkeys;
        use store::posts::Letters as Card;
        let dicts: Card<(i32) => i32> = Card::fromkeys("ab", x => x + n);
        println(dicts["b"](2), page.fromkeys(), fromkeys(page));
        println(dict::fromkeys("ab", n));
      }
      let fromkeys = (s: str) => s.len();
      println("hi".fromkeys(), page.fromkeys(), fromkeys(page));
    }
    "#,
  );
  both(
    root,
    ".",
    "3 3 103\n[\"a\", \"b\"] ok 4\n14 3 3\n{\"a\": 12, \"b\": 12}\n2 3 3\n",
  );
}

#[test]
fn dictionary_projections_respect_block_imports_sibling_files_and_methods() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = 'show'
    [dependencies]
    hall = { path = 'hall' }
    "#,
  );
  write(root, "hall/Goo.toml", "[package]\nname = 'hall'");
  write(
    root,
    "hall/src/rows.goo",
    r#"
    pub type Seats<T> = dict<str, T>;
    pub struct Ticket { id: i32 }
    impl Ticket {
      pub fn sum(self) -> i32 { self.id + 10 }
      pub fn keys(self) -> [str] { [str(self.id)] }
    }
    pub fn sum(t: Ticket) -> i32 { -1 }
    pub fn keys(t: Ticket) -> [str] { ["hall"] }
    pub fn values(d: Seats<i32>) -> [i32] { [d.get("C", 0)] }
    pub fn empty(rows: [(str, i32)] = dict().items()) -> i32 { rows.len() }
    "#,
  );
  write(
    root,
    "src/hidden.goo",
    r#"
    fn sum(xs: [i32]) -> i32 { 13 }
    fn values(d: dict<str, i32>) -> [i32] { [99] }
    fn keys(d: dict<str, i32>) -> [str] { ["hidden"] }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod hall::rows as gate;

    fn main() {
      let d: gate::Seats<i32> = {"A": 3, "C": 4};
      println(d.keys(), d.values().sum(), hidden::sum(d.values()), gate::empty());
      {
        println(values(d), d.values(), hidden::values(d));
        use hall::rows::values;
      }
      {
        let t = gate::Ticket { id: 8 };
        let ids = gate::Seats::fromkeys("AB", t).values();
        println(sum(ids[0]), ids[1].sum(), gate::sum(t));
        let labels: [str] = keys(t);
        println(labels, t.keys(), gate::keys(t));
        use hall::rows::{keys, sum};
      }
      println(d.values(), keys(d));
    }
    "#,
  );
  both(
    root,
    ".",
    "[\"A\", \"C\"] 7 13 0\n[4] [4] [99]\n18 18 -1\n[\"8\"] [\"8\"] [\"hall\"]\n[3, 4] [\"A\", \"C\"]\n",
  );
}

#[test]
fn set_relations_obey_imports_and_receiver_visibility() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "playhouse"
    [dependencies]
    house = { path = "house" }
    "#,
  );
  write(root, "house/Goo.toml", "[package]\nname = \"house\"");
  write(
    root,
    "house/src/tickets.goo",
    r#"
    pub struct Pass { zone: i32 }
    impl Pass {
      pub fn issubset(self) -> i32 { self.zone }
      pub fn issuperset(self, extra: i32) -> i32 { self.zone + extra }
      fn isdisjoint(self) -> bool { false }
    }
    pub fn issubset(p: Pass) -> i32 { 100 + p.zone }
    pub fn isdisjoint(p: Pass) -> bool { true }
    pub fn allowed(s: set<str>, names: [str] = ["hall"]) -> bool {
      s.issuperset(names)
    }
    "#,
  );
  write(
    root,
    "src/local.goo",
    r#"
    fn issuperset(names: set<str>, key: str) -> str { key }
    fn isdisjoint(xs: set<i32>, ys: [i32]) -> i32 { 17 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod house::tickets as booth;
    use house::tickets::issubset;

    fn main() {
      let pass = booth::Pass { zone: 4 };
      println(pass.issubset(), issubset(pass), booth::issubset(pass));
      let route = {"hall", "cafe"};
      println(route.issuperset(["cafe"]), booth::allowed(route));
      {
        println(route.issuperset("library"), issuperset(pass, 2), pass.issuperset(1));
        use local::issuperset;
      }
      println(isdisjoint({3,}, [2]), local::isdisjoint({3,}, [2]));
      println(booth::isdisjoint(pass));
    }
    "#,
  );
  both(
    root,
    ".",
    "4 4 104\ntrue true\nlibrary 6 5\ntrue 17\ntrue\n",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use house::tickets::{Pass, isdisjoint};
    fn main() {
      let value = Pass { zone: 3 };
      println(isdisjoint(value));
    }
    "#,
  );
  fails(root, &["check", "."], "method `isdisjoint` is private");
}

#[test]
fn operator_context_survives_lexical_imports_overloads_and_sibling_methods() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"lineup\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod ballot as box;
    use results::sum;

    fn main() {
      let card = box::Card { value: 5 };
      println(card.sum(), sum(card), results::sum(set()));
      let extra = (box::draw(0) | {})[1];
      println(extra.sum(), sum((box::draw(0) | {})[1]));
      let left = {1,} | box::winners(0);
      println(left, left.sum());
      println(sum({ {1,} | box::winners(0) }));
      {
        let total = sum({
          let flag = true;
          if flag { {2,} | box::winners(0) } else { frozenset() }
        });
        println(total);
        println(({ {1,} | box::winners(0) }).sum(), sum({ {2,} | frozenset([3n]) }));
        use results::seed_sum as sum;
      }
      let bytes = ({ {1n: b"a"} | {2: bytearray(b"b")} }).join();
      println(bytes);
      use results::join;
    }
    "#,
  );
  write(
    root,
    "src/results.goo",
    r#"
    fn sum(x: set<int>) -> int { x.len().int() }
    fn seed_sum(x: frozenset<int>) -> int { x.len().int() * 10 }
    fn join(rows: dict<int, bytearray>) -> bytearray { rows[1] + rows[2] }
    "#,
  );
  write(
    root,
    "src/ballot.goo",
    r#"
    struct Card { value: i32 }
    impl Card {
      fn sum(self) -> i32 { self.value + 1 }
    }
    multi fn winners(id: i32) -> frozenset<int> { frozenset([7]) }
    multi fn winners(id: str) -> set<str> { {id,} }
    multi fn draw(id: i32) -> dict<int, Card> { {1: Card { value: 9 }} }
    multi fn draw(id: str) -> dict<str, [str]> { {id: []} }
    "#,
  );
  write(
    root,
    "src/other.goo",
    r#"
    fn sum(x: set<int>) -> i32 { -1 }
    fn join(x: str) -> str { x }
    struct Banner { sum: () => i32, join: () => str }
    impl Banner {
      fn set(self) -> i32 { 2 }
      fn frozenset(self) -> i32 { 3 }
    }
    struct Stage {}
    impl Stage {
      fn join(self) -> i32 { 2 }
    }
    "#,
  );
  both(
    root,
    ".",
    "6 6 0\n10 10\n{1, 7} 2\n2\n20\n20 20\nbytearray(b'ab')\n",
  );
}

#[test]
fn binary_operators_use_only_visible_functions_and_prefer_receiver_methods() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"frames\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod framing as wire;
    use framing::sum;

    fn main() {
      let view = wire::body(1);
      let token = wire::Token { value: 9 };
      println(token.sum(), sum(token), wire::sum(b"a" + view));
      println(sum({ b"!" + wire::body(1) }), (b"*" + view).sum());
      {
        println((loop { break 2 * b"+" + wire::body(1); }).sum());
        println(sum({ b"=" + wire::body(1) }));
        use labels::name as sum;
      }
      let sum = (line: bytearray) => line.hex();
      println((b"?" + view).sum(), sum(b"?" + view), sum(token));
    }
    "#,
  );
  write(
    root,
    "src/framing.goo",
    r#"
    struct Token { value: i32 }
    impl Token { fn sum(self) -> i32 { self.value + 10 } }
    fn sum(buf: bytearray) -> i32 { buf.len() }
    multi fn body(i: i32) -> memoryview { b".ok".memoryview()[i..] }
    multi fn body(flag: bool) -> bytearray { b"?" }
    "#,
  );
  write(
    root,
    "src/labels.goo",
    "fn name(buf: bytearray) -> str { buf.decode() }",
  );
  write(
    root,
    "src/other.goo",
    r#"
    fn sum(x: bytes) -> i32 { 0 }
    fn body(x: i32) -> i32 { 1 }
    struct Banner { sum: () => bool }
    impl Banner { fn bytearray(self) -> bool { false } }
    "#,
  );
  both(root, ".", "19 19 3\n3 3\n++ok\n=ok\n3f6f6b 3f6f6b 19\n");
}

#[test]
fn append_context_belongs_to_the_selected_method_or_lexical_function() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"trail\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod rules as custom;
    use rules::Trail;

    fn main() {
      let sample = Trail { start: 10 };
      println(append(sample, 2), sample.append(2), custom::append(sample, 2));
      println([].append(5).sum(), b"goo".append(100).decode());
      {
        let total = [].append(4);
        let text = with_byte(b"go", 3);
        println(total, append([1], 4), sample.append(4));
        println(text, b"hi".with_byte(2), with_byte(sample));
        use rules::{charge as append, repeat as with_byte};
      }
      println(append([], 4), with_byte(b"go", 0, 71).decode());
    }
    "#,
  );
  write(
    root,
    "src/rules.goo",
    r#"
    struct Trail { start: i32 }
    impl Trail {
      fn append(self, x: i32) -> i32 { self.start + x }
      fn with_byte(self) -> i32 { self.start + 1 }
    }
    fn append(t: Trail, x: i32) -> i32 { t.start - x }
    fn charge(xs: [int], x: int) -> int { xs.sum() + x + 100 }
    fn repeat(buf: bytearray, times: i32) -> str { (buf * times).decode() }
    "#,
  );
  write(
    root,
    "src/unrelated.goo",
    r#"
    fn append(xs: [i32], x: i32) -> i32 { -1 }
    fn with_byte(x: bytes, k: i32, y: i32) -> i32 { -1 }
    struct Other { append: () => str }
    impl Other { fn with_byte(self) -> str { "unused" } }
    "#,
  );
  both(
    root,
    ".",
    "12 12 8\n5 good\n104 105 14\ngogogo hihi 11\n[4] Go\n",
  );
}

#[test]
fn extend_resolves_user_methods_and_only_lexical_functions_before_the_prelude() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"sections\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod ticket as desk;
    use ticket::Pass;

    fn main() {
      let day = Pass { hours: 8 };
      println(day.extend(1), extend(day, 2), desk::extend(day, 1));
      println(extend([], range(3)), b"go".extend([111, 100]).decode());
      {
        println([].extend(2), extend([5], 3), day.extend(4));
        use deals::bundle as extend;
      }
      println([1].extend({3, 2}), extend(day, 5));
      let extend = (x: bytearray, n: i32) => (x * n).decode();
      println(b"go".extend(2), extend(b"!", 3), extend(day, 6));
    }
    "#,
  );
  write(
    root,
    "src/ticket.goo",
    r#"
    struct Pass { hours: i32 }
    impl Pass { fn extend(self, n: i32) -> i32 { n + self.hours } }
    fn extend(day: Pass, n: i32) -> i32 { day.hours + n + 1 }
    "#,
  );
  write(
    root,
    "src/deals.goo",
    r#"
    fn bundle(xs: [int], n: int) -> int { xs.sum() + n + 10 }
    "#,
  );
  write(
    root,
    "src/unrelated.goo",
    r#"
    fn extend(left: [i32], right: range) -> i32 { 0 }
    struct Hidden { extend: (i32) => str }
    struct Other {}
    impl Other { fn extend(self, text: str) -> str { text } }
    "#,
  );
  both(
    root,
    ".",
    "9 10 10\n[0, 1, 2] good\n12 18 12\n[1, 2, 3] 13\ngogo !!! 14\n",
  );
}

#[test]
fn checked_octets_respect_methods_and_imports_only_in_their_lexical_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"ink\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod ink as pen;
    use ink::Color;
    fn main() {
      let color = Color { level: 6 };
      println(color.bytes(), bytes(color), bytearray(color), pen::raw(color));
      println(b"a".append(ink::code(1)).decode());
      {
        let bytes = pen::price;
        use ink::tag as append;
        println([].bytes(), bytes([10]), bytes(color), [1].append(3n), color.append(2));
      }
      let order = {66n: 1, 65n: 2};
      println(order.bytes().decode(), bytearray(order).decode(), pen::report(order));
    }
    "#,
  );
  write(
    root,
    "src/ink.goo",
    r#"
    struct Color { level: i32 }
    impl Color {
      fn bytes(self) -> i32 { self.level }
      fn bytearray(self) -> str { "color" }
      fn append(self, amount: i32) -> i32 { self.level + amount }
    }
    fn raw(color: Color) -> i32 { color.level + 1 }
    fn price(parts: [int]) -> int { parts.sum() + 2 }
    fn tag(ids: [int], n: int) -> int { ids.sum() * 10n + n }
    multi fn code(token: i32) -> int { 98n }
    multi fn code(token: bool) -> str { "x" }
    fn report(order: dict<int, i32>) -> str { order.reversed().bytearray().decode() }
    "#,
  );
  write(
    root,
    "src/unrelated.goo",
    r#"
    fn append(xs: [i32], n: i32) -> i32 { n }
    struct Coupon { bytes: (str) => str }
    impl Coupon {
      fn bytearray(self) -> str { "coupon" }
      fn code(self) -> bool { true }
    }
    "#,
  );
  both(root, ".", "6 6 color 7\nab\n2 12 6 13 8\nBA BA AB\n");
}

#[test]
fn argument_context_preserves_lexical_imports_and_receiver_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'dispatch'");
  write(
    root,
    "src/main.goo",
    r#"
    use mod steps as stage;
    use choices::Ticket;
    use steps::apply as invoke;

    fn main() {
      let a = [].sum([1, 2]);
      use steps::joined_sum as sum;
      let b = Ticket::Blank.sum(4);
      let c = sum(Ticket::Blank, 5);
      let d = invoke(n => n + 1, 40);
      println(a, b, c, d);
      {
        let sum = (n: i32) => n + 100;
        println(6.sum(), sum(Ticket::Blank, 7));
      }
      println(stage::apply(n => n * 2, 21));
    }
    "#,
  );
  write(
    root,
    "src/steps.goo",
    r#"
    fn joined_sum<T>(left: [T], right: [T]) -> [T] { left + right }
    fn apply<T, U>(f: (T) => U, n: T) -> U { f(n) }
    "#,
  );
  write(
    root,
    "src/choices.goo",
    r#"
    enum Ticket<T> { Blank, Assigned(T) }
    impl<T> Ticket<T> {
      fn sum(self, n: T) -> T {
        match self { Ticket::Blank => n, Ticket::Assigned(x) => x, }
      }
    }
    "#,
  );
  write(
    root,
    "src/other.goo",
    r#"
    fn sum(items: [i32], other: [i32]) -> str { "wrong" }
    fn invoke(n: i32) -> i32 { 99 }
    struct Different {}
    impl Different {
      fn sum(self, ignored: bool) -> bool { false }
      fn invoke(self) -> bool { false }
    }
    "#,
  );
  both(root, ".", "[1, 2] 4 5 41\n106 7\n42\n");
}

#[test]
fn dependency_import_advice_preserves_a_qualified_call_beside_a_method() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "client"
    [dependencies]
    shop = { path = "library" }
  "#,
  );
  write(root, "library/Goo.toml", "[package]\nname = 'pricing'");
  write(
    root,
    "library/src/cards.goo",
    r#"
    pub struct Card { score: i32 }
    impl Card { pub fn sum(self) -> i32 { self.score } }
    pub fn sum(c: Card) -> i32 { c.score + 10 }
    pub fn scale(n: i32) -> i32 { n * 3 }
  "#,
  );
  write(root, "src/cards/lobby.goo", "fn extra() -> i32 { 2 }");
  let source = r#"
    use shop::{Card, sum};
    fn main() {
      let c = Card { score: 7 };
      println(c.sum(), sum(c), shop::cards::sum(c), cards::lobby::extra());
      println(4.scale());
    }
  "#;
  write(root, "src/main.goo", source);
  let import = "use mod shop::cards as shop_cards;";
  fails(
    root,
    &["check"],
    &format!("Add `{import}` and use `shop_cards::sum` here."),
  );
  let source = format!(
    "{import} {}",
    source.replace("shop::cards::sum", "shop_cards::sum")
  );
  write(root, "src/main.goo", &source);
  fails(root, &["check"], "Add `use shop::cards::scale;`");
  write(
    root,
    "src/main.goo",
    &format!("{source}\nuse shop::cards::scale;"),
  );
  both(root, ".", "7 7 17 2\n12\n");
}

#[test]
fn join_selects_the_receiver_then_lexical_helpers_then_the_builtin() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"station\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod signs as board;
    use signs::Gate;

    fn main() {
      let place = Gate { number: 7 };
      let route = {"bay": 1, "oak": 2};
      println("|".join(route), join("-", "AB"));
      {
        use signs::join;
        println(place.join([]), join(place, []), board::join(place, [2n]));
        println(".".join([3n]), join("+", [4n, 5]));
      }
      {
        let join = board::count;
        println("x".join([]), join("x", [4]), join(place, []));
      }
      let line: bytearray = b":".join([b"A", b"/b/".memoryview()[1..2]]);
      println(line.decode(), join("+", route));
    }
    "#,
  );
  write(
    root,
    "src/signs.goo",
    r#"
    struct Gate { number: i32 }

    impl Gate {
      fn join(self, extras: [str]) -> i32 { self.number + extras.len() }
    }

    multi fn join(gate: Gate, extras: [int]) -> i32 { gate.number + 10 }
    multi fn join(prefix: str, values: [int]) -> str { prefix + str(values.sum()) }
    fn count(prefix: str, values: [i32]) -> i32 { prefix.len() + values.len() }
    "#,
  );
  write(
    root,
    "src/noise.goo",
    r#"
    use signs::Gate;
    fn join(prefix: str, words: dict<str, i32>) -> str { "unused" }
    struct Ticket { join: (bytes) => str }
    impl Ticket {
      fn join(self, n: bool) -> str { "ticket" }
    }
    "#,
  );
  both(
    root,
    ".",
    "bay|oak A-B\n7 7 17\n.3 +9\n1 2 7\nA:b bay+oak\n",
  );
}

#[test]
fn binary_context_follows_methods_and_shadowing_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"passes\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod labels as desk;
    use labels::Ticket;

    fn main() {
      let t = Ticket { code: 23 };
      let first: bytearray = b"go".upper();
      println(first.decode(), b"go".split()[0].decode());
      {
        use labels::{upper, split};
        println(upper(t), t.upper(), desk::upper(t));
        println(upper(b"abc"), b"def".upper());
        let field: bytearray = b"abc".split()[0];
        println(field.decode(), split(b"def")[0].decode());
      }
      {
        let upper = (b: bytearray) => b.len();
        println(b" short ".strip().upper(), upper(t), t.upper());
      }
      let last: bytearray = upper(b"back");
      let key: bytearray = b"id=23".partition(b"=").0.upper();
      println(last.decode(), key.decode());
    }
    "#,
  );
  write(
    root,
    "src/labels.goo",
    r#"
    struct Ticket { code: i32 }
    impl Ticket {
      fn upper(self) -> i32 { self.code }
    }

    multi fn upper(t: Ticket) -> i32 { 100 + t.code }
    multi fn upper(tag: bytes) -> str { "label " + tag.decode() }
    fn split(tag: bytearray) -> [bytearray] { [tag + b"!"] }
    "#,
  );
  write(
    root,
    "src/noise.goo",
    r#"
    fn partition(a: bool) -> i32 { 0 }
    fn upper(v: bytearray) -> bool { false }
    struct Ticket { split: () => [bytes] }
    impl Ticket {
      fn upper(self, v: i32) -> i32 { 0 }
    }
    "#,
  );
  both(
    root,
    ".",
    "GO go\n23 23 123\nlabel abc label def\nabc! def!\n5 23 23\nBACK ID\n",
  );
}

#[test]
fn shared_parameter_types_respect_method_priority_and_lexical_aliases() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"counter\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod sales::prices as desk;
    use sales::prices::Order;

    fn main() {
      let cart = Order { quantity: 7 };
      println(cart.sum([], true), sum(cart, [8], "paid"));
      {
        use sales::prices::{sum, format as label};
        println(sum(cart, [], false), cart.sum([5], true), desk::sum(cart, [], "paid"));
        println(label("T", n => str(n + 1)), cart.label(n => str(n + 2)));
        println("paid".sum([]), sum("total", [2, 3]));
      }
      {
        let sum = (n: bool) => 0;
        println(cart.sum([], true), sum(cart, [2], "x"));
      }
      println([3, 7].sum());
    }
    "#,
  );
  write(
    root,
    "src/sales/prices.goo",
    r#"
    struct Order { quantity: int }
    impl Order {
      multi fn sum(self, extra: [int], flag: bool) -> int {
        extra.fold(self.quantity, (a, b) => a + b)
      }
      multi fn sum(self, extra: [int], label: str) -> int {
        extra.fold(self.quantity, (a, b) => a + b)
      }
    }

    multi fn sum(order: Order, extra: [int], label: str = "new") -> int { order.quantity + 10n }
    multi fn sum(label: str, extra: [int]) -> int { extra.fold(0n, (a, b) => a + b) }
    multi fn format(label: str, show: (int) => str) -> str { label + show(4n) }
    multi fn format(order: Order, show: (int) => str) -> str { show(order.quantity) }
    "#,
  );
  write(
    root,
    "src/other.goo",
    r#"
    use sales::prices::Order;
    fn sum(x: Order, rows: [str], key: str) -> int { 98n }
    fn label(o: Order, f: (str) => str) -> str { "unused" }
    struct Item { sum: ([str]) => str }
    impl Item {
      fn label(self, n: bool) -> str { "unused" }
    }
    "#,
  );
  both(root, ".", "7 15\n7 12 17\nT5 9\n0 5\n7 9\n10\n");
}

#[test]
fn reexported_types_own_members_and_patterns_ahead_of_files() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'paths'");
  write(
    root,
    "src/source.goo",
    r#"
    pub enum Mode { Fresh, More(i32) }
    pub struct Meter { n: i32 }
    impl Meter {
      pub fn new(x: i32) -> Self { Self { n: x + 1 } }
    }
    pub type Alias = Meter;
    pub fn fee() -> i32 { 2 }
    "#,
  );
  write(
    root,
    "src/second.goo",
    "pub use source::{Mode, Meter, Alias, fee};",
  );
  write(
    root,
    "src/api.goo",
    r#"
    pub use second::{Mode as State, Meter as Row, Alias as Entry, fee as Calc};
    "#,
  );
  write(
    root,
    "src/api/State.goo",
    "fn Fresh() -> i32 { 14 }\nfn More() -> i32 { 15 }",
  );
  write(root, "src/api/Row.goo", "fn new(x: i32) -> i32 { 16 }");
  write(root, "src/api/Entry.goo", "fn new(x: i32) -> i32 { 17 }");
  write(root, "src/api/Calc.goo", "fn new(x: i32) -> i32 { 18 }");
  write(
    root,
    "src/main.goo",
    r#"
    fn take(x: api::State) -> i32 {
      match x {
        api::State::Fresh => 0,
        api::State::More(n) => n,
      }
    }
    fn main() {
      println(api::Row::new(1).n, api::Entry::new(2).n);
      println(take(api::State::Fresh), take(api::State::More(5)));
      println(package::api::Row::new(1), package::api::Entry::new(2), package::api::State::Fresh());
      println(api::Calc::new(0), api::Calc());
    }
    "#,
  );
  both(root, ".", "2 3\n0 5\n16 17 14\n18 2\n");
}

#[test]
fn literal_selection_preserves_method_priority_and_lexical_callbacks() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "market"

    [dependencies]
    counter = { path = "counter" }
    "#,
  );
  write(root, "counter/Goo.toml", "[package]\nname = \"counter\"");
  write(
    root,
    "counter/src/model.goo",
    r#"
    pub struct Row { n: i32 }
    impl Row { pub fn sum(self) -> i32 { self.n } }
    "#,
  );
  write(
    root,
    "counter/src/fees.goo",
    r#"
    pub use model::Row;
    pub multi fn sum(row: Row) -> i32 { row.n + 10 }
    pub multi fn sum(n: i32) -> i32 { n * 2 }
    "#,
  );
  write(
    root,
    "src/hidden.goo",
    r#"
    use counter::fees::Row;
    fn sum(row: Row) -> i32 { 90 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use counter::fees::Row;

    fn main() {
      let row = Row { n: 3 };
      {
        use counter::fees::sum;
        let saved: (Row) => i32 = [sum][0];
        println(sum(row), row.sum(), saved(row), [row].map([sum][0]));
      };
      {
        use counter::fees::sum as price;
        println(sum(row), row.sum(), price(row), row.price(), [row].map({"one": price}["one"]));
      };
      let sum = (r: Row) => r.n + 20;
      println(sum(row), row.sum(), [row].map((sum, true).0));
    }
    "#,
  );
  both(root, ".", "3 3 13 [13]\n3 3 13 13 [13]\n3 3 [23]\n");
}

#[test]
fn dictionary_lookup_callbacks_respect_defining_modules_and_receiver_methods() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "tickets"

    [dependencies]
    booth = { path = "booth" }
    "#,
  );
  write(root, "booth/Goo.toml", "[package]\nname = \"booth\"");
  write(
    root,
    "booth/src/prices.goo",
    r#"
    pub struct Seat { number: i32 }
    impl Seat {
      pub fn get(self, more: i32) -> i32 { self.number + more }
      pub fn sum(self) -> i32 { self.number }
    }
    pub multi fn sum(s: Seat) -> i32 { s.number + 100 }
    pub multi fn sum(name: str) -> i32 { name.len() }
    pub type Tickets<V> = dict<str, V>;
    "#,
  );
  write(
    root,
    "booth/src/api.goo",
    r#"
    pub use prices::{Seat, Tickets, sum};
    pub fn receipt(s: Seat, f: (Seat) => i32 = Tickets::fromkeys("A", sum)["A"]) -> i32 {
      f(s)
    }
    "#,
  );
  write(
    root,
    "src/other.goo",
    r#"
    use mod booth::api;
    fn sum(s: api::Seat) -> i32 { 500 }
    fn get(k: bool) -> i32 { 501 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use booth::api::{Seat, Tickets, receipt};

    fn main() {
      let seat = Seat { number: 3 };
      {
        use booth::api::sum;
        let f: (Seat) => i32 = Tickets::fromkeys("A", sum)["A"];
        println(sum(seat), seat.sum(), f(seat), receipt(seat));
        println([seat].map(Tickets::fromkeys([], sum).get("A", sum)));
      };
      {
        use booth::api::sum as price;
        println([seat].map(get(dict(), "A", price)), seat.price());
      };
      let get = (d: dict<str, bytes>, k: str) => d[k].upper();
      println(get(seat, 1), seat.get(2), {"k": b"go"}.get("k").decode());
      let sum = (s: Seat) => s.number + 200;
      println(sum(seat), [seat].map(dict([("A", sum)])["A"]), receipt(seat));
    }
    "#,
  );
  both(
    root,
    ".",
    "3 3 103 103\n[103]\n[103] 103\n4 5 GO\n3 [203] 103\n",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use booth::api::Seat;
    fn main() {
      let seat = Seat { number: 4 };
      { use booth::api::sum; println(sum(seat)); };
      let f: (Seat) => i32 = dict::fromkeys("A", sum)["A"];
    }
    "#,
  );
  fails(
    root,
    &["check", "."],
    "cannot use `sum` as (booth::Seat) => i32",
  );
  fails(root, &["check", "."], "import of `sum` is out of scope");
}

#[test]
fn ascii_obeys_file_scope_and_receiver_priority_while_fields_stay_intrinsic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"notes_app\"");
  write(
    root,
    "src/notes.goo",
    r#"
    fn ascii(s: str) -> str { "sibling" }
    fn label(s: str) -> str { "alias" }

    struct Card { text: str }
    impl Card {
      fn ascii(self) -> str { self.text }
    }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use notes::Card;
    const HEAD: str = ascii(TITLE);

    fn main() {
      let card = Card { text: TITLE };
      println(HEAD, "雪".ascii(), ascii(card), card.ascii());
      {
        println(ascii(TITLE), TITLE.ascii(), f"{TITLE!a}");
        use notes::label as ascii;
      }
      println(notes::ascii(TITLE), f"{card!a}", ascii(TITLE));
    }

    const TITLE: str = "café";
    "#,
  );
  both(
    root,
    ".",
    r#""caf\xe9" "\u96ea" café café
alias alias "caf\xe9"
sibling Card { text: "caf\xe9" } "caf\xe9"
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"const H: str = "x".ascii(); use notes::ascii;"#,
  );
  fails(
    root,
    &["check", "."],
    "expected a scalar constant expression",
  );
}

#[test]
fn interpolation_labels_keep_file_paths_and_receiver_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"fares\"");
  write(
    root,
    "src/station.goo",
    r#"
    struct Row { fare: i32 }

    impl Row {
      fn sum(self) -> i32 { self.fare }
    }

    fn sum(row: Row) -> i32 { 10 + row.fare }
    fn count(items: [i32]) -> i32 { items.len() }
    fn report(row: Row) -> str { f"{row.fare=}" }

    const CITY: str = "東京";
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    const HEAD: str = f"{station::CITY=!a}";

    fn main() {
      let row = Row { fare: 4 };
      println(HEAD);
      println(f"{row.sum()=} {sum(row)=} {station::sum(row)=}");
      println(f"{[1, 2].sum()=} {station::report(row)=}");
      {
        println(f"{[1, 2].sum()=} {sum(row)=}");
        use station::count as sum;
      }
    }

    use station::Row;
    "#,
  );
  both(
    root,
    ".",
    r#"station::CITY="\u6771\u4eac"
row.sum()=4 sum(row)=4 station::sum(row)=14
[1, 2].sum()=3 station::report(row)="row.fare=4"
[1, 2].sum()=2 sum(row)=4
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"fn main() { let row = station::Row { fare: 4 }; println(f"{row.report()=}"); }"#,
  );
  fails(root, &["check", "."], "no method or function in scope");
}

#[test]
fn inclusive_slice_endpoints_use_the_receivers_and_local_imports_in_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"windows\"");
  write(
    root,
    "src/zone.goo",
    r#"
    struct Window { begin: i32, end: i32 }
    impl Window {
      fn last(self) -> i32 { self.end }
    }
    fn last(w: Window) -> i32 { w.end + 1 }
    fn start(w: Window) -> i32 { w.begin }
    fn hidden() -> i32 { 1 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let w = Window { begin: 1, end: 2 };
      let mut xs = [10, 20, 30, 40];
      println(xs[..=last(w)], xs[..=w.last()], xs[..=zone::last(w)]);
      {
        xs[w.first()..=w.last()] = b"OK".map(n => n);
        use zone::start as first;
      }
      println(xs);
    }
    use zone::{Window, last};
    "#,
  );
  both(
    root,
    ".",
    "[10, 20, 30] [10, 20, 30] [10, 20, 30, 40]\n[10, 79, 75, 40]\n",
  );
  write(
    root,
    "src/main.goo",
    "fn main() { let xs = [1, 2]; println(xs[..=hidden()]); }",
  );
  fails(root, &["check", "."], "unknown function `hidden`");
}

#[test]
fn prelude_callbacks_respect_file_imports_block_aliases_and_shadowing() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"rates\"");
  write(
    root,
    "src/prices.goo",
    r#"
    multi fn len(s: str) -> i32 { 8 }
    multi fn len(b: bool) -> i32 { 9 }
    struct Row { amount: i32 }
    impl Row { fn sum(self) -> i32 { self.amount } }
    fn quote(row: Row) -> i32 { row.amount + 100 }
    "#,
  );
  write(
    root,
    "src/other.goo",
    "use prices::len; fn sum(x: str) -> i32 { len(x) }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod prices as rates;
    fn main() {
      let words = ["一", "two"];
      let size: (str) => i32 = len;
      println(words.map(len), words.map(rates::len));
      {
        use prices::{len, quote as sum};
        let row = rates::Row { amount: 6 };
        println(sum(row), row.sum(), [row].map(sum), [row].map(rates::Row::sum));
        let labels = () => words.map(len);
        let len = (s: str) => 42;
        println(labels(), words.map(len), words.map(size));
      };
      println(words.map(len), [[3, 4], [5]].map(sum));
    }
    "#,
  );
  both(
    root,
    ".",
    "[1, 3] [8, 8]\n6 6 [106] [6]\n[8, 8] [42, 42] [1, 3]\n[1, 3] [7, 5]\n",
  );
  write(
    root,
    "src/main.goo",
    r#"use prices::len; fn main() { let n = [b"go"].map(len); }"#,
  );
  fails(
    root,
    &["check", "."],
    "no matching reference to `len` for (bytes) => _",
  );
}

#[test]
fn qualified_callbacks_follow_module_aliases_and_block_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"scanner\"");
  write(
    root,
    "src/ledger.goo",
    r#"
    type Packet = bytes;
    type Labels<V> = dict<str, V>;
    fn fromhex(text: str) -> bytes { text.encode() }
    fn twice<T>(value: T) -> [T] { [value, value] }
    struct Ticket { number: i32 }
    impl Ticket {
      fn fromhex(text: str) -> Self { Self { number: text.len() } }
      fn list(self) -> i32 { self.number }
    }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod ledger as formats;
    use ledger::{Packet as Tag, Ticket};
    fn main() {
      let tags = ["41", "42"];
      println(tags.map(formats::Packet::fromhex), tags.map(Tag::fromhex));
      let rows = tags.map(Ticket::fromhex);
      {
        use ledger::{Labels as Table, fromhex, twice};
        let list = twice::<str>;
        let make: (str, int) => Table<int> = Table::<int>::fromkeys;
        println(make("aba", 4), tags.map(fromhex), tags.map(list));
        println(rows[0].list(), list(rows[0]), rows.map(Ticket::list));
      };
      println(tags.map(list::<str>), tags.map(bytes::fromhex));
    }
    "#,
  );
  both(
    root,
    ".",
    concat!(
      "[b'A', b'B'] [b'A', b'B']\n",
      "{\"a\": 4, \"b\": 4} [b'41', b'42'] [[\"41\", \"41\"], [\"42\", \"42\"]]\n",
      "2 2 [2, 2]\n",
      "[[\"4\", \"1\"], [\"4\", \"2\"]] [b'A', b'B']\n",
    ),
  );
  for (path, suggestion) in [
    ("Packet::fromhex", "use ledger::Packet;"),
    ("fromhex", "use ledger::fromhex;"),
  ] {
    let src = format!("fn main() {{ let read: (str) => bytes = {path}; }}");
    write(root, "src/main.goo", &src);
    fails(root, &["check", "."], suggestion);
  }
}

#[test]
fn ranges_take_both_bounds_and_free_calls_from_lexical_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'hours'");
  write(
    root,
    "src/desk.goo",
    r#"
    const OPEN: i32 = 9;
    fn last() -> i32 { 16 }
    fn sum(hours: range) -> i32 { hours.len() }
    fn hidden() -> i32 { 18 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use mod desk as shop;
    fn main() {
      let hours = shop::OPEN..=last();
      println(hours.sum(), sum(hours), 17 in hours);
      {
        use desk::sum;
        println((9..17).sum(), sum(9..17), [hours].map(sum));
      };
      println((9..17).sum());
    }
    use desk::last;
    "#,
  );
  both(root, ".", "100 100 false\n8 8 [8]\n100\n");
  for expr in ["hidden()..20", "9..=hidden()"] {
    write(
      root,
      "src/main.goo",
      &format!("fn main() {{ let r = {expr}; }}"),
    );
    fails(root, &["check", "."], "use desk::hidden;");
  }
}

#[test]
fn tuple_queries_and_callbacks_observe_import_scope_and_method_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'judging'");
  write(
    root,
    "src/marks.goo",
    r#"
    type Pair = (i32, i32);
    fn sum(pair: Pair) -> i32 { pair[0] * pair[1] }
    fn higher(pair: Pair) -> i32 { max(pair.0, pair.1) }
    struct Judge { value: i32 }
    impl Judge { fn sum(self) -> i32 { self.value + 10 } }
    fn judge(value: i32) -> Judge { Judge { value } }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let pair: Pair = (3, 5);
      let judges = (judge(3), judge(5));
      println(pair.sum(), sum(pair), [pair].map(sum));
      {
        use marks::sum;
        println(pair.sum(), sum(pair), [pair].map(sum));
        println(judges[0].sum(), sum(judges[1]), judges.map(marks::Judge::sum));
      };
      println(pair.sum(), marks::higher(pair));
    }
    use marks::{Pair, judge};
    "#,
  );
  both(root, ".", "8 8 [8]\n15 15 [15]\n13 15 [13, 15]\n8 5\n");
  for expr in ["higher((1,2))", "(1,2).higher()", "[(1,2)].map(higher)"] {
    write(
      root,
      "src/main.goo",
      &format!("fn main() {{ let n = {expr}; }}"),
    );
    fails(root, &["check", "."], "use marks::higher;");
  }
}

#[test]
fn format_calls_use_the_declaring_file_and_preserve_explicit_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"labels\"");
  write(
    root,
    "src/style.goo",
    r##"
    const HEX: str = "#06x";
    const WIDTH: str = "04d";
    fn format(n: i32, tag: str) -> str { tag + str(n) }
    struct Pass { seat: i32 }
    impl Pass {
      fn format(self, tag: str) -> str { tag + f"{self.seat:02d}" }
    }
    "##,
  );
  write(
    root,
    "src/codes.goo",
    r#"
    use style::WIDTH as SPEC;
    fn badge(n: i32, title: str = 9.format(SPEC)) -> str {
      title + "/" + n.format(SPEC)
    }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    const TAG: str = format(11, SPEC);
    const NEXT: str = 12.format(package::style::HEX);
    fn main() {
      let pass = style::Pass { seat: 4 };
      println(TAG, NEXT, format(3, names::WIDTH), codes::badge(7));
      println(format(pass, "A"), pass.format("B"), [2, 7].map(format));
      {
        let mark = "X";
        println(8.format(mark), format(7, mark), format(pass, mark), f"{7:03d}");
        use style::format;
      }
      {
        println(format(5, SPEC));
        use style::WIDTH as SPEC;
      }
      println(9.format(SPEC), style::format(2, "C"));
    }
    use style::HEX as SPEC;
    use mod style as names;
    "#,
  );
  both(
    root,
    ".",
    r#"0x000b 0x000c 0003 0009/0007
A04 B04 ["2", "7"]
X8 X7 X04 007
0005
0x0009 C2
"#,
  );
  for source in [
    "const BAD: str = format(1, WIDTH);",
    "fn main() { 3.format(WIDTH); }",
  ] {
    write(root, "src/main.goo", source);
    fails(root, &["check", "."], "unknown constant `WIDTH`");
    fails(root, &["check", "."], "use style::WIDTH;");
  }
  write(
    root,
    "src/main.goo",
    r#"const BAD: str = format(1, "tag"); use style::format;"#,
  );
  fails(
    root,
    &["check", "."],
    "expected a scalar constant expression",
  );
}

#[test]
fn sequence_insert_obeys_lexical_scope_while_methods_keep_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"labels\"");
  write(
    root,
    "src/main.goo",
    r#"
    use mod tags as labels;
    use tags::Tag;

    fn main() {
      let tag = Tag { code: 7 };
      println(tag.insert(2), insert(tag, 1), labels::insert(tag, 3));
      println(b"ac".insert(-1, 98).decode(), insert([], 1, 7n));
      {
        use local::stamp as insert;
        println(b"cat".insert(3, 5), insert(b"go", 2, 6), tag.insert(4));
      }
      let dict = {"a": 1};
      println(dict.insert("a", 3), insert(dict, "b", 2));
      let insert = (xs: [int], at: int, n: int) => xs.sum() + at + n;
      println([].insert(5n, 3), insert([1], 2, 3n), insert(tag, 9));
    }
    "#,
  );
  write(
    root,
    "src/tags.goo",
    r#"
    struct Tag { code: i32 }
    impl Tag { fn insert(self, n: i32) -> i32 { self.code + n } }
    fn insert(tag: Tag, n: i32) -> i32 { tag.code * n }
    "#,
  );
  write(
    root,
    "src/local.goo",
    r#"
    fn stamp(xs: bytes, i: i32, n: i32) -> i32 { xs.len() + i + n }
    "#,
  );
  write(
    root,
    "src/unrelated.goo",
    r#"
    fn insert(xs: [i32], i: i32, n: i32) -> str { "hidden" }
    struct Envelope { insert: (i32, i32) => str }
    struct Other {}
    impl Other { fn insert(self, text: str) -> str { text } }
    "#,
  );
  both(
    root,
    ".",
    "9 8 21\nabc [7]\n11 10 11\n{\"a\": 3} {\"a\": 1, \"b\": 2}\n8 6 16\n",
  );
}

#[test]
fn joined_tuple_fields_keep_method_priority_and_lexical_functions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"cards\"");
  write(
    root,
    "src/main.goo",
    r#"
    use cards::{Card, collect};
    use cards::sum;
    fn main() {
      let pair = collect(4);
      let row: (str, Card, [int], i32) = ("south",) + pair + ([], 11);
      let items: [int] = row.2;
      println(row.0, row.1.sum(), sum(row.1), cards::sum(row.1));
      let values = (3,) + (7,);
      println(values.total(), total(values));
      {
        use local::score as sum;
        println(values.sum(), sum(values), row.1.sum(), sum(row.1));
      }
      println(items, row.3);
    }
    fn total(values: (i32, i32)) -> i32 { values.0 + values.1 }
    "#,
  );
  write(
    root,
    "src/cards.goo",
    r#"
    struct Card { n: i32 }
    impl Card { fn sum(self) -> i32 { self.n + 1 } }
    fn sum(card: Card) -> i32 { card.n * 2 }
    fn collect(n: i32) -> (Card,) { (Card { n },) }
    "#,
  );
  write(
    root,
    "src/local.goo",
    r#"
    fn score(pair: (i32, i32)) -> i32 { pair.1 - pair.0 }
    "#,
  );
  write(
    root,
    "src/unrelated.goo",
    r#"
    fn total(pair: (i32, i32)) -> str { "hidden" }
    struct Unused { sum: () => int }
    impl Unused { fn total(self) -> bool { false } }
    "#,
  );
  both(root, ".", "south 5 5 8\n10 10\n4 4 5 5\n[] 11\n");
}

#[test]
fn keyed_updates_respect_receiver_methods_and_lexical_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"scores\"");
  write(
    root,
    "src/main.goo",
    r#"
    use values::Card;
    use mod values as ops;

    fn main() {
      let card = Card { code: 7 };
      let d = dict().insert("n", card);
      println(d["n"].add(2), add(card, 3), ops::add(card, 4));
      println(insert({}, "x", 2), set().add(4), remove(frozenset(), "x"));
      {
        use local::{edit as insert, erase as remove, plus as add};
        println({}.insert(2, 5), insert({}, 3, 4), add(5, 3));
        println(card.insert(2, 1), remove(card, 3), remove("a", "b"));
      }
      let add = (x: i32, y: i32) => x * y;
      println(card.add(1), 5.add(3));
      println(dict().insert("x", 7).remove("x"));
    }
    "#,
  );
  write(
    root,
    "src/values.goo",
    r#"
    struct Card { code: i32 }
    impl Card {
      fn add(self, n: i32) -> i32 { self.code + n }
      fn insert(self, a: i32, b: i32) -> i32 { self.code + a + b }
      fn remove(self, n: i32) -> i32 { self.code - n }
    }
    fn add(card: Card, n: i32) -> i32 { card.code * n }
    "#,
  );
  write(
    root,
    "src/local.goo",
    r#"
    fn edit(u: (), i: i32, v: i32) -> i32 { i * v }
    fn erase(s: str, t: str) -> str { s + t }
    fn plus(x: i32, y: i32) -> i32 { x + y }
    "#,
  );
  write(
    root,
    "src/spare.goo",
    r#"
    fn insert(x: (), a: i32, b: i32) -> str { "hidden" }
    fn remove(x: (), a: str) -> str { "hidden" }
    fn add(n: i32, v: i32) -> str { "hidden" }
    struct Other { insert: (i32, i32) => int, add: (i32) => int, remove: (int) => bool }
    impl Other {
      fn insert(self, a: int, b: int) -> str { "unused" }
      fn add(self) -> bool { true }
      fn remove(self, k: i32) -> int { int(k) }
      fn keep(self) -> int { 0n }
      fn choose(self) -> str { "" }
      fn dict(self) -> str { "" }
      fn set(self) -> str { "" }
      fn frozenset(self) -> str { "" }
    }
    "#,
  );
  both(
    root,
    ".",
    "9 10 28\n{\"x\": 2} {4,} frozenset()\n10 12 8\n10 4 ab\n8 15\n{}\n",
  );
}

#[test]
fn removal_obeys_lexical_scope_and_method_priority_in_a_package() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"orders\"");
  write(
    root,
    "src/main.goo",
    r#"
    use warehouse::Crate;
    use mod warehouse as stock;

    fn main() {
      let parcel = Crate { count: 5 };
      println(parcel.remove(2), remove(parcel, 3), stock::remove(parcel, 4));
      println([2, 1, 2].remove(2), remove(b"reed", 101).decode());
      {
        use local::deduct as remove;
        println([4, 7].remove(2), remove([1, 2, 3], 3), parcel.remove(1));
      }
      let remove = (a: [i32], b: i32) => a.len() + b;
      println([3].remove(7), remove(parcel, 4), stock::remove(parcel, 2));
    }
    "#,
  );
  write(
    root,
    "src/warehouse.goo",
    r#"
    struct Crate { count: i32 }

    impl Crate {
      fn remove(self, n: i32) -> i32 { self.count - n }
    }

    fn remove(c: Crate, n: i32) -> i32 { c.count * n }
    "#,
  );
  write(
    root,
    "src/local.goo",
    r#"
    fn deduct(xs: [i32], n: i32) -> i32 { xs.len() * n }
    "#,
  );
  write(
    root,
    "src/spare.goo",
    r#"
    fn remove(xs: [i32], n: i32) -> str { "invisible" }
    struct Other { remove: (str) => int }
    impl Other {
      fn remove(self, n: int) -> int { n }
      fn bytearray(self) -> int { 7n }
      fn reversed(self) -> bool { false }
    }
    "#,
  );
  both(root, ".", "3 2 20\n[1, 2] red\n4 9 4\n8 1 10\n");
}

#[test]
fn tuple_repeat_resolves_count_names_in_lexical_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"beats\"");
  write(root, "src/meter.goo", "pub const COPIES: int = 1n + 1;");
  write(root, "src/pattern.goo", "pub use meter::COPIES as TIMES;");
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let COPIES = 4;
      let rows: [[int]] = list(([],) * package::meter::COPIES);
      println(rows, COPIES * (3 + 1));
      println(("hit",) * COUNT, pattern::TIMES * (1,));
      {
        println(BARS * (true,));
        use meter::COPIES as BARS;
      }
    }
    use pattern::TIMES as COUNT;
    "#,
  );
  both(
    root,
    ".",
    "[[], []] 16\n(\"hit\", \"hit\") (1, 1)\n(true, true)\n",
  );

  write(root, "src/main.goo", "fn main() { let r = (1,) * COPIES; }");
  fails(root, &["check", "."], "unknown name `COPIES`");
  fails(root, &["check", "."], "use meter::COPIES;");
  write(
    root,
    "src/main.goo",
    r#"
    use meter::COPIES;
    fn main() {
      let COPIES = 2;
      let r = (1,) * COPIES;
    }
    "#,
  );
  fails(root, &["check", "."], "integer literal or a named constant");
}

#[test]
fn tuple_rest_bindings_preserve_module_scope_and_uniform_calls() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'rounds'");
  write(
    root,
    "src/scoring.goo",
    r#"
    fn card() -> (str, i32, i32, bool) { ("Ada", 3, 7, true) }
    fn total(pair: (i32, i32)) -> i32 { pair.sum() }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    fn main() {
      let (name, ..marks, active) = scoring::card();
      {
        println(name, marks.points(), points(marks), active);
        use scoring::total as points;
      }
      println(scoring::total(marks));
    }
    "#,
  );
  both(root, ".", "Ada 10 10 true\n10\n");
  write(
    root,
    "src/main.goo",
    "fn main() { let (_, ..marks, _) = scoring::card(); println(marks.total()); }",
  );
  fails(root, &["check", "."], "no method or function in scope");
  fails(root, &["check", "."], "use scoring::total;");
}

#[test]
fn reduce_uses_visible_callbacks_and_scopes_imports_to_their_block() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'scores'");
  write(
    root,
    "src/ops.goo",
    r#"
    fn reduce(xs: [i32], offset: i32 = 0) -> i32 { xs.sum() + offset }
    fn subtract(a: i32, b: i32) -> i32 { a - b }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use ops::subtract as minus;
    fn main() {
      let marks = [8, 3];
      println(marks.reduce(minus), reduce(marks, ops::subtract));
      {
        println(marks.reduce(offset: 4), reduce(marks));
        use ops::reduce;
      }
      let f: ([i32], (i32, i32) => i32) => Option<i32> = reduce;
      println(f(marks, max), ops::reduce(marks, 2));
    }
    "#,
  );
  both(
    root,
    ".",
    "Option::Some(5) Option::Some(5)\n15 11\nOption::Some(8) 13\n",
  );
  write(
    root,
    "src/main.goo",
    "fn main() { println([8, 3].reduce(subtract)); }",
  );
  fails(root, &["check", "."], "unknown name `subtract`");
  fails(root, &["check", "."], "use ops::subtract;");
  write(
    root,
    "src/main.goo",
    "use ops::reduce; fn main() { println([8, 3].reduce(ops::subtract)); }",
  );
  fails(
    root,
    &["check", "."],
    "expected i32, found (i32, i32) => i32",
  );
}

#[test]
fn scan_keeps_callbacks_lexical_and_respects_block_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'register'");
  write(
    root,
    "src/ops.goo",
    r#"
    fn scan(xs: [i32], fee: i32 = 0) -> i32 { xs.sum() + fee }
    fn subtract(a: i32, b: i32) -> i32 { a - b }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use ops::subtract as minus;
    fn main() {
      let amounts = [8, 3];
      println(amounts.scan(20, minus), scan(amounts, 20, ops::subtract));
      {
        println(amounts.scan(fee: 4), scan(amounts));
        use ops::scan;
      }
      println(amounts.scan(10, max), ops::scan(amounts, 2));
    }
    "#,
  );
  both(
    root,
    ".",
    "[20, 12, 9] [20, 12, 9]\n15 11\n[10, 10, 10] 13\n",
  );
  write(
    root,
    "src/main.goo",
    "fn main() { println([8, 3].scan(20, subtract)); }",
  );
  fails(root, &["check", "."], "unknown name `subtract`");
  fails(root, &["check", "."], "use ops::subtract;");
  write(
    root,
    "src/main.goo",
    "use ops::scan; fn main() { println([8, 3].scan(10, max)); }",
  );
  fails(root, &["check", "."], "expected 1 to 2 arguments, found 3");
}

#[test]
fn predicate_windows_use_only_visible_callbacks_and_keep_imports_local() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'station'");
  write(
    root,
    "src/ops.goo",
    r#"
    fn take_while(xs: [i32], offset: i32 = 0) -> i32 { xs.sum() + offset }
    fn drop_while(xs: [i32]) -> i32 { xs.len() }
    fn large(n: i32) -> bool { n > 5 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use ops::large as above;
    fn main() {
      let rows = [8, 3, 7];
      println(rows.take_while(above), drop_while(rows, ops::large));
      {
        println(rows.take_while(offset: 2), drop_while(rows));
        use ops::{take_while, drop_while};
      }
      println(rows.drop_while(above), ops::take_while(rows));
    }
    "#,
  );
  both(root, ".", "[8] [3, 7]\n20 3\n[3, 7] 18\n");
  write(
    root,
    "src/main.goo",
    "fn main() { println([8, 3].drop_while(large)); }",
  );
  fails(root, &["check", "."], "unknown name `large`");
  fails(root, &["check", "."], "use ops::large;");
  write(
    root,
    "src/main.goo",
    "use ops::drop_while; fn main() { println([8, 3].drop_while(bool)); }",
  );
  fails(root, &["check", "."], "expected 1 argument, found 2");
}

#[test]
fn spreading_a_receiver_preserves_lexical_scope_and_qualified_lookup() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'points'");
  write(
    root,
    "src/ops.goo",
    r#"
    struct Point { n: i32 }
    impl Point { fn sum(self, b: i32) -> i32 { self.n + b } }
    fn sum(p: Point, b: i32) -> i32 { -1 }
    fn pair(n: i32) -> (Point, i32) { (Point { n }, 2) }
    fn hidden(p: Point, b: i32) -> i32 { 99 }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use ops::sum as same;
    fn main() {
      let args = ops::pair(3);
      let part = (args.1,);
      println(sum(...args), args.0.sum(...part), ops::sum(...args), same(...args));
      {
        println(local(...args), args.0.local(...part));
        use ops::hidden as local;
      }
    }
    "#,
  );
  both(root, ".", "5 5 -1 -1\n99 99\n");
  write(
    root,
    "src/main.goo",
    "fn main() { hidden(...ops::pair(3)); }",
  );
  fails(root, &["check", "."], "unknown function `hidden`");
  write(
    root,
    "src/main.goo",
    "fn main() { let t=(3,); ops::pair(3).0.hidden(...t); }",
  );
  fails(root, &["check", "."], "no method or function in scope");
}

#[test]
fn pairwise_uses_the_prelude_until_a_local_import_is_visible() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'trail'");
  write(
    root,
    "src/ops.goo",
    r#"
    fn pairwise(xs: [i32], offset: i32 = 1) -> i32 { xs.sum() + offset }
    fn series() -> [i32] { [3, 7, 2] }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use ops::pairwise as summarize;
    fn main() {
      let xs = ops::series();
      println(pairwise(xs), xs.summarize());
      {
        println(xs.pairwise(), pairwise(xs, offset: 3));
        use ops::pairwise;
      }
      println(xs.pairwise());
    }
    "#,
  );
  both(root, ".", "[(3, 7), (7, 2)] 13\n13 15\n[(3, 7), (7, 2)]\n");
  write(root, "src/main.goo", "fn main() { pairwise(series()); }");
  fails(root, &["check", "."], "unknown function `series`");
  write(
    root,
    "src/main.goo",
    "use ops::pairwise; fn main() { [1].pairwise(true); }",
  );
  fails(root, &["check", "."], "expected i32, found bool");
}
#[test]
fn local_reductions_have_their_own_scope_for_tuple_rows() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'visits'");
  write(
    root,
    "src/tools.goo",
    r#"
    fn any(xs: [Point]) -> str { "local any" }
    fn all(xs: [Point]) -> str { "local all" }
    type Point = (i32, i32);
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tools::Point;
    fn main() {
      let xs: [Point] = [(0, 0)];
      println(any(xs), xs.all());
      {
        use tools::{any, all};
        println(xs.any(), all(xs));
      }
      println(xs.any(), xs.all());
    }
    "#,
  );
  both(root, ".", "true true\nlocal any local all\ntrue true\n");
}

#[test]
fn a_local_unzip_import_ends_at_the_block_boundary() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'columns'");
  write(
    root,
    "src/tools.goo",
    r#"
    type Pair = (i32, i32);
    fn unzip(xs: [Pair]) -> i32 { xs.len() }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tools::{Pair, unzip as count};
    fn main() {
      let rows: [Pair] = [(1, 2)];
      println(rows.unzip(), rows.count());
      {
        println(unzip(rows), rows.unzip());
        use tools::unzip;
      }
      println(unzip(rows), tools::unzip(rows));
    }
    "#,
  );
  both(root, ".", "([1], [2]) 1\n1 1\n([1], [2]) 1\n");
}

#[test]
fn a_same_package_flatten_requires_a_path_or_an_import() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'batches'");
  write(
    root,
    "src/tools.goo",
    r#"
    multi fn flatten(xs: [[i32]]) -> i32 { xs.len() }
    multi fn flatten(xs: [str]) -> str { "".join(xs) }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tools::flatten as count;
    fn main() {
      let xs = [[1], [], [2]];
      println(xs.flatten(), xs.count());
      {
        use tools::flatten;
        println(flatten(xs), ["g", "oo"].flatten());
      }
      println(flatten(xs), tools::flatten(xs));
    }
    "#,
  );
  both(root, ".", "[1, 2] 3\n3 goo\n[1, 2] 3\n");
}

#[test]
fn loop_sources_use_only_the_lexically_visible_iteration_function() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'routes'");
  write(
    root,
    "src/tools.goo",
    r#"
    struct Parcel { id: i32 }
    fn iter(p: Parcel) -> [i32] { [p.id, p.id + 1] }
    fn characters(p: Parcel) -> str { str(p.id) }
    "#,
  );
  write(
    root,
    "src/extra.goo",
    "fn iter(n: i32) -> range { range(n) }",
  );
  let source = r#"
    use tools::Parcel;
    use mod tools as helpers;
    fn main() {
      let p = Parcel { id: 42 };
      println([x for x in p]);
    }
  "#;
  write(root, "src/main.goo", source);
  fails(root, &["check", "."], "Add `use tools::iter;`");
  write(
    root,
    "src/extra.goo",
    "fn iter(p: tools::Parcel) -> str { str(p.id) }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use tools::{Parcel, iter};
    fn main() {
      let p = Parcel { id: 42 };
      println([x for x in p]);
      {
        println([x for x in p]);
        use tools::characters as iter;
      }
      println([x for x in p]);
    }
    "#,
  );
  both(root, ".", "[42, 43]\n[\"4\", \"2\"]\n[42, 43]\n");
}

#[test]
fn an_iter_method_in_a_dependency_keeps_its_visibility_and_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='office'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let file = r#"
    pub struct Day { end: i32 }
    impl Day { pub fn iter(self) -> range { range(self.end) } }
  "#;
  write(root, "model/src/time.goo", file);
  write(
    root,
    "src/main.goo",
    r#"
    use model::time::Day;
    fn iter(day: Day) -> [i32] { [99] }
    fn main() {
      let day = Day { end: 3 };
      println([n for n in day]);
    }
    "#,
  );
  both(root, ".", "[0, 1, 2]\n");
  write(
    root,
    "model/src/time.goo",
    &file.replace("pub fn iter", "fn iter"),
  );
  fails(root, &["check", "."], "method `iter` is private");
}

#[test]
fn function_patterns_resolve_in_the_declaring_package_and_keep_whole_labels() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='cart'\n[dependencies]\nstore={path='store'}",
  );
  write(root, "store/Goo.toml", "[package]\nname='store'");
  write(
    root,
    "store/src/stock.goo",
    "pub struct Row { units: (i32, i32) }",
  );
  let api = r#"
    pub use stock::Row as Entry;
    pub fn total(item @ Entry { units: (count, price) }: Entry, tax: i32 = charge(count * price)) -> i32 {
      count * price + tax
    }
    fn charge(n: i32) -> i32 { n / 5 }
  "#;
  write(root, "store/src/api.goo", api);
  let main = r#"
    use store::api::{Entry as Line, total as cost};
    struct Entry { price: str }
    fn charge(n: i32) -> i32 { 99 }
    fn main() {
      let row = Line { units: (2, 10) };
      println(cost(item: row), row.cost(tax: 1));
    }
  "#;
  write(root, "src/main.goo", main);
  both(root, ".", "24 21\n");
  write(
    root,
    "src/main.goo",
    &main.replace("item: row", "count: row"),
  );
  fails(root, &["check", "."], "unknown argument `count` for `cost`");
  write(root, "src/main.goo", main);
  write(
    root,
    "store/src/api.goo",
    &api.replace("pub fn total", "fn total"),
  );
  fails(root, &["check", "."], "private");
}

#[test]
fn lambda_result_types_use_the_header_scope_and_respect_dependency_visibility() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let model = r#"
    pub struct Tag { n: i32 }
    pub fn make(n: i32) -> Tag { Tag { n } }
  "#;
  write(root, "model/src/api.goo", model);
  write(root, "src/other.goo", "struct Ticket { name: str }");
  let main = r#"
    fn main() {
      let issue = (n: i32) -> Ticket {
        use other::Ticket;
        let local = Ticket { name: "unused" };
        make(n)
      };
      println(issue(42).n);
      use model::api::{Tag as Ticket, make};
    }
  "#;
  write(root, "src/main.goo", main);
  both(root, ".", "42\n");
  write(
    root,
    "model/src/api.goo",
    &model.replace("pub struct", "struct"),
  );
  fails(root, &["check", "."], "private");
}

#[test]
fn contextual_callbacks_see_the_callers_imports_and_only_suggest_viable_functions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='prices'");
  write(
    root,
    "src/ops.goo",
    r#"
    fn read<T>(x: T, using cost: (T) => i32) -> i32 { x.cost() }
    fn cost(x: i32) -> i32 { 0 }
    fn defaulted(n: i32, x: i32 = read(n)) -> i32 { x }
  "#,
  );
  write(
    root,
    "src/rates.goo",
    r#"
    fn cost(n: i32) -> i32 { n * 2 }
    fn fixed(n: i32) -> i32 { 9 }
  "#,
  );
  write(root, "src/other.goo", "fn cost<T>(n: i32) -> i32 { n }");
  write(root, "src/main.goo", "fn main() { println(ops::read(4)); }");
  fails(root, &["check", "."], "no callback `cost` in scope");
  // The generic in other.goo has an unbound type argument. The remaining
  // two compatible names are ambiguous as import suggestions.
  let output = command(root, &["check", "."]);
  assert!(!String::from_utf8_lossy(&output.stderr).contains("Add `use"));
  write(
    root,
    "src/ops.goo",
    r#"
    fn read<T>(x: T, using cost: (T) => i32) -> i32 { x.cost() }
    fn defaulted(n: i32, x: i32 = read(n)) -> i32 { x }
    use rates::fixed as cost;
  "#,
  );
  fails(root, &["check", "."], "Add `use rates::cost;`");
  write(
    root,
    "src/main.goo",
    r#"
    use rates::cost;
    use ops::read as price;
    fn main() {
      println(ops::read(4), 4.price(), ops::defaulted(4));
      {
        println(price(4));
        use rates::fixed as cost;
      }
      println(price(4));
    }
  "#,
  );
  both(root, ".", "8 8 9\n9\n8\n");
}

#[test]
fn contextual_methods_respect_dependency_visibility_and_explicit_overrides() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let model = r#"
    pub struct Row { n: i32 }
    impl Row { pub fn score(self) -> i32 { self.n } }
    pub fn compute<T>(x: T, using score: (T) => i32) -> i32 { score(x) }
  "#;
  let main = r#"
    use model::data::{Row, compute};
    fn score(row: Row) -> i32 { 7 }
    fn main() {
      let row = Row { n: 42 };
      println(compute(row), row.compute(score: score));
    }
  "#;
  write(root, "model/src/data.goo", model);
  write(root, "src/main.goo", main);
  both(root, ".", "42 7\n");
  write(
    root,
    "model/src/data.goo",
    &model.replace("pub fn score", "fn score"),
  );
  fails(root, &["check", "."], "method `score` is private");
  write(
    root,
    "src/main.goo",
    &main.replace("compute(row)", "compute(row, score)"),
  );
  both(root, ".", "7 7\n");
}

#[test]
fn inferring_a_contextual_result_requires_a_visible_callback_in_the_caller() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let model = r#"
    pub struct Entry { n: i32 }
    pub fn project<T, U>(x: T, using key: (T) => U) -> U { x.key() }
  "#;
  write(root, "model/src/data.goo", model);
  write(
    root,
    "src/names.goo",
    r#"
    use model::data::Entry;
    fn key(row: Entry) -> str { f"item {row.n}" }
  "#,
  );
  write(root, "src/extra.goo", "fn key(n: str) -> bool { true }");
  let main = r#"
    use model::data::{Entry, project};
    fn main() {
      let item = Entry { n: 7 };
      let x = project(item);
      println(x);
    }
  "#;
  write(root, "src/main.goo", main);
  fails(root, &["check", "."], "Add `use names::key;`");
  let imported = main.replace("println(x);", "use names::key; println(x);");
  write(root, "src/main.goo", &imported);
  both(root, ".", "item 7\n");

  let method = "impl Entry { pub fn key(self) -> i32 { self.n } }";
  write(root, "model/src/data.goo", &format!("{model}{method}"));
  both(root, ".", "7\n");
  let private = method.replace("pub fn", "fn");
  write(root, "model/src/data.goo", &format!("{model}{private}"));
  fails(root, &["check", "."], "method `key` is private");
  write(
    root,
    "src/main.goo",
    &imported.replace("project(item)", "project(item, key)"),
  );
  both(root, ".", "item 7\n");
}

#[test]
fn lambda_inputs_require_a_visible_operation_at_the_call_site() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let model = r#"
    pub struct Row { text: str }
    pub fn project<S, T, U>(value: S, f: (T) => U, using key: (S) => T) -> U {
      f(key(value))
    }
  "#;
  write(root, "model/src/data.goo", model);
  write(
    root,
    "src/names.goo",
    r#"
    use model::data::Row;
    fn key(row: Row) -> str { row.text }
  "#,
  );
  let main = r#"
    use model::data::{Row, project};
    fn main() {
      let row = Row { text: "tea" };
      println(project(f: x => x.len(), value: row));
    }
  "#;
  write(root, "src/main.goo", main);
  fails(root, &["check", "."], "Add `use names::key;`");
  let imported = main.replace("let row", "use names::key; let row");
  write(root, "src/main.goo", &imported);
  both(root, ".", "3\n");

  let method = "impl Row { pub fn key(self) -> [str] { [self.text] } }";
  write(root, "model/src/data.goo", &format!("{model}{method}"));
  both(root, ".", "1\n");
  let private = method.replace("pub fn", "fn");
  write(root, "model/src/data.goo", &format!("{model}{private}"));
  fails(root, &["check", "."], "method `key` is private");
  let explicit = imported.replace("value: row", "value: row, key: key");
  write(root, "src/main.goo", &explicit);
  both(root, ".", "3\n");
}

#[test]
fn partial_type_arguments_use_lexical_imports_and_receiver_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let ty = "pub struct Row<T> { value: T }";
  write(root, "model/src/data.goo", ty);
  write(
    root,
    "src/ops.goo",
    r#"
    use model::data::Row;
    fn label<T>(r: Row<i32>, tag: T) -> str { "free" }
  "#,
  );
  let main = r#"
    use model::data::Row;
    fn main() {
      let row = Row::<_> { value: 4 };
      println(label::<_>(row, "n"), row.label::<_>(7), ops::label::<_>(row, true));
    }
  "#;
  write(root, "src/main.goo", main);
  fails(root, &["check", "."], "use ops::label;");
  let imported = main.replace("let row", "use ops::label; let row");
  write(root, "src/main.goo", &imported);
  both(root, ".", "free free free\n");
  let method = r#"impl<T> Row<T> { pub fn label<U>(self, tag: U) -> str { "method" } }"#;
  write(root, "model/src/data.goo", &format!("{ty}{method}"));
  both(root, ".", "method method free\n");
  let private = method.replace("pub fn", "fn");
  write(root, "model/src/data.goo", &format!("{ty}{private}"));
  fails(root, &["check", "."], "method `label` is private");
}

#[test]
fn exhaustive_patterns_respect_imports_and_new_variants_in_dependencies() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  let data = "pub enum Label<T> { Text(T) }";
  write(root, "model/src/data.goo", data);
  write(root, "src/names.goo", "use model::data::Label;");
  let main = r#"
    fn main() {
      use mod model::data;
      let row = data::Label::Text("Hill");
      let Label::Text(name) = row;
      println(name);
    }
  "#;
  write(root, "src/main.goo", main);
  fails(root, &["check", "."], "unknown enum `Label`");
  let imported = main.replace("let row", "use model::data::Label; let row");
  write(root, "src/main.goo", &imported);
  both(root, ".", "Hill\n");
  let data = data.replace("Text(T)", "Text(T), Code(i32, T)");
  write(root, "model/src/data.goo", &data);
  fails(root, &["check", "."], "this pattern can fail");
  let complete = imported.replace(
    "Label::Text(name)",
    "Label::Text(name) | Label::Code(_, name)",
  );
  write(root, "src/main.goo", &complete);
  both(root, ".", "Hill\n");
}

#[test]
fn default_types_resolve_in_the_dependencies_that_declared_them() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='app'\n[dependencies]\nmodel={path='model'}",
  );
  write(root, "model/Goo.toml", "[package]\nname='model'");
  write(root, "model/src/problem.goo", "pub enum Problem { Busy }");
  let decl = "pub type Reply<T, E = Status> = Result<T, E>;";
  let model = format!("{decl} use problem::Problem as Status;");
  write(root, "model/src/api.goo", &model);
  let main = r#"
    use model::problem::Problem;
    enum Status { Busy }

    fn main() {
      use model::api::Reply;
      let read = Reply::<_>::Ok(8);
      let failed: Reply<i32> = Reply::Err(Problem::Busy);
      let local: Reply<i32, Status> = Reply::Err(Status::Busy);
      println(read.unwrap_or(0), failed.is_err(), local.is_err());
    }
  "#;
  write(root, "src/main.goo", main);
  both(root, ".", "8 true true\n");
  write(
    root,
    "src/main.goo",
    &main.replace("Problem::Busy", "Status::Busy"),
  );
  fails(
    root,
    &["check", "."],
    "expected model::Problem, found Status",
  );
  write(root, "src/main.goo", main);
  write(root, "model/src/api.goo", decl);
  fails(root, &["check", "."], "unknown type `Status`");
}
