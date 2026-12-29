use super::*;

#[test]
fn a_public_group_only_supplies_free_calls_inside_its_import_scope() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0104-public-overloads.md");
  let blocks = |fence| {
    guide
      .split(fence)
      .skip(1)
      .map(|s| s.split("```").next().unwrap())
  };
  let mut manifests = blocks("```toml\n");
  let mut programs = blocks("```rust\n");
  let main = programs.next().unwrap();
  write(root, "Goo.toml", manifests.next().unwrap());
  write(root, "energy/Goo.toml", manifests.next().unwrap());
  write(root, "src/main.goo", main);
  write(root, "energy/src/readings.goo", programs.next().unwrap());
  let api = programs.next().unwrap();
  write(root, "energy/src/api.goo", api);
  both(root, ".", "10 10 14\n12 12 12\n");
  write(root, "src/main.goo", &main.replace("{Meter, sum}", "Meter"));
  both(root, ".", "10 10 14\n12 10 10\n");

  // The free group accepts a bool. Once a method wins, both spellings
  // must check the extra argument against the method's [int] parameter.
  write(
    root,
    "energy/src/api.goo",
    &format!("{api}\npub multi fn sum(m: Meter, flag: bool) -> int {{ 99n }}"),
  );
  for call in ["sum(m, true)", "m.sum(true)"] {
    write(root, "src/main.goo", &main.replace("m.sum([4])", call));
    fails(root, &["check"], "expected [int], found bool");
  }
  write(
    root,
    "src/main.goo",
    &main.replace("m.sum([4])", "bill::sum(m, true)"),
  );
  both(root, ".", "10 10 99\n12 12 12\n");
}

#[test]
fn generic_owners_and_reexported_groups_keep_defaults_and_callback_types() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    r#"
    [package]
    name = "demo"

    [dependencies]
    meters = { path = "meters" }
    "#,
  );
  write(
    root,
    "src/main.goo",
    r#"
    use meters::api::{Bill, Meter, sum};
    use mod meters::api as power;

    fn main() {
      let m: Bill = Meter::new(12n);
      let n = Bill::new(5n, 2);
      let id = power::adjust::<int>;
      println(sum(m), m.sum(), m.sum([1, 3], "SAVE"), sum(m, [], 2n));
      println(m.sum(extras: [4], discount: 3n), n.sum(), power::sum(m));
      println([1n, 2n].sum(), sum([1n, 2n]), power::sum([1n, 2n], fee: 8n));
      println(power::charge(m, apply: v => v + 1), power::charge([5n, 6n], v => v - 2));
      println(id(19n), power::adjust(3));
      {
        let sum = (x: Bill) => 99n;
        println(sum(m), n.sum());
      }
      {
        use meters::other::sum;
        println([1n, 2n].sum(), sum(m));
      }
    }
    "#,
  );
  write(root, "meters/Goo.toml", "[package]\nname = \"meters\"");
  write(
    root,
    "meters/src/api.goo",
    r#"
    pub use domain::Meter;
    pub type Bill = Meter<int>;
    pub use costs::{with_fee as sum, apply_rate as charge, adjust};
    "#,
  );
  write(
    root,
    "meters/src/domain.goo",
    r#"
    pub struct Meter<T> { readings: [T] }

    impl<T> Meter<T> {
      pub multi fn new(value: T) -> Self { Self { readings: [value] } }
      pub multi fn sum(self) -> T { self.readings[0] }
    }
    "#,
  );
  write(
    root,
    "meters/src/methods.goo",
    r#"
    use domain::Meter as Gauge;

    impl<U> Gauge<U> {
      pub multi fn new(value: U, count: i32) -> Self { Self { readings: [value] * count } }

      pub multi fn sum(self, extras: [int], discount: int) -> int {
        int(self.readings.len()) + extras.sum() - discount
      }

      pub multi fn sum(self, extras: [int], code: str) -> int {
        let discount = if code == "SAVE" { 3n } else { 0n };
        self.sum(extras, discount)
      }
    }
    "#,
  );
  write(
    root,
    "meters/src/costs.goo",
    r#"
    use api::Bill;
    fn base() -> int { 2n }
    pub multi fn with_fee(m: Bill, fee: int = base()) -> int { m.sum() + fee }
    pub multi fn with_fee(items: [int], fee: int = base()) -> int { items.sum() + fee }
    pub multi fn apply_rate(m: Bill, apply: (int) => int) -> int { apply(m.sum()) }
    pub multi fn apply_rate(items: [int], apply: (int) => int) -> int { apply(items.sum()) }
    pub multi fn adjust<T>(v: T) -> T { v }
    pub multi fn adjust(n: i32) -> i32 { n + 1 }
    "#,
  );
  write(
    root,
    "meters/src/other.goo",
    r#"
    pub multi fn sum(items: [int]) -> int { 77n }
    pub multi fn sum(n: int) -> int { 99n }
    "#,
  );
  both(
    root,
    ".",
    "12 12 2 -1\n2 5 14\n5 5 11\n13 9\n19 4\n12 5\n77 12\n",
  );
  let main = fs::read_to_string(root.join("src/main.goo")).unwrap();
  write(root, "src/main.goo", &main.replace("[5n, 6n]", "[5, 6]"));
  fails(
    root,
    &["check"],
    "no matching overload of `power::charge` for ([i32], (int) => int)",
  );
  write(
    root,
    "src/main.goo",
    &main.replace(
      "use meters::other::sum;",
      "use meters::other::sum; let sum = (x: Bill) => 0n;",
    ),
  );
  fails(root, &["check"], "expected meters::Meter<int>, found [int]");
}

#[test]
fn public_groups_do_not_claim_host_symbols() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = \"totals\"");
  write(
    root,
    "src/interface.goo",
    r#"
    pub fn sum(x: i32) -> i32 { values::sum(x) }
    pub fn sample(x: i32) -> i32 {
      values::sum([x, 2]) + values::memory(x) + values::goo_alloc(x) + values::series(x)
    }
    pub const RATE: i32 = 3;
    #[test]
    fn the_interface_is_still_scalar() { assert(sum(3) == 9); }
    "#,
  );
  write(
    root,
    "src/values.goo",
    r#"
    pub multi fn sum(x: i32) -> i32 { x * interface::RATE }
    pub multi fn sum(xs: [i32]) -> i32 { xs.fold(0, (total, x) => total + x) }
    pub multi fn memory(x: i32) -> i32 { x + 1 }
    pub multi fn memory(x: bool) -> i32 { if x { 1 } else { 0 } }
    pub multi fn goo_alloc(x: i32) -> i32 { x + 2 }
    pub multi fn series(x: i32) -> i32 { x + 3 }
    pub multi fn RATE(x: i32) -> i32 { x }
    pub multi fn leftovers(xs: [str]) -> i32 { xs.len() }
    "#,
  );
  write(
    root,
    "src/aliases.goo",
    "pub use values::{memory as buffer, sum as total};",
  );
  assert_eq!(
    success(root, &["test", "--list"]),
    "the_interface_is_still_scalar\n"
  );
  success(root, &["build", "-t", "both", "--out-dir", "out"]);
  let dir = root.join("out");
  for runtime in ["bun", "node"] {
    let output = Command::new(runtime)
      .current_dir(&dir)
      .args([
        "-e",
        r#"
        const assert = require("node:assert/strict")
        const bytes = require("node:fs").readFileSync("totals.wasm")
        const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
        assert.equal(api.sum(3), 9)
        assert.equal(api.sample(3), 20)
        assert.equal(api.RATE.value, 3)
        assert(api.memory instanceof WebAssembly.Memory)
        assert.equal(api.goo_alloc(4) % 4, 0)
        assert.deepEqual(
          Object.keys(api).filter(k => k !== "memory" && !k.startsWith("goo_")).sort(),
          ["RATE", "sample", "sum"]
        )
      "#,
      ])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{runtime}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  let output = Command::new(goolang::python::interpreter())
    .current_dir(dir)
    .args([
      "-I",
      "-S",
      "-c",
      r#"
import importlib.util
spec = importlib.util.spec_from_file_location("totals", "totals.pyc")
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)
assert api.sum(3) == 9
assert api.sample(3) == 20
assert api.RATE == 3
for name in ("memory", "goo_alloc", "series", "leftovers", "buffer", "total"):
  assert not hasattr(api, name), name
assert not any("::" in name for name in vars(api))
"#,
    ])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn a_source_group_can_use_the_packed_calling_convention() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let parameters = (0..1031)
    .map(|i| format!("x{i}: i32"))
    .collect::<Vec<_>>()
    .join(", ");
  let arguments = (0..1031)
    .map(|i| i.to_string())
    .collect::<Vec<_>>()
    .join(", ");
  write(
    root,
    "wide.goo",
    &format!(
      "
      fn main() {{ println(code(), wide(true)); }}
      pub fn code() -> i32 {{ wide({arguments}) }}
      pub multi fn wide({parameters}) -> i32 {{ x1030 + x999 + x0 }}
      pub multi fn wide(flag: bool) -> i32 {{ if flag {{ 42 }} else {{ 0 }} }}
    "
    ),
  );
  both(root, "wide.goo", "2029 42\n");
}
