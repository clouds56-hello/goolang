use super::*;

fn write(root: &Path, file: &str, source: &str) {
  let path = root.join(file);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, source).unwrap();
}

#[test]
fn package_guide_runs_from_every_selector_and_standalone_artifacts() {
  let output = tempdir().unwrap();
  {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let guide = include_str!("../../rfcs/0020-local-dependencies.md");
    let mut toml = guide
      .split("```toml\n")
      .skip(1)
      .map(|s| s.split("```").next().unwrap());
    let mut source = guide
      .split("```rust\n")
      .skip(1)
      .map(|s| s.split("```").next().unwrap());
    write(root, "units/Goo.toml", toml.next().unwrap());
    write(root, "units/src/length.goo", source.next().unwrap());
    write(root, "app/Goo.toml", toml.next().unwrap());
    write(root, "app/src/main.goo", source.next().unwrap());
    write(root, "app/src/imports.goo", source.next().unwrap());
    for selector in [
      "app",
      "app/src",
      "app/Goo.toml",
      "app/src/main.goo",
      "app/src/imports.goo",
    ] {
      assert_eq!(
        success(root, &["check", selector]),
        "checked app (2 source files, 1 dependency)\n"
      );
    }
    both(root, "app/src/imports.goo", "300\n");
    success(
      root,
      &["build", "app", "--out-dir", output.path().to_str().unwrap()],
    );
    assert!(!root.join("units/build").exists());
  }
  // The complete package graph has gone out of scope. Neither executable
  // can depend on the compiler, manifests or sources to import its library.
  let py = Command::new(goolang::python::interpreter())
    .current_dir(output.path())
    .args(["-I", "-S", "app.pyc"])
    .output()
    .unwrap();
  assert!(
    py.status.success(),
    "{}",
    String::from_utf8_lossy(&py.stderr)
  );
  assert_eq!(py.stdout, b"300\n");
  for js in ["bun", "node"] {
    let wasm = Command::new(js)
      .current_dir(output.path())
      .args(["-e", include_str!("../../src/wasm/run.js"), "app.wasm"])
      .output()
      .unwrap();
    assert!(
      wasm.status.success(),
      "{js}: {}",
      String::from_utf8_lossy(&wasm.stderr)
    );
    assert_eq!(wasm.stdout, py.stdout);
  }
}

#[test]
fn package_scopes_keep_private_helpers_tests_and_main_separate() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "lib/Goo.toml", "[package]\nname = 'library'");
  write(
    root,
    "lib/src/helpers.goo",
    r#"
    fn main() { println("library"); }
    fn helper(n: i32) -> i32 { score(n) + OFFSET }
    multi fn score(n: i32) -> i32 { n * 2 }
    multi fn score(s: str) -> i32 { s.len() }
    const OFFSET: i32 = 1;
    pub const CONSTANT: i32 = OFFSET + 2;
    pub fn adjust(n: i32) -> i32 { helper(n) }
    pub fn last_field(line: str) -> str { line.rpartition("=").2 }
    pub fn read_lines(source: str) -> [str] {
      source.splitlines().map(row => row.rsplit("=", 1)[0])
    }
    pub fn scale(n: i32, by: i32 = helper(1), extra: i32 = by + OFFSET) -> i32 {
      n * by + extra
    }
    pub fn wrap<T>(n: T, make: () => T = () => n) -> Packet<T> { Packet { data: make() } }
    pub fn identity<T>(n: T) -> T { n }
    pub fn replay<T>(items: [T], n: int, extra: [T] = []) -> [T] { n * items + extra }
    pub fn combine<T, U>(value: T, change: (T) => U) -> U { change(value) }
    pub struct Packet<T> { data: T }
    pub struct Job<T> { data: [T], revision: i32 }
    pub fn revise<T>(job: Job<T>, next: Job<T> = Job { revision: job.revision + 1, ..job }) -> Job<T> {
      next
    }
    pub enum State<T> { Ready(T), Empty }
    pub type Checked<T> = Result<T, str>;
    pub fn result<T>(n: T) -> Checked<T> { Checked::Ok(n) }
    pub fn payload<T>(packet: Packet<T>) -> Option<T> { Option::Some(packet.data) }
    #[test] fn library_test() { assert(adjust(2) == 5); }
  "#,
  );
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nlib = {path = '../lib'}",
  );
  write(
    root,
    "app/src/code.goo",
    r#"
    use lib::{adjust as convert, CONSTANT as BONUS, identity as copy, Packet as Wrap,};
    use lib::State as Status;
    use lib::{combine as project, replay};
    use lib::{last_field as rpartition, read_lines};
    use lib::{scale as price, wrap as pack, Job as Work, revise};
    use lib::{Checked as Outcome, result, payload as contents};
    fn main() {
      let adjust = 99;
      assert("a=b=c".rpartition() == "c");
      assert(rpartition("z=") == "");
      assert("x=7".rpartition() == "7");
      assert(read_lines("a=b=c\r\nx=7\n") == ["a=b", "x"]);
      let p = Wrap::<int> { data: 1 << 65 };
      let s = Status::<Wrap<int>>::Ready(p);
      let events: [Status<Wrap<int>>] = [Status::Empty, s];
      let [Status::Empty, .., Status::Ready(Wrap { data: n })] = events else { return; };
      assert(n == p.data);
      let last = events.drop(1).take(2).first();
      assert(last == Option::Some(Status::Ready(p)));
      let resolved: Outcome<Status<Wrap<int>>> = last.ok_or("missing");
      assert(resolved.is_ok() && resolved.ok().unwrap_or(Status::Empty) == s);
      assert(result::<str>("ok").unwrap_or_else(copy::<str>) == "ok");
      let restored = resolved.map(copy::<Status<Wrap<int>>>).and_then(result::<Status<Wrap<int>>>);
      assert(restored.ok().filter(x => x == s) == last);
      assert(events.position(e => e == s) == Option::Some(1));
      assert([p].find_map(contents::<int>) == Option::Some(p.data));
      assert([p, p].filter_map(contents::<int>) == [n, n]);
      assert([p, p].try_map(contents::<int>) == Option::Some([n, n]));
      let packed: Outcome<[Wrap<int>]> = [p].try_map(result::<Wrap<int>>);
      assert(packed == Outcome::Ok([p]));
      assert([result(p)].try_collect() == packed);
      let sum: Outcome<int> = [p].try_fold(0, (a, entry) => Outcome::Ok(a + result(entry.data)?));
      assert(sum == Outcome::Ok(n));
      assert(Outcome::<int>::Err("bad").map_err(e => e.len()).err() == Option::Some(3));
      assert(p == Wrap { data: 1 << 65 });
      assert(s == Status::Ready(p) && Status::Empty != s);
      assert(copy::<Wrap<int>>(p) in [p]);
      assert(project(change: item => item.data, value: p) == n);
      assert(project(change: if n > 0 {
        let extra = 1n;
        item => item.data + extra
      } else {
        item => item.data
      }, value: p) == n + 1);
      assert(pack(n: n) == p);
      let job = Work { data: [n], revision: 0 };
      let moved = Work { data: [], ..revise(job) };
      assert(job.data == [n] && moved.data == [] && moved.revision == 1);
      assert(replay([p], 3) == [p, p, p]);
      assert(replay(extra: [p], items: [p], n: 0) == [p]);
      assert(pack::<int>(n, () => 3).data == 3n);
      let OFFSET = 50;
      assert(price(2) == 10 && 2.price(extra: OFFSET) == 56);
      assert(2.price(by: 9) == 28);
      assert(p.project(change: item => item.data) == n);
      assert(2.project::<i32, i32>(change: convert) == 5);
      let rows = [Option::None, contents(packet: p)];
      assert(rows[1] == Option::Some(n));
      let closure: (i32) => i32 = n => n.convert() + LOCAL;
      if let Status::Ready(Wrap { data }) = s {
        println(closure(3), adjust, helper(1), data);
      }
      println([1n, 2n].map(copy::<int>), 4.convert());
      if let Outcome::Ok(n) = result::<str>("ok") { println(n); }
      println(use(as(2)));
      println(f"{TITLE} -> {convert(LOCAL)}");
      println(p, s);
    }
    const TITLE: str = f"bonus {BONUS} + 1 = {LOCAL}";
    const LOCAL: i32 = BONUS + 1;
    fn helper(n: i32) -> i32 { n - 1 }
    fn use(n: i32) -> i32 { n + 2 }
    fn as(n: i32) -> i32 { n + 1 }
    #[test] fn root_test() { assert(convert(5) == 11); }
  "#,
  );
  write(
    root,
    "app/src/sub/imports.goo",
    "
    use lib::identity as convert;
    fn other() -> str { convert(\"other\") }
  ",
  );
  both(
    root,
    "app",
    concat!(
      "11 99 0 36893488147419103232\n[1, 2] 9\nok\n5\nbonus 3 + 1 = 4 -> 9\n",
      "Packet { data: 36893488147419103232 } State::Ready(Packet { data: 36893488147419103232 })\n",
    ),
  );
  both(root, "lib", "library\n");
  assert_eq!(success(root, &["test", "app", "--list"]), "root_test\n");
  assert_eq!(success(root, &["test", "lib", "--list"]), "library_test\n");
  assert!(success(root, &["test", "app"]).contains("1 passed, 0 failed"));
  assert!(success(root, &["test", "lib"]).contains("1 passed, 0 failed"));
  write(
    root,
    "app/src/mistake.goo",
    "use lib::{combine as project, adjust as convert}; fn wrong() { project(item: 2, change: convert); }",
  );
  fails(
    root,
    &["check", "app"],
    "unknown argument `item` for `project`",
  );
}

#[test]
fn linked_host_libraries_only_export_the_root_interface() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "dep/Goo.toml", "[package]\nname = 'dep'");
  write(
    root,
    "dep/src/main.goo",
    r#"
    pub fn add_two(n: i32, delta: i32 = helper(0)) -> i32 { n + delta }
    pub const OFFSET: i32 = 2;
    pub fn unused() -> i32 { 0 }
    fn helper(n: i32) -> i32 { n + OFFSET }
    fn main() { println("should never be called"); }
  "#,
  );
  write(
    root,
    "root/Goo.toml",
    "[package]\nname = 'root'\n[dependencies]\nbackend = { path = '../dep' }",
  );
  write(
    root,
    "root/src/api.goo",
    "
    use backend::{add_two as increase, OFFSET};
    pub use backend::{add_two as adjust, OFFSET as SHIFT, unused as main};
    pub fn calculate(x: i32) -> i32 { increase(n: x) + INCREMENT }
    pub const INCREMENT: i32 = OFFSET + 1;
  ",
  );
  write(
    root,
    "root/src/export.goo",
    "pub use api::{calculate as apply, INCREMENT as STEP};",
  );
  fails(root, &["run", "root"], "no main");
  success(root, &["build", "root", "--out-dir", "binary"]);
  let out = root.join("binary");
  for js in ["bun", "node"] {
    let output = Command::new(js)
      .current_dir(&out)
      .args([
        "-e",
        r#"
        const assert = require("node:assert/strict")
        const bytes = require("node:fs").readFileSync("root.wasm")
        const mod = new WebAssembly.Module(bytes)
        assert.deepEqual(WebAssembly.Module.imports(mod), [])
        const api = new WebAssembly.Instance(mod).exports
        assert.equal(api.calculate(37), 42)
        assert.equal(api.INCREMENT.value, 3)
        for (const name of ["_start", "main", "increase", "OFFSET", "add_two", "unused", "helper",
          "adjust", "SHIFT", "apply", "STEP"]) {
          assert.equal(api[name], undefined, name)
        }
        assert(!Object.keys(api).some(name => name.includes("backend::")))
      "#,
      ])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{js}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
  }
  let output = Command::new(goolang::python::interpreter())
    .current_dir(out)
    .args([
      "-I",
      "-S",
      "-c",
      r#"
import importlib.util
spec = importlib.util.spec_from_file_location("root", "root.pyc")
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)
assert api.calculate(37) == 42
assert api.INCREMENT == 3
for name in ("main", "increase", "OFFSET", "add_two", "unused", "helper", "adjust", "SHIFT", "apply", "STEP"):
  assert not hasattr(api, name), name
assert not any(name.startswith("backend::") for name in vars(api))
"#,
    ])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(output.stdout.is_empty());
}

#[test]
fn associated_names_and_dependency_functions_have_distinct_identities() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "lib/Goo.toml", "[package]\nname = 'model'");
  write(
    root,
    "lib/src/model.goo",
    "
    pub struct Point { x: i32 }
    pub fn new(n: i32) -> i32 { n + 20 }
    impl Point {
      pub fn new(n: i32) -> Self { Self { x: n + 10 } }
      pub fn read(self) -> i32 { self.x }
    }
    ",
  );
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nPoint = { path = '../lib' }",
  );
  write(
    root,
    "app/src/main.goo",
    "
    use Point::{Point as Imported, new as package_new};
    struct Point { x: i32 }
    impl Point { fn new(n: i32) -> Self { Self { x: n } } }
    fn main() {
      let f = Imported::new;
      let read = f(2).read;
      println(Point::new(1).x, read(), package_new(3));
    }
    ",
  );
  both(root, "app", "1 12 23\n");
}

#[test]
fn exported_arithmetic_names_leave_dependency_builtins_intact() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "math/Goo.toml", "[package]\nname = 'math'");
  write(
    root,
    "math/src/cycle.goo",
    r#"
    pub fn cycle(n: int) -> (int, int) {
      divmod(round(n) * pow(5, -1, 13), 13)
    }
    "#,
  );
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nmath = {path = '../math'}",
  );
  write(
    root,
    "app/src/main.goo",
    r#"
    use math::cycle;
    fn main() {
      println(cycle(9), pow(1, 2, 3), divmod("ab", 2), round(4));
    }
    pub fn pow(a: i32, b: i32, c: i32) -> i32 { a + b + c }
    pub fn divmod(a: str, b: i32) -> str { a * b }
    pub fn round(n: i32) -> i32 { n + 1 }
    "#,
  );
  both(root, "app", "(5, 7) 6 abab 5\n");
}

#[test]
fn dependency_sampling_keeps_its_builtins_when_the_caller_defines_the_same_names() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "data/Goo.toml", "[package]\nname = 'data'");
  write(
    root,
    "data/src/rows.goo",
    r#"
    use config::period;
    pub fn names(xs: [str]) -> [str] {
      [s for s in xs.step_by(period) if s.isidentifier()]
    }
    "#,
  );
  write(root, "data/src/config.goo", "const period: i32 = 2;");
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\ndata = {path = '../data'}",
  );
  write(
    root,
    "app/src/main.goo",
    r#"
    use data::names;
    fn main() {
      println(names(["名", "ignored", "!", "ignored", "a2"]), step_by(5), isidentifier(0));
    }
    pub fn step_by(k: i32) -> i32 { k + 1 }
    pub fn isidentifier(k: i32) -> bool { k == 1 }
    "#,
  );
  both(root, "app", "[\"名\", \"a2\"] 6 false\n");
}

#[test]
fn indexed_updates_keep_imported_element_types_and_ignore_function_names() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "scores/Goo.toml", "[package]\nname = 'scores'");
  write(
    root,
    "scores/src/change.goo",
    r#"
    use types::{Rows, bonus};
    pub fn change(initial: Rows, key: str, points: i32) -> Rows {
      let mut rows = initial;
      rows[key] += [points];
      let mut extra = rows[key];
      extra[0] += bonus;
      rows["new"] = extra;
      rows
    }
    "#,
  );
  write(
    root,
    "scores/src/types.goo",
    "pub type Rows = dict<str, [i32]>; const bonus: i32 = 5;",
  );
  write(
    root,
    "app/Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nscores = {path = '../scores'}",
  );
  write(
    root,
    "app/src/main.goo",
    r#"
    use scores::{change, Rows};
    fn main() {
      let list = (x: i32) => x * 3;
      let data: Rows = {"tea": [3]};
      let mut out = change(data, "tea", 7);
      out["tea"] += [9];
      println(data, out, insert(1), list(1));
    }
    pub fn insert(x: i32) -> i32 { x + 1 }
    "#,
  );
  both(
    root,
    "app",
    "{\"tea\": [3]} {\"tea\": [3, 7, 9], \"new\": [8, 7]} 2 3\n",
  );
}

#[test]
fn nominal_union_tags_keep_shared_dependency_types_across_both_import_routes() {
  let tmp = tempdir().unwrap();
  let root = tmp.path();
  write(root, "common/Goo.toml", "[package]\nname = 'common'");
  write(
    root,
    "common/src/cards.goo",
    r#"
    pub struct Pass { value: i32 }
    impl Pass { pub fn sum(self) -> i32 { self.value + 10 } }
    "#,
  );
  for dep in ["east", "west"] {
    write(
      root,
      &format!("{dep}/Goo.toml"),
      &format!("[package]\nname = '{dep}'\n[dependencies]\nbase = {{ path = '../common' }}"),
    );
    write(
      root,
      &format!("{dep}/src/window.goo"),
      "use mod base::cards; pub type Remote = cards::Pass;",
    );
  }
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = 'venue'

    [dependencies]
    west = { path = 'west' }
    east = { path = 'east' }
    "#,
  );
  write(root, "src/zone.goo", "struct Pass { value: i32 }");
  let main = r#"
    use zone::Pass;
    use east::window::Remote as Ticket;
    use mod west::window;

    fn main() {
      let pass = choose(true);
      let ticket = choose(false);
      println(read(pass), ticket.read(), sum(window::Remote { value: 3 }));
    }
    fn sum(x: Pass) -> i32 { x.value }
    pub fn choose(local: bool) -> Ticket | Pass {
      if local { Pass { value: 1 } } else { Ticket { value: 2 } }
    }
    pub fn read(x: window::Remote | Pass) -> i32 {
      if x is Pass { x.sum() } else { sum(x) }
    }
  "#;
  let build = |text: &str| {
    write(root, "src/main.goo", text);
    both(root, ".", "1 12 13\n");
    success(root, &["build", ".", "--out-dir", "out"]);
    ["venue.wasm", "venue.pyc"].map(|file| fs::read(root.join("out").join(file)).unwrap())
  };
  let before = build(main);
  write(root, "src/other.goo", "struct Pass { flag: bool }");
  write(
    root,
    "common/src/extra.goo",
    "pub struct Pass { number: int }",
  );
  let after = build(&main.replace("use east::", "use west::"));
  assert!(before == after);
}

#[test]
fn two_public_paths_share_a_single_dependency_declaration() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "market"
    [dependencies]
    shop = { path = "shop" }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use shop::{Cart, FEE, delivered as sum};
    use mod shop::right as courier;

    fn main() {
      let order: Cart = Cart::new([5, 3]);
      println(sum(order), order.sum(), courier::delivered(order));
      let pack: courier::Cart = order;
      println(FEE, pack.sum(), sum(order), courier::delivered(pack, extra: 5));
      {
        use shop::delivered;
        println(order.delivered(), delivered(order, extra: 9));
      }
    }
    "#,
  );
  write(
    root,
    "shop/Goo.toml",
    r#"
    [package]
    name = "shop"
    [dependencies]
    local = { path = "../branch" }
    other = { path = "../shared" }
    "#,
  );
  write(
    root,
    "shop/src/left.goo",
    r#"
    pub use local::{Order as Cart, FEE, packed as delivered};
    "#,
  );
  write(
    root,
    "shop/src/right.goo",
    r#"
    pub use other::model::{Basket as Cart, FEE, charge as delivered};
    "#,
  );
  write(
    root,
    "branch/Goo.toml",
    r#"
    [package]
    name = "local"
    [dependencies]
    inventory = { path = "../shared" }
    "#,
  );
  write(
    root,
    "branch/src/mid.goo",
    r#"
    pub use inventory::{Basket as Order, FEE, charge as packed};
    "#,
  );
  write(root, "shared/Goo.toml", "[package]\nname = \"shared\"");
  write(
    root,
    "shared/src/model.goo",
    r#"
    pub struct Basket { prices: [i32] }
    pub const FEE: i32 = 2;
    pub const BONUS: i32 = 77;
    impl Basket {
      pub fn new(prices: [i32]) -> Self { Self { prices } }
      pub fn sum(self) -> i32 { self.prices.sum() }
      fn secret(self) -> i32 { 12 }
    }
    fn amount() -> i32 { FEE }
    pub fn charge(x: Basket, extra: i32 = amount()) -> i32 { x.sum() + extra }
    "#,
  );
  write(
    root,
    "shared/src/copy.goo",
    "pub use model::{Basket, FEE, charge};",
  );
  both(root, ".", "8 8 10\n2 8 8 13\n10 17\n");
}
