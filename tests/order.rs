//! RFC 0001 is stronger than forward calls in a single source. Move every
//! declaration between files, rebuild the application and the test suite,
//! and compare every byte, including constant pools and closure IDs.

use goolang::{Package, Source, python, wasm};
#[path = "support/layout.rs"]
mod layout;

fn artifacts(package: &Package, tests: &[&str]) -> Vec<Vec<u8>> {
  let main = package
    .check()
    .unwrap_or_else(|e| panic!("{}", package.render(&e)));
  let suite = package.test_suite("").unwrap();
  assert_eq!(suite.names().collect::<Vec<_>>(), tests);
  let mut files = vec![
    wasm::emit(&main).unwrap(),
    wasm::emit(&suite.program).unwrap(),
  ];
  for version in [
    python::Version::Py312,
    python::Version::Py313,
    python::Version::Py314,
  ] {
    files.push(python::emit_for(&main, version).unwrap());
    files.push(python::emit_tests(&suite, version).unwrap());
  }
  files
}

fn assert_module_order(modules: [(&str, Vec<&str>); 2]) {
  let package = |reversed| {
    let mut package = Package::single("");
    package.sources.clear();
    for (name, mut items) in modules.clone() {
      if reversed {
        items.reverse();
      }
      package.sources.push(Source {
        path: format!("src/{name}.goo").into(),
        text: items.join("\n"),
      });
    }
    if reversed {
      package.sources.reverse();
    }
    package
  };
  assert!(artifacts(&package(false), &["check"]) == artifacts(&package(true), &["check"]));
}

#[test]
fn multi_calls_and_callbacks_ignore_file_and_declaration_order() {
  assert_module_order([
    (
      "main",
      vec![
        "use rows::{Cell, label};",
        "fn through<T, R>(x: T, using label: (T) => R) -> R { label(x) }",
        "fn main() { let x: Cell = 4; println(through(x), x.::label()); }",
        r#"#[test] fn check() { let f: (Cell) => str = rows::label; assert(f("s") == "s"); }"#,
      ],
    ),
    (
      "rows",
      vec![
        "pub type Cell = i32 | str;",
        "pub multi fn label(x: i32) -> str { str(x) }",
        "pub multi fn label(x: str) -> str { x }",
        r#"pub multi fn label<T>(x: T) -> str { "other" }"#,
      ],
    ),
  ]);
}

#[test]
fn python_multi_uses_the_same_class_tests_in_either_order() {
  let compile = |reverse: bool| {
    let mut declarations = [
      "use python::pathlib::{Path, PurePath};",
      "use python::PyObject;",
      "multi fn code(x: Path) -> int { 1n }",
      "multi fn code(x: PurePath) -> int { 2n }",
      "multi fn code(x: PyObject) -> int { 3n }",
      "pub fn direct(x) -> int { x.::code() }",
      "pub fn saved(x) -> int { let f: (PyObject) => int = code; f(x) }",
    ];
    if reverse {
      declarations.reverse();
    }
    let pkg = Package::single(&declarations.join("\n"));
    let ir = pkg
      .check()
      .unwrap_or_else(|err| panic!("{}", pkg.render(&err)));
    [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ]
    .map(|version| python::emit_for(&ir, version).unwrap())
  };
  assert!(compile(false) == compile(true));
}

#[test]
fn transparent_layouts_follow_the_imported_definition() {
  assert_module_order([
    (
      "main",
      vec![
        "use events::{Message as Input, label};",
        "enum Message { Text(str), Name(str) }",
        "fn main() { let x: Input = true; println(x, label(x)); }",
        r#"#[test] fn check() { assert(label("x") == "x"); }"#,
      ],
    ),
    (
      "events",
      vec![
        "#[transparent] pub enum Message { Flag(bool), Text(Label) }",
        "type Label = str;",
        "pub fn label(x: Message) -> str { match x { Message::Text(s) => s, Message::Flag(b) => str(b) } }",
      ],
    ),
  ]);
}

#[test]
fn inferred_results_follow_qualified_calls_in_either_source_order() {
  assert_module_order([
    (
      "main",
      vec![
        "fn a(x: i32?) { values::require(x)! + 1 }",
        "fn require(x: i32?) -> bool { false }",
        "fn main() { println(a(2), a(None).is_err()); }",
        "#[test] fn check() { assert(a(None).is_err()); }",
      ],
    ),
    (
      "values",
      vec![
        "pub fn require<T>(x: T?) { z(x)! }",
        "fn z<T>(x: T?) { x! }",
      ],
    ),
  ]);
}

#[test]
fn inferred_key_requirements_follow_imports_in_any_declaration_order() {
  fn package(reversed: bool) -> Package {
    let mut package = Package::single("");
    package.sources.clear();
    for (name, mut items) in [
      (
        "main",
        vec![
          "use rows::marked;",
          "pub fn contains<T>(x: T) -> bool { marked(x) }",
          r#"fn main() { println(contains("a"), contains(7n)); }"#,
          "#[test] fn check() { assert(contains(true)); }",
        ],
      ),
      (
        "rows",
        vec![
          "pub fn marked<K>(key: K) -> bool { index(key).items[key] }",
          "fn index<K>(key: K) -> Index<K> { Index { items: {key: true} } }",
          "struct Index<Key> { items: dict<Key, bool> }",
        ],
      ),
    ] {
      if reversed {
        items.reverse();
      }
      package.sources.push(Source {
        path: format!("src/{name}.goo").into(),
        text: items.join("\n"),
      });
    }
    if reversed {
      package.sources.reverse();
    }
    package
  }
  let a = package(false);
  let b = package(true);
  assert!(artifacts(&a, &["check"]) == artifacts(&b, &["check"]));
  let contracts = a.check().unwrap().type_requirements;
  assert_eq!(contracts, b.check().unwrap().type_requirements);
  assert!(
    contracts
      .iter()
      .any(|c| c.name == "contains" && c.inferred == ["dict<T, bool>"])
  );
  for mut pkg in [a, b] {
    let file = pkg
      .sources
      .iter_mut()
      .find(|s| s.path.ends_with("main.goo"))
      .unwrap();
    file.text.push_str("\nfn bad() { contains([1]); }");
    let err = pkg.check().unwrap_err();
    assert!(err.message.contains("orderable scalar key"));
    assert!(pkg.render(&err).contains("dict<[i32], bool>"));
  }
}

#[test]
fn cursor_calls_agree_across_import_and_declaration_orders() {
  fn build(reversed: bool) -> Vec<Vec<u8>> {
    let mut package = Package::single("");
    package.sources.clear();
    let call = if reversed {
      "flat_map(source(), repeat)"
    } else {
      "source().flat_map(repeat)"
    };
    for (name, mut items) in [
      (
        "main",
        vec![
          "use rows::{source, repeat};",
          "use std::iter::{cursor, flat_map};",
          "fn main() { println(ids()); }",
          &format!("fn ids() -> [i32] {{ [v for v in {call}] }}"),
          "#[test] fn check() { assert(ids() == [1, 1, 2, 2]); }",
        ],
      ),
      (
        "rows",
        vec![
          "use std::iter::{cursor, Iter};",
          "fn source() -> Iter<i32, i32> { [1,2].cursor() }",
          "fn repeat<T>(value: T) -> [T] { [value, value] }",
        ],
      ),
    ] {
      if reversed {
        items.reverse();
      }
      package.sources.push(Source {
        path: format!("src/{name}.goo").into(),
        text: items.join("\n"),
      });
    }
    if reversed {
      package.sources.reverse();
    }
    artifacts(&package, &["check"])
  }
  assert!(build(false) == build(true));
}

#[test]
fn byte_window_overloads_follow_the_import_in_any_order() {
  fn build(reversed: bool) -> Vec<Vec<u8>> {
    let mut package = Package::single("");
    package.sources.clear();
    for (name, mut items) in [
      (
        "main",
        vec![
          "use rows::{pack, select};",
          "fn main() { println(pack(b\"abc\", 2, 1), [1, 2].select(1)); }",
          "#[test] fn check() { assert(b\"abc\".select(2).len() == 2 && [1].pack(1, 1).1 == []); }",
        ],
      ),
      (
        "rows",
        vec!["pub use std::iter::{window_blocks as pack, windows as select};"],
      ),
    ] {
      if reversed {
        items.reverse();
      }
      package.sources.push(Source {
        path: format!("src/{name}.goo").into(),
        text: items.join("\n"),
      });
    }
    if reversed {
      package.sources.reverse();
    }
    artifacts(&package, &["check"])
  }
  assert!(build(false) == build(true));
}

#[test]
fn typed_python_bindings_keep_their_lexical_target_in_any_order() {
  fn build(reverse: bool) -> Vec<Vec<u8>> {
    let mut package = Package::single("");
    package.sources.clear();
    for (name, mut items) in [
      (
        "main",
        vec![
          "use ops::{power, root, try_root};",
          "use python::builtins as lib;",
          "fn count(xs: [float]) -> i32 = lib::len;",
          "fn has(x: Obj) -> bool { lib::type(x) is lib::list && x is (keep(x)) && 3 in x && seen(x) }",
          "fn seen((..prefix, last): Obj, first: Obj = prefix) -> bool { first is prefix && int(last) == 3 }",
          "use python::PyObject as Obj;",
          "fn keep(x: Obj) -> Obj { x }",
          "fn exponent(x: float) -> Obj { Obj::named_callback(power, exp: x) }",
          "fn main() { println(count([power(4.0)].map(root)), try_root(-1.0).is_err(), Obj::callback(root)(9.0), has(lib::list([3])), exponent(3.0)(n: 2.0)); }",
          "#[test] fn test_root() { assert(float(Obj::callback(root)(power(7.0))) == 7.0 && try_root(0.0).is_ok() && float(exponent(2.0)(3.0)) == 9.0); }",
        ],
      ),
      (
        "ops",
        vec![
          "fn root(lib: float) -> Number = lib::sqrt;",
          "fn try_root(lib: float) -> Result<Number, PyObject> = lib::sqrt;",
          "use python::PyObject;",
          "fn power(n: Number, exp: Number = 2.0) -> Number = lib::pow;",
          "type Number = float;",
          "use python::math as lib;",
        ],
      ),
    ] {
      if reverse {
        items.reverse();
      }
      package.sources.push(Source {
        path: format!("src/{name}.goo").into(),
        text: items.join("\n"),
      });
    }
    if reverse {
      package.sources.reverse();
    }
    let app = package
      .check()
      .unwrap_or_else(|e| panic!("{}", package.render(&e)));
    let suite = package.test_suite("").unwrap();
    assert_eq!(suite.names().collect::<Vec<_>>(), ["test_root"]);
    let mut files = vec![];
    for version in [
      python::Version::Py312,
      python::Version::Py313,
      python::Version::Py314,
    ] {
      files.push(python::emit_for(&app, version).unwrap());
      files.push(python::emit_tests(&suite, version).unwrap());
    }
    if std::env::var_os("GOO_TEST_NATIVE").is_some() && goolang::native::check_host().is_ok() {
      files.push(goolang::native::emit(&app).unwrap());
      files.push(std::fs::read(goolang::native::compile_tests(&suite).unwrap()).unwrap());
    }
    files
  }
  for (index, (first, reversed)) in build(false).iter().zip(build(true)).enumerate() {
    assert!(
      *first == reversed,
      "order changed typed Python artifact {index}"
    );
  }
}

#[test]
fn macro_expansion_order_preserves_capture_slots_and_every_artifact() {
  let mut package = Package::single("");
  // Move the closure's two expansion IDs across the boundary from
  // one decimal digit to two. Capture order must stay the same.
  package.sources = [
    (
      "model",
      r#"
      use tools::outer;
      pub fn make(n: i32) -> () => i32 { #outer(n) }
    "#,
    ),
    (
      "tools",
      r#"
      macro inner($e) { let n = 5; () => $e + n }
      macro outer($v) { let n = 3; #inner(n * $v) }
      macro one() { 1 }
    "#,
    ),
    (
      "main",
      r#"
      use tools::one;
      fn main() { println(model::make(2)()); }
      const A: i32 = #one() + #one() + #one() + #one() + #one() + #one() + #one() + #one();
      #[test] fn total() { assert(model::make(1)() == A); }
    "#,
    ),
  ]
  .into_iter()
  .map(|(name, source)| Source {
    path: format!("src/{name}.goo").into(),
    text: source.into(),
  })
  .collect();
  let before = artifacts(&package, &["total"]);
  package.sources.reverse();
  let after = artifacts(&package, &["total"]);
  for (i, (a, b)) in before.iter().zip(&after).enumerate() {
    assert!(a == b, "artifact {i} changed with source order");
  }
}

#[test]
fn protocols_compile_like_their_ordinary_methods_in_either_order() {
  let definitions = [
    "struct Item { n: i32 }",
    "impl Item { #[protocol(eq)] fn same(self, other: Self) -> bool { self.n == other.n } }",
    "impl Item { #[protocol(getitem)] fn at(self, i: i32) -> i32 { self.n * i } }",
    "impl Item { #[protocol(add)] fn plus(self, by: i32) -> Self { Self { n: self.n + by } } }",
  ];
  let callers = r#"
    fn result(n: i32) -> (i32, bool) {
      let value = Item { n };
      let other = value + 3;
      (other[2], value == other)
    }
    fn main() { println(result(4)); }
    #[test] fn two_calls() { assert(result(2) == (10, false)); }
  "#;
  let expected = artifacts(
    &Package::single(format!("{} {callers}", definitions.join(" "))),
    &["two_calls"],
  );
  let calls = callers
    .replace("value + 3", "value.plus(3)")
    .replace("other[2]", "other.at(2)")
    .replace("value == other", "value.same(other)");
  let reversed = definitions.into_iter().rev().collect::<Vec<_>>().join(" ");
  for body in [callers, &calls] {
    let actual = artifacts(
      &Package::single(format!("{body} {reversed}")),
      &["two_calls"],
    );
    for (i, (a, b)) in expected.iter().zip(&actual).enumerate() {
      assert!(a == b, "operator or order changed artifact {i}");
    }
  }
}

#[test]
fn permuting_declarations_preserves_every_artifact() {
  let mut items = [
    "fn main() { println(LABEL, total(), even(BASE)); }",
    "fn even(n: Count) -> bool { n == 0 || odd(n - 1) }",
    "pub const BASE: Score = START * 2;",
    "const START: Count = 3;",
    "type Score = Count;",
    "type Count = i32;",
    "type Value = str | Count;",
    "struct Boxed<T> { value: T }",
    "impl<T> Boxed<T> {
      fn make(value: T, f: (T) => T = Self::keep) -> Self { Self { value: f(value) } }
    }",
    "impl<U> Boxed<U> { fn keep(value: U) -> U { value } }",
    "impl<V> Boxed<V> { fn get(self) -> V { self.value } }",
    "impl Reading { fn from(value: Value) -> Self { Self::Present(Boxed::make(value)) } }",
    "struct Labelled<T> { name: str, entries: [T] }",
    "pub fn weighted(rows: [(Boxed<Count>, Count)]) -> Count {
      rows.fold(0, (sum, (Boxed { value }, times)) => sum + value * times)
    }",
    "pub fn row_total(n: Count) -> Count {
      range(n).zip(range(n)).enumerate().fold(0, (s, (i, pair @ (x, _))) => s + i + x + pair.1)
    }",
    "#[test] fn lambda_rows() {
      assert(weighted([(Boxed { value: BASE }, 2)]) == 12);
      assert(row_total(3) == 9);
    }",
    "pub fn reset(items: Labelled<Count>) -> Labelled<Count> {
      let empty = Labelled { entries: [], ..items };
      empty
    }",
    "enum Reading { Missing, Present(Boxed<Value>) }",
    r#"pub fn reading_code(x: Reading) -> i32 {
      match x {
        Reading::Present(Boxed { value: (n @ -1..=0: Count) }) => min(n, -1),
        Reading::Present(Boxed { value: (s: str) }) => score(s),
        Reading::Present(Boxed { value: (n @ (..-1 | 1..): Count) }) => score(n),
        Reading::Missing => 0,
      }
    }"#,
    "fn odd(n: Count) -> bool { n > 0 && even(n - 1) }",
    "multi fn score(s: str) -> Score { s.len() }
    multi fn score(n: Count) -> Score { n }",
    "fn points(v: Value) -> Score { match v { s: str => score(s), n: Count => score(n) } }",
    "impl Reading {
      fn weight(self) -> Score {
        match self {
          Self::Missing => 0,
          Self::Present(b) => { let get = b.get; points(get()) },
        }
      }
    }",
    r#"pub const LABEL: str = prefix.ljust(BASE) + chr(MOON);"#,
    r#"const MOON: i32 = "🌙".ord();"#,
    "pub fn next_char(s: str) -> str { chr(s.ord() + 1) }",
    r#"pub const HEADING: str = (prefix + "\t").expandtabs(START).upper() + chr(MOON);"#,
    "pub const HIGHEST: int = max(round(START), MAG, pow(START, -1, 7));",
    "pub fn peak(values: [str]) -> Option<str> { values.max_by(s => s.len()) }",
    "pub fn cycles(rows: [Labelled<Count>], n: Count) -> [Labelled<Count>] {
      rows * n + [Labelled { name: LABEL, entries: [] }]
    }",
    "pub fn ranked(values: [str]) -> [str] { values.sorted_by(s => s.len(), true) }",
    "pub fn ascending(values: [int]) -> [int] { sorted(values) }",
    "pub fn normalize(s: str) -> str { if s == HEADING { s.lower() } else { s.upper() } }",
    r#"const prefix: str = "total";"#,
    r#"pub fn total() -> Score {
      let bonus = BASE;
      let values: [Value] = [1, "ab"];
      values.map(v => Reading::from(v).weight() + bonus).sum()
    }"#,
    "#[test] fn totals() { assert(total() == 15 && number(None) == MAG && computed() == LABEL.len() && scaled() == 27); }",
    "#[test] fn even_zero() { assert(even(0) && fresh() == Checked::Ok([])); }",
    "fn unused<T>(v: T) -> T { v }",
    "fn identity<T>(x: T) -> T { x }",
    "fn new_page<T>(items: [T] = []) -> [T] { items }",
    "pub fn fresh() -> Checked<[int]> { identity(Checked::Ok(new_page())) }",
    "pub fn empty_reading() -> Option<Boxed<Value>> { Option::<Boxed<Value>>::None }",
    "pub fn pending() -> Maybe<Checked<[int]>> { Checked::Ok([]) }",
    r#"pub fn outcomes() -> [Checked<Count>] {
      let outcomes = [Result::Err(LABEL), Result::Ok(total())];
      outcomes
    }"#,
    "pub fn stock(labels: [str]) -> Option<[int]> {
      labels.try_map(key => inventory().get(key))
    }",
    "pub fn allocated(counts: [Checked<Count>]) -> Checked<Count> {
      counts.try_fold(0, (n, next) => Checked::Ok(n + next!))
    }",
    "pub fn batch(items: [Checked<Count>]) -> Checked<[Count]> { items.try_collect() }",
    "pub fn first_available(labels: [str]) -> Option<int> {
      let entries = inventory();
      labels.find_map(label => entries.get(label))
    }",
    "pub fn count_code(label: str) -> Result<str, Count> {
      lookup_pair(label).map(pair => str(pair.0 + pair.1)).map_err(e => e.len())
    }",
    "pub fn default_count(label: str) -> int {
      let item: Checked<int> = inventory().get(label).ok_or_else(() => label);
      item.unwrap_or_else(name => int(name.len()))
    }",
    "pub fn large_values() -> [int] { list::<int>([BASE + MAG, MAG]).map(identity::<int>) }",
    "pub fn checked_value() -> Checked<int> {
      'read: loop {
        for _ in range(BASE) {
          break 'read Checked::<int>::Ok(MAG.identity::<int>());
        }
        break Checked::Ok(0);
      }
    }",
    "pub const DECIMAL: float = float::fromhex((float(MAG.numerator).real / 2).hex());",
    r#"const MAG: int = int::from_bytes(int((2n ** 100 + START).hex(), 0).to_bytes(13, "little"), "little");"#,
    "pub const VECTOR: complex = complex(DECIMAL, -2.5);",
    r#"pub const RAW: bytes = bytes::fromhex(LABEL.encode().hex(" ", -2));"#,
    "pub const MISSING: NoneType = None;",
    "pub fn number(x: Maybe<int>) -> int { match x { None => MAG, v: int => v + MAG } }",
    "type Inventory = ByName<int>;",
    "type ByName<T> = dict<str, T>;",
    "type Pair<T> = (T, T);",
    "type Maybe<T> = T | None;",
    "type Checked<T> = Result<T, str>;",
    "pub fn units(input: Reading) -> int {
      match input {
        Reading::Present(b) if let s: str = b.get()
          && let Option::Some(n) = inventory().get(s) => n,
        _ => 0n,
      }
    }",
    "pub fn lookup_pair(label: str) -> Checked<Pair<int>> {
      if label.len() > 0 && let Option::Some(n) = inventory().get(label)
        && let pair @ [_, b] = [n, n + 1] {
        Checked::Ok((pair[0], b))
      } else {
        Checked::Err(label)
      }
    }",
    "pub fn inventory() -> Inventory { {LABEL: MAG, prefix: 0} }",
    "pub fn inventory_total() -> int { let mut total = 0n; for (_, n) in inventory().items() { total += n; } total }",
    "pub fn first_label() -> str { let Boxed { value: (label, _) } = Boxed { value: (LABEL, BASE) }; label }",
    r#"pub fn restock() -> Inventory {
      let mut counts = inventory();
      let mut amounts = [START, BASE];
      amounts[0] += BASE;
      counts[LABEL] += amounts[0];
      counts[HEADING] = MAG;
      counts
    }"#,
    "pub fn block_size() -> int {
      let mut counts = inventory();
      counts[prefix] = int(START);
      counts[prefix] **= BASE;
      let mut size = counts[prefix];
      size <<= BASE;
      size >>= START;
      size
    }",
    "pub fn initial_count() -> int { let Option::Some(n) = inventory().get(LABEL) else { return 0n; }; n }",
    r#"pub fn total_entries() -> int {
      let pairs = inventory().items();
      let mut total = 0n;
      let mut i = 0;
      while i < BASE && let Option::Some((_, count)) = pairs.get(i) && count >= 0 {
        i += 1;
        total += count;
      }
      total
    }"#,
    "pub fn tags() -> frozenset<str> { frozenset(inventory().keys()) }",
    "pub fn window() -> memoryview { memoryview(bytearray(RAW))[..] }",
    "pub fn steps() -> range { range(BASE, 0, -1) }",
    r#"pub fn packet() -> bytearray { b"goo".edit() }"#,
    "fn edit(xs: bytearray) -> bytearray { xs.with_byte(0, BASE) }",
    r#"pub fn describe(x: Reading) -> str { f"{x}" }"#,
    "pub fn same_reading(a: Reading, b: Reading) -> bool { a == b }",
    "pub fn same_numbers(xs: [i32]) -> bool { xs == multiples() && xs != [] }",
    r#"pub fn multiples() -> [i32] { [i * BASE for i in 0..total() if even(i)] }"#,
    r#"pub fn names() -> dict<str, int> {
      {k: n for k in inventory().keys() if let Option::Some(n) = inventory().get(k) && n > 0}
    }"#,
    r#"pub fn residues() -> set<i32> { {n % BASE for n in multiples()} }"#,
    r#"pub const BANNER: str = f"{LABEL!r} {BASE + 1}";"#,
    r#"pub const CODE: str = f"{LABEL:.5s} {BASE:#04x}";"#,
    r#"pub const SCALE: str = f"{DECIMAL:.3e} {START:+z.1%}";"#,
    r#"pub const PHASOR: str = f"{VECTOR:.2g}";"#,
    r#"pub fn summary() -> str { f"{BANNER} {{total={total()}}}" }"#,
    r#"pub fn words() -> str { "-".join(LABEL.strip().split()).replace("a", prefix) }"#,
    r#"pub fn fragments() -> [bytearray] { packet().split(RAW, BASE) }"#,
    r#"pub fn first_marker(s: str) -> Count { s.find(prefix, -BASE, None) }"#,
    r#"pub fn substitutions(s: str) -> str { s.replace(prefix, HEADING, BASE) }"#,
    r#"pub fn records(text: str) -> [(str, str, str)] {
      text.splitlines().map(row => row.rpartition(" "))
    }"#,
    r#"#[test] fn separators() {
      assert(records(LABEL) == [(prefix, " ", chr(MOON))]);
      assert(prefix.isalpha() && LABEL.isprintable() && !LABEL.isascii());
      assert(prefix.isidentifier() && !LABEL.isidentifier());
      assert(CODE == "total 0x06" && CODE == f"{prefix:<5s} {BASE:#04x}");
      assert(SCALE == "6.338e+29 +300.0%" && SCALE == f"{DECIMAL:.3e} {START:+z.1%}");
      assert(block_size() == (START ** BASE) << (BASE - START));
      assert(restock()[LABEL] == MAG + BASE + START && restock()[HEADING] == MAG);
      assert(PHASOR == "6.3e+29-2.5j" && PHASOR == f"{VECTOR:.2g}");
      assert(LABEL.enumerate(1).step_by(START).last() == Option::Some((BASE + 1, chr(MOON))));
      assert(range(BASE).reversed().step_by(START).sum() == 7);
      assert(units(Reading::Present(Boxed { value: LABEL })) == MAG);
      assert(prefix.istitle() == false && prefix.title().istitle());
      assert(HEADING.casefold() == LABEL && LABEL.swapcase() == HEADING);
      assert(RAW.capitalize().istitle() && window().islower());
      assert(RAW[..prefix.len()].isalpha() && !window().isalnum());
      assert(window().rsplit(RAW) == [b"", b""]);
      assert(window().partition(RAW).1 == RAW);
      assert(int::from_bytes(window()) == int::from_bytes(RAW));
      assert(int(bin(MAG), 2) == int(MAG.oct(), 8n));
      assert(prefix.center(BASE, ".") == "total." && str(BASE).zfill(START) == "006");
      assert((prefix + "\t").expandtabs(START) + chr(MOON) == LABEL);
      assert(MAG.as_integer_ratio() == (MAG.numerator, MAG.denominator));
      assert(divmod(MAG, START) == (floor_div(MAG, START), MAG % START));
      assert(float::fromhex(DECIMAL.hex()) == DECIMAL);
      assert(DECIMAL.round(START) == DECIMAL && round(MAG, None) == MAG);
      assert(DECIMAL.is_integer() && DECIMAL.as_integer_ratio().1 == 1n);
      assert(pow(START, -1, 7) == 5 && pow(MAG, 1, START) == MAG % START);
      assert(MAG.bit_length() == 101 && MAG.bit_count() == (START.bit_count() + 1));
      assert(bytearray::fromhex(window().hex(b" ", BASE)) == bytearray(RAW));
      assert(first_marker(prefix) == 0);
      assert(substitutions(prefix) == HEADING);
      assert(LABEL.startswith(("!", prefix), 0, None));
      assert(RAW.endswith((b"!", window())));
      assert(RAW.find(int(RAW[0])) == 0);
      assert(window().count(RAW[0]) == RAW.count(RAW[0]));
    }"#,
    "pub fn page(n: Count, skip: Count) -> Option<(Count, Count)> {
      range(n)[..].enumerate(BASE).drop(skip).reversed().take(BASE).last()
    }",
    "pub fn reversed_edges(xs: [Count]) -> Option<(Count, [Count], Count)> {
      let [a, ..items, b] = xs.reversed() else { return Option::None; };
      Option::Some((a, items, b))
    }",
    "pub fn compact(n: Count) -> int { range(n).reversed().sum(MAG) }",
    "pub fn aggregates(xs: [Count]) -> (bool, bool, int) { (any(xs), xs.all(), xs.sum(MAG)) }",
    "pub fn lookup(i: Count) -> Option<(str, Count)> { LABEL.zip(multiples()).reversed().get(i) }",
    "fn adjusted(n: Count, bonus: Count = BASE, f: (Count) => Count = x => x + bonus) -> Count { f(n) }",
    "pub fn scaled() -> Count { adjusted(total()) + adjusted(n: BASE, f: score_count) }",
    "fn score_count(n: Count) -> Count { score(n) }",
    "fn compute<T, U>(input: T, change: (T) => U) -> U { change(input) }",
    r#"pub fn computed() -> Count {
      compute(change: {
        let offset = BASE - 6;
        if offset > 0 { x => score(x) + offset } else { x => score(x) }
      }, input: LABEL)
    }"#,
    "pub fn recent() -> [(str, Count)] { LABEL.zip(multiples()).reversed() }",
    "pub fn numbered() -> [(Count, (str, Count))] { LABEL.zip(multiples()).enumerate(BASE) }",
  ];
  let tests = ["even_zero", "lambda_rows", "separators", "totals"];
  let expected = artifacts(&Package::single(items.join("\n")), &tests);
  let mut seed = 0x1467_d31d_u32;
  for round in 0..64 {
    for i in (1..items.len()).rev() {
      seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
      items.swap(i, (seed as usize) % (i + 1));
    }
    let mut package = Package::single("");
    package.sources = items
      .chunks(round % items.len() + 1)
      .enumerate()
      .map(|(i, group)| Source {
        path: format!("src/group{}/items{round}_{i}.goo", i % 3).into(),
        text: group.join("\n"),
      })
      .collect();
    layout::connect(&mut package.sources);
    package.sources.sort_by(|a, b| a.path.cmp(&b.path));
    if round % 2 == 1 {
      package.sources.reverse();
    }
    let got = artifacts(&package, &tests);
    assert_eq!(got.len(), expected.len());
    for (index, (a, b)) in expected.iter().zip(got).enumerate() {
      assert!(a == &b, "round {round} changed artifact {index}");
    }
  }
}

#[test]
fn relocating_and_reordering_a_shared_dependency_preserves_artifacts() {
  use std::fs;
  let mut expected = None;
  for round in 0..16 {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let package = |name: &str, deps: &[(&str, &str)], items: &[&str]| {
      let path = root.join(format!("v{round}-{name}"));
      fs::create_dir_all(path.join("src/nested")).unwrap();
      let mut deps = deps.to_vec();
      let mut items = items.to_owned();
      if round & 1 == 1 {
        deps.reverse();
      }
      if round & 2 != 0 {
        items.reverse();
      }
      let rotate = round % items.len();
      items.rotate_left(rotate);
      let mut manifest = format!("[package]\nname = '{name}'\n[dependencies]\n");
      for (key, target) in deps {
        manifest.push_str(&format!("{key} = {{ path = '../v{round}-{target}' }}\n"));
      }
      fs::write(path.join("Goo.toml"), manifest).unwrap();
      let mut files = Vec::new();
      for (i, part) in items.chunks(1 + round % 4).enumerate() {
        let folder = if (i + round) % 2 == 0 {
          "src"
        } else {
          "src/nested"
        };
        files.push(Source {
          path: format!("{folder}/s{i}.goo").into(),
          text: part.join("\n"),
        });
      }
      layout::connect(&mut files);
      for file in files {
        fs::write(path.join(file.path), file.text).unwrap();
      }
      path
    };
    package(
      "shared",
      &[],
      &[
        "pub struct Boxed<T> { value: T }",
        "impl<A> Boxed<A> { pub fn new(value: A) -> Self { Self::pack(value) } }",
        "impl<T> Boxed<T> { pub fn read(self) -> T { self.value } }",
        "impl<B> Boxed<B> { fn pack(value: B) -> Self { Self { value } } }",
        "pub fn new_box<T>(value: T, make: () => T = () => value) -> Boxed<T> { Boxed::new(make()) }",
        "pub fn page<T>(items: [T] = []) -> Boxed<[T]> { new_box(items) }",
        "pub const BASE: i32 = factor + 1;",
        "const factor: i32 = 40;",
        "#[test] fn private_test() { assert(false); }",
        "fn main() { println(3); }",
      ],
    );
    package(
      "left",
      &[("lib", "shared")],
      &[
        "use lib::{new_box as wrap, page as init, Boxed, BASE};",
        "pub fn input(n: i32 = value()) -> Boxed<i32> {
          let empty: Boxed<[i32]> = init();
          let read = empty.read;
          wrap::<i32>(n + read().len())
        }",
        "fn value() -> i32 { BASE }",
      ],
    );
    package(
      "right",
      &[("data", "shared")],
      &[
        "use data::Boxed as Input;",
        "pub fn output(input: Input<i32>, fallback: i32 = value(0)) -> i32 {
          let values = [input].map((Input { value }) => value);
          let record = Input { value: Input::new(values[0]).read(), ..input };
          match record {
            Input { value: 0 | 1 } => fallback,
            Input { value: n } => value(n),
          }
        }",
        "fn value(n: i32) -> i32 { n + 1 }",
      ],
    );
    let app = package(
      "app",
      &[("right", "right"), ("left", "left")],
      &[
        "use right::output;",
        "use left::input;",
        "pub fn value() -> i32 { output(input: input()) }",
        "fn main() { println(value()); }",
        "#[test] fn answer() { assert(value() == 42); }",
      ],
    );
    let pkg = Package::load(app).unwrap();
    assert_eq!(pkg.dependency_count(), 3);
    let output = artifacts(&pkg, &["answer"]);
    if let Some(baseline) = &expected {
      assert!(
        baseline == &output,
        "package layout {round} changed the output"
      );
    } else {
      expected = Some(output);
    }
  }
}

#[test]
fn supplying_redundant_data_annotations_leaves_every_artifact_unchanged() {
  let cases = [
    ("[Option<i32>]", "[Option::None, Option::Some(7)]"),
    (
      "[Result<int, str>]",
      r#"[Result::Err("bad"), Result::Ok(42n)]"#,
    ),
    ("[[int]]", "[[], [1n]]"),
    ("dict<str, [int]>", r#"{"a": [], "b": [1n]}"#),
    (
      "Option<int>",
      "if n == 0 { Option::None } else { Option::Some(1n) }",
    ),
    (
      "Result<i32, str>",
      r#"match n { 0 => Result::Ok(n), _ => Result::Err("no") }"#,
    ),
    ("[Option<bytearray>]", "[Option::None, Option::Some(a)]"),
  ];
  let build = |annotate: bool| {
    let mut body = String::from("fn sample() { let n = 1; let a: bytearray = b\"ok\";\n");
    for (i, (ty, value)) in cases.iter().enumerate() {
      let hint = if annotate {
        format!(": {ty}")
      } else {
        String::new()
      };
      body.push_str(&format!("  let v{i}{hint} = {value}; println(v{i});\n"));
    }
    body.push_str("}\nfn main() { sample(); }\n#[test] fn inferred() { sample(); }");
    artifacts(&Package::single(body), &["inferred"])
  };
  let implicit = build(false);
  let explicit = build(true);
  for (i, (a, b)) in implicit.iter().zip(explicit).enumerate() {
    assert!(*a == b, "unexpected difference in artifact {i}");
  }
}

#[test]
fn redundant_argument_names_leave_every_artifact_unchanged() {
  let build = |body: &str| {
    let source = format!(
      "fn convert<T, U>(x: T, f: (T) => U) -> U {{ f(x) }}
      fn add(x: i32, y: i32) -> i32 {{ x + y }}
      pub fn example(n: i32) -> i32 {{ {body} }}
      fn main() {{ println(example(20)); }}
      #[test] fn answer() {{ assert(example(20) == 42); }}"
    );
    artifacts(&Package::single(source), &["answer"])
  };
  let positional = build("convert(n, v => add(v * 2, 2))");
  for call in [
    "convert(x: n, f: v => add(x: v * 2, y: 2))",
    "n.convert(f: v => add(v * 2, y: 2))",
    "n.convert(f: v => add(v * 2, y: 2))",
  ] {
    for (i, (a, b)) in positional.iter().zip(build(call)).enumerate() {
      assert!(*a == b, "unexpected difference in artifact {i} for {call}");
    }
  }
}

#[test]
fn word_defaults_and_redundant_arguments_have_the_same_artifacts() {
  let build = |arguments: &str| {
    let source = format!(
      "fn choose(x: i32, offset: i32 = 3, increment: bool = true) -> i32 {{
        if increment {{ x + offset }} else {{ x }}
      }}
      pub fn example(v: i32) -> i32 {{ choose(v{arguments}) }}
      fn main() {{ println(example(39)); }}
      #[test] fn answer() {{ assert(example(39) == 42); }}"
    );
    artifacts(&Package::single(source), &["answer"])
  };
  let omitted = build("");
  for (i, (a, b)) in omitted.iter().zip(build(", 3, true")).enumerate() {
    assert!(*a == b, "unexpected difference in artifact {i}");
  }
}

#[test]
fn explicit_and_inferred_callback_parameters_emit_identical_artifacts() {
  let build = |i32_type: &str| {
    let source = format!(
      "fn apply<T, U>(input: T, f: (T) => U) -> U {{ f(input) }}
      fn select<A, B, C>(a: A, f: (A, B) => C, b: B) -> C {{ f(a, b) }}
      pub fn sample(n: i32) -> i32 {{
        let xs = [n].map({{ let delta = 2; (x{i32_type}) => x + delta }});
        let y = apply(f: match n {{
          1 => (x{i32_type}) => -x,
          _ => (x{i32_type}) => x,
        }}, input: xs[0]);
        select(y, (x{i32_type}, flag: bool) => if flag {{ x }} else {{ n }}, true)
      }}
      fn main() {{ println(sample(40)); }}
      #[test] fn answer() {{ assert(sample(40) == 42 && sample(1) == -3); }}"
    );
    artifacts(&Package::single(source), &["answer"])
  };
  for (i, (a, b)) in build(": i32").into_iter().zip(build("")).enumerate() {
    assert!(a == b, "unexpected difference in artifact {i}");
  }
}

#[test]
fn a_pure_record_update_emits_the_same_artifacts_as_explicit_fields() {
  let build = |fields: &str| {
    let source = format!(
      "struct Point<T> {{ x: T, y: T, label: str }}
      pub fn move_to(p: Point<i32>, x: i32) -> Point<i32> {{ Point {{ x, {fields} }} }}
      fn main() {{ println(move_to(Point {{ x: 0, y: 3, label: \"p\" }}, 5)); }}
      #[test] fn coordinates() {{
        let p = Point {{ x: 1, y: 2, label: \"a\" }};
        assert(move_to(p, 8).y == 2);
      }}"
    );
    artifacts(&Package::single(source), &["coordinates"])
  };
  let explicit = build("y: p.y, label: p.label");
  for (i, (a, b)) in explicit.into_iter().zip(build("..p")).enumerate() {
    assert!(a == b, "unexpected difference in artifact {i}");
  }
}

#[test]
fn result_inference_erases_to_explicit_specializations() {
  let build = |integer: &str, buffer: &str, conversion: &str| {
    let source = format!(
      r#"
      fn page<T>(xs: [T] = []) -> [T] {{ xs }}
      fn keep<A>(value: A) -> A {{ value }}
      fn apply<A, B>(value: A, f: (A) => B) -> B {{ f(value) }}
      pub fn data() -> [bytearray] {{ page{buffer}([b"goo"]) }}
      pub fn sample(n: i32) -> [int] {{
        let large: int = apply{conversion}(f: x => 1 << x, value: n);
        let xs: [int] = page{integer}() + page{integer}(xs: []);
        xs + [large, keep{integer}(2)]
      }}
      fn main() {{ println(sample(70), data()); }}
      #[test] fn generated() {{
        assert(sample(3) == [8n, 2n]);
        assert(data()[0].decode() == "goo");
      }}
      "#
    );
    artifacts(&Package::single(source), &["generated"])
  };
  let inferred = build("", "", "");
  let explicit = build("::<int>", "::<bytearray>", "::<i32, int>");
  for (i, (a, b)) in inferred.iter().zip(explicit).enumerate() {
    assert!(*a == b, "result inference changed artifact {i}");
  }
}

#[test]
fn parameter_patterns_match_local_bindings_in_every_format() {
  let build = |map: &str, fold: &str| {
    let source = format!(
      "struct Item {{ value: i32, price: i32 }}
      pub fn sample(n: i32) -> i32 {{
        let rows = [(Item {{ value: 2, price: 3 }}, 5), (Item {{ value: 7, price: 1 }}, 4)];
        let scores = rows.map({map});
        scores.fold((0, 0), {fold}).0
      }}
      fn main() {{ println(sample(3)); }}
      #[test] fn total() {{ assert(sample(3) == 28); }}"
    );
    artifacts(&Package::single(source), &["total"])
  };
  let patterned = build(
    "((Item { value, price: k }, qty)) => (value * k + n, qty)",
    "((total, count), (v, qty)) => (total + v + qty, count + 1)",
  );
  let named = build(
    "row => { let (Item { value, price: k }, qty) = row; (value * k + n, qty) }",
    "(state, row) => {
      let (total, count) = state;
      let (v, qty) = row;
      (total + v + qty, count + 1)
    }",
  );
  for (i, (left, right)) in patterned.iter().zip(named).enumerate() {
    assert!(
      *left == right,
      "lambda parameter pattern changed artifact {i}"
    );
  }
}

#[test]
fn receiver_calls_emit_the_same_artifacts_as_qualified_calls() {
  let build = |body: &str| {
    let source = format!(
      "
      impl<T> Cell<T> {{
        fn change<U>(self, f: (T) => U, value: T = self.value) -> Cell<U> {{
          Cell {{ value: f(value) }}
        }}
        fn read(self) -> T {{ self.value }}
      }}
      struct Cell<T> {{ value: T }}
      pub fn work(n: i32) -> i32 {{
        let cell = Cell {{ value: n }};
        {body}
      }}
      fn main() {{ println(work(21)); }}
      #[test] fn answer() {{ assert(work(21) == 42); }}
      "
    );
    artifacts(&Package::single(source), &["answer"])
  };
  let dot = build("cell.change(f: x => x * 2).read()");
  let qualified = build("Cell::read(Cell::<i32>::change::<i32>(cell, x => x * 2))");
  let direct = build("read(change(cell, f: x => x * 2))");
  let mixed = build("read(cell.change::<i32>(f: x => x * 2))");
  for (form, actual) in [("dot", dot), ("direct", direct), ("mixed", mixed)] {
    for (i, (a, b)) in actual.iter().zip(&qualified).enumerate() {
      assert!(a == b, "{form} call differs in artifact {i}");
    }
  }
}

#[test]
fn loop_labels_disappear_after_target_resolution() {
  let build = |body: &str| {
    let source = format!(
      "pub fn work(n: i32) -> i32 {{ {body} }}
      fn main() {{ println(work(4)); }}
      #[test] fn answer() {{ assert(work(4) == 3); }}"
    );
    artifacts(&Package::single(source), &["answer"])
  };
  let search = "
    'scan: loop {
      for i in 0..n {
        if i == 3 { break 'scan i; }
      }
      break -1;
    }";
  for (a, b) in [
    (build(search), build(&search.replace("'scan", "'查找"))),
    (
      build("let mut i = n; loop { i -= 1; if i > 3 { continue; } break i; }"),
      build("let mut i = n; 'step: loop { i -= 1; if i > 3 { continue 'step; } break 'step i; }"),
    ),
  ] {
    for (i, (left, right)) in a.iter().zip(b).enumerate() {
      assert!(*left == right, "loop label changed artifact {i}");
    }
  }
}

#[test]
fn closing_generic_angles_preserve_adjacent_comparisons_guards_and_match_arrows() {
  let build = |gap: &str| {
    let mut source = String::new();
    for depth in 1..=6 {
      let ty = format!("{}i32{}", "list<".repeat(depth), ">".repeat(depth));
      let value = format!("{}7{}", "[".repeat(depth), "]".repeat(depth));
      source.push_str(&format!(
        r#"
        pub fn check_{depth}() -> str {{
          let data: {ty}{gap}={value};
          let subject: str | {ty}{gap}=data;
          assert(subject is {ty}{gap}==true);
          let label = f"{{if let v: {ty}{gap}=subject {{ 1 }} else {{ 0 }}:04d}}";
          match subject {{
            item: {ty}{gap}=> label,
            _: str => "missing",
          }}
        }}
        "#
      ));
    }
    source.push_str(
      r#"
      fn main() { println(check_1(), check_2()); }
      #[test] fn boundary() { assert(check_1() == "0001" && check_2() == "0001"); }
      "#,
    );
    artifacts(&Package::single(source), &["boundary"])
  };
  let compact = build("");
  let spaced = build(" ");
  for (i, (a, b)) in compact.iter().zip(&spaced).enumerate() {
    assert!(a == b, "angle spacing changed artifact {i}");
  }
}

#[test]
fn nested_type_and_module_paths_are_independent_of_file_order() {
  let mut pkg = Package::single(
    "fn main() { println(value()); }
    fn value() -> i32 {
      let point = math::model::Point::new(40);
      math::model::Point::read(point) + package::math::model::Point::read()
    }
    #[test] fn answer() { assert(value() == 42); }",
  );
  for (path, text) in [
    ("math/model.goo", "struct Point { x: i32 }"),
    (
      "math/methods.goo",
      "impl math::model::Point {
        fn new(x: i32) -> Self { Self { x } }
        fn read(self) -> i32 { self.x }
      }",
    ),
    ("math/model/Point.goo", "fn read() -> i32 { 2 }"),
  ] {
    pkg.sources.push(Source {
      path: path.into(),
      text: text.into(),
    });
  }
  let expected = artifacts(&pkg, &["answer"]);
  for _ in 0..4 {
    pkg.sources.rotate_left(1);
    for (i, actual) in artifacts(&pkg, &["answer"]).iter().enumerate() {
      assert!(actual == &expected[i], "changed artifact {i}");
    }
  }
}

#[test]
fn imported_slice_edits_have_the_same_artifacts_in_either_call_syntax() {
  let mut edits = [
    "fn replace<T>(xs: [T], value: T) -> [T] {
      let mut result = xs;
      result[1..] = [value];
      result
    }",
    "fn prefix(data: bytearray, first: memoryview) -> bytearray {
      let mut next = data;
      next[..0] = first;
      next
    }",
  ];
  let build = |items: &[&str], lists: &str, buffers: &str| {
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(answer()); }}
      fn answer() -> str {{
        let data: bytearray = b"ea";
        let first = memoryview(b"t");
        let names = ["a", "b"];
        let word = {buffers};
        let changed = {lists};
        changed[1]
      }}
      #[test] fn spelling() {{ assert(answer() == "tea"); }}
      use edits::{{replace, prefix}};
      "#
    ));
    pkg.sources.push(Source {
      path: "edits.goo".into(),
      text: items.join("\n"),
    });
    pkg
  };
  let a = build(
    &edits,
    "replace(names, word.decode())",
    "prefix(data, first)",
  );
  edits.reverse();
  let mut b = build(&edits, "names.replace(word.decode())", "data.prefix(first)");
  b.sources.reverse();
  let left = artifacts(&a, &["spelling"]);
  let right = artifacts(&b, &["spelling"]);
  for (i, (a, b)) in left.iter().zip(right).enumerate() {
    assert!(*a == b, "call syntax or file order changed artifact {i}");
  }
}

#[test]
fn a_sibling_method_cannot_remove_context_from_an_imported_call() {
  let build = |invocation: &str, extra: &str| {
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(drink()); }}
      fn drink() -> str {{
        let n = 2;
        {invocation}
      }}
      #[test] fn order() {{ assert(drink() == "tea"); }}
      use menu::first as serve;
      "#
    ));
    for (path, text) in [
      (
        "menu.goo",
        "fn first(lines: [bytearray]) -> str { lines[0].decode() }",
      ),
      ("other.goo", extra),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let direct = r#"serve({ [b"tea" for _ in range(n)] })"#;
  let dot = r#"{ [b"tea" for _ in range(n)] }.serve()"#;
  let extra = r#"
    struct Book {}
    impl Book { fn serve(self) -> i32 { 0 } }
    fn serve(values: [bytes]) -> str { "wrong" }
  "#;
  let expected = artifacts(&build(direct, "struct Book {}"), &["order"]);
  for call in [direct, dot] {
    let mut pkg = build(call, extra);
    for _ in 0..3 {
      pkg.sources.rotate_left(1);
      for (i, result) in artifacts(&pkg, &["order"]).iter().enumerate() {
        assert!(result == &expected[i], "{call} changed artifact {i}");
      }
    }
  }
}

#[test]
fn only_reachable_namesakes_can_qualify_private_function_labels() {
  let mut pkg = Package::single(
    r#"
    use scores::{Card, points};
    pub fn start() -> i32 { points(20) }
    fn total() -> i32 { points(Card { value: 1 }.next()) + start() }
    fn main() { println(total()); }
    #[test] fn count() { assert(total() == 24); }
    "#,
  );
  pkg.sources.push(Source {
    path: "scores.goo".into(),
    text: r#"
      struct Card { value: i32 }
      impl Card { fn next(self) -> i32 { self.value + 1 } }
      multi fn points(n: i32) -> i32 { n + 1 }
      multi fn points(n: str) -> i32 { n.len() }
    "#
    .into(),
  });
  let baseline = artifacts(&pkg, &["count"]);
  pkg.sources.push(Source {
    path: "notes.goo".into(),
    text: r#"
      fn points(n: bool) -> i32 { if n { 1 } else { 0 } }
      fn total() -> i32 { 0 }
      fn start() -> str { "open" }
      struct Card {}
      impl Card { fn next(self) {} }
      const main: i32 = 1;
    "#
    .into(),
  });
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    for (i, bytes) in artifacts(&pkg, &["count"]).iter().enumerate() {
      assert!(bytes == &baseline[i], "artifact {i}");
    }
  }

  let mut both = Package::single(
    r#"
    fn main() { println(scores::points(1), scores::points("a"), notes::points(true)); }
    "#,
  );
  both.sources.extend(
    pkg
      .sources
      .into_iter()
      .filter(|s| s.path != std::path::Path::new("main.goo")),
  );
  let p = both.check().unwrap();
  let labels: Vec<_> = p.functions.iter().map(|f| f.name.as_str()).collect();
  assert_eq!(
    labels,
    ["main", "notes::points", "scores::points", "scores::points"]
  );
}

#[test]
fn linking_a_filtered_test_keeps_its_qualified_name() {
  let mut pkg = Package::single("#[test] fn scoring() {}");
  pkg.sources.push(Source {
    path: "other.goo".into(),
    text: "#[test] fn scoring() {}".into(),
  });
  let filtered = pkg.test_suite("other::scoring").unwrap();
  assert_eq!(filtered.names().collect::<Vec<_>>(), ["other::scoring"]);
}

#[test]
fn unreachable_declarations_cannot_renumber_live_helpers() {
  let mut pkg = Package::single(
    "
    struct Score { marks: [i32] }

    impl Score {
      fn points(self, n: i32) -> i32 { self.marks.sum() + n }
    }

    fn adjust(score: Score, change: (i32) => i32 = x => x + 1) -> i32 {
      let f = score.points;
      change(f(0))
    }

    fn total() -> i32 {
      let score = Score { marks: [20, 21] };
      let same = score == Score { marks: [20, 21] };
      let wide = range(0, 3).sum(0n);
      let next = (n: i32) => n - 3;
      println(score, same, wide);
      next(adjust(score)) + i32(wide)
    }

    fn main() { println(total()); }

    #[test]
    fn answer() { assert(total() == 42); }
    ",
  );
  let expected = artifacts(&pkg, &["answer"]);

  // The checker visits account before adjust and total. It requests shared
  // helpers in a different order and creates defaults and a lambda of its own.
  pkg.sources.push(Source {
    path: "aaa.goo".into(),
    text: "
    use main::Score;
    fn account(score: Score, initial: int = 1n) {
      let read = score.points;
      let double = (n: i32) => n * 2;
      println(double(read(1)), range(10).sum(initial), score, score == score);
    }

    struct Extra {}
    impl Extra {
      fn points(self, n: i32) -> i32 { n }
    }
    "
    .into(),
  });
  for _ in 0..2 {
    pkg.sources.reverse();
    for (i, file) in artifacts(&pkg, &["answer"]).iter().enumerate() {
      assert!(file == &expected[i], "dead code changed artifact {i}");
    }
  }
}

#[test]
fn value_search_respects_imports_and_call_spelling_in_every_format() {
  let build = |body: &str, other: &str| {
    let mut pkg = Package::single(format!(
      r#"
      use timetable::count as minutes;
      fn main() {{ println(board()); }}
      fn board() -> (i32, i32, i32, i32) {{
        let xs = ["A", "B", "A"];
        let times = range(10, 40, 5);
        {body}
      }}
      #[test] fn arrivals() {{ assert(board() == (2, 10, 1, 1)); }}
      "#
    ));
    for (path, text) in [
      ("nearby.goo", other),
      (
        "timetable.goo",
        "fn count(n: i32, step: i32 = 5) -> i32 { n * step }",
      ),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let direct = r#"
    (count(xs, "A"), minutes(index(xs, "A", 1)),
      index(times.reversed().step_by(2), 25), count(zip(xs, times), ("A", 20)))
  "#;
  let dot = r#"
    (xs.count("A"), xs.index("A", 1).minutes(),
      times.reversed().step_by(2).index(25), xs.zip(times).count(("A", 20)))
  "#;
  let other = r#"
    use timetable::count;
    struct Point {}
    impl Point {
      fn count(self) -> i32 { 99 }
      fn index(self) -> i32 { 100 }
    }
    fn index(s: str, x: str) -> i32 { count(8) }
  "#;
  let expected = artifacts(&build(direct, ""), &["arrivals"]);
  for body in [direct, dot] {
    let mut pkg = build(body, other);
    for _ in 0..3 {
      pkg.sources.rotate_left(1);
      for (i, file) in artifacts(&pkg, &["arrivals"]).iter().enumerate() {
        assert!(file == &expected[i], "search changed artifact {i}");
      }
    }
  }
}

#[test]
fn block_imports_preserve_every_artifact_across_source_and_use_order() {
  let build = |early: &str, late: &str, body: &str| {
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(board()); }}
      #[test] fn offsets() {{ assert(board() == (16, 11, 6, 99)); }}
      fn board() -> (i32, i32, i32, i32) {{
        {early}
        let n = Point::value();
        let f = (x: i32) => {{
          let y = x.adjust();
          use west::add as adjust;
          y
        }};
        let z = {{ use north::add as adjust; n.adjust() }};
        let result = {body};
        {late}
        result
      }}
      "#
    ));
    for (path, text) in [
      ("west.goo", "fn add(n: i32) -> i32 { n + 1 }"),
      ("north.goo", "fn add(n: i32) -> i32 { n + 6 }"),
      ("Point.goo", "fn value() -> i32 { 99 }"),
      (
        "model.goo",
        "struct Row {} impl Row { fn value() -> i32 { 10 } }",
      ),
      (
        "east.goo",
        "fn sub(n: i32, by: i32 = 4) -> i32 { n - by } const unused: i32 = 6;",
      ),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let early = "use model::Row as Point; use east::sub as adjust;";
  let late = "use east::{unused, sub as adjust}; use model::Row as Point;";
  let direct = "(z, f(n), adjust(n), package::Point::value())";
  let dot = "(z, n.f(), n.adjust(), package::Point::value())";
  let expected = artifacts(&build(early, "", direct), &["offsets"]);
  for (first, last) in [(early, ""), ("", late)] {
    for spelling in [direct, dot] {
      let mut pkg = build(first, last, spelling);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, file) in artifacts(&pkg, &["offsets"]).iter().enumerate() {
          assert!(file == &expected[i], "block import changed artifact {i}");
        }
      }
    }
  }
}

#[test]
fn translation_tables_and_helpers_follow_imports_and_reachable_calls() {
  let build = |first: &str, second: &str, action: &str| {
    let mut pkg = Package::single(format!(
      r#"
      use aliases::Raw;
      fn main() {{ println(render(), LABEL); }}
      #[test] fn clean() {{ assert(render() == ("ba", "A", b"bc")); }}
      fn render() -> (str, str, bytes) {{
        let table = Word::maketrans("ab", "ba", "!");
        let bytes = Raw::maketrans(b"ab", b"bc");
        let label = {{ use local::badge as translate; {action} }};
        ({first}, label, {second})
      }}
      const LABEL: bytes = b"a".translate(CODE);
      use aliases::Word;
      const CODE: bytes = Raw::maketrans(b"a", b"b");
      "#
    ));
    for (path, text) in [
      ("aliases.goo", "type Raw = bytes; type Word = str;"),
      ("other.goo", "fn translate(x: i32) -> i32 { x }"),
      ("local.goo", r#"fn badge(s: str) -> str { s.upper() }"#),
      (
        "model.goo",
        "struct Tag {} impl Tag { fn translate(self) {} }",
      ),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let direct = || {
    build(
      r#"translate("ab!", table)"#,
      r#"translate(b"ab", bytes)"#,
      r#"translate("a")"#,
    )
  };
  let dot = build(
    r#""ab!".translate(table)"#,
    r#"b"ab".translate(bytes)"#,
    r#""a".translate()"#,
  );
  let expected = artifacts(&direct(), &["clean"]);
  for mut pkg in [dot, direct()] {
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, file) in artifacts(&pkg, &["clean"]).iter().enumerate() {
        assert!(file == &expected[i], "translation changed artifact {i}");
      }
    }
  }
}

#[test]
fn get_default_keeps_both_spellings_identical_through_imports_and_methods() {
  let make = |values: &str, first: &str, second: &str| {
    let mut pkg = Package::single(format!(
      r#"
      use model::Score;
      fn main() {{ println(scores()); }}
      #[test] fn points() {{ assert(scores() == (8, 9, 11, 12)); }}
      fn scores() -> (i32, i32, i32, i32) {{
        let board = {{"A": Score {{ n: 8 }}}};
        let absent = Score {{ n: 9 }};
        let points = {values};
        let a = {first};
        let b = {{
          use bonus::extra as get;
          {second}
        }};
        (points.0, points.1, a, b)
      }}
      "#
    ));
    for (path, text) in [
      (
        "model.goo",
        "struct Score { n: i32 } impl Score { fn get(self) -> i32 { self.n } }",
      ),
      (
        "other.goo",
        "fn get(n: i32, k: i32, alt: i32) -> i32 { alt }",
      ),
      (
        "bonus.goo",
        "fn extra(xs: [i32], k: i32, d: i32) -> i32 { xs.get(k, d) + 1 }",
      ),
      ("unused.goo", "struct Tool { get: (str) => i32 }"),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let direct = make(
    r#"(get(get(board, "A", absent)), get(get(board, "B", absent)))"#,
    "get(zip([], [true]), 0, (11, false)).0",
    "get([], 3, 11)",
  );
  let dot = make(
    r#"(board.get("A", absent).get(), board.get("B", absent).get())"#,
    "zip([], [true]).get(0, (11, false)).0",
    "[].get(3, 11)",
  );
  let expected = artifacts(&direct, &["points"]);
  for mut pkg in [direct, dot] {
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, file) in artifacts(&pkg, &["points"]).iter().enumerate() {
        assert!(file == &expected[i], "get default changed artifact {i}");
      }
    }
  }
}

#[test]
fn module_aliases_emit_the_same_artifacts_as_direct_paths() {
  let build = |alias: &str, early: bool| {
    let (model, scores, file, block) = if alias.is_empty() {
      ("game::model", "game::scores", String::new(), String::new())
    } else {
      (
        alias,
        alias,
        format!("use mod game::model as {alias};"),
        format!("use mod game::scores as {alias};"),
      )
    };
    let (top, bottom, first, last) = if early {
      (&file[..], "", &block[..], "")
    } else {
      ("", &file[..], "", &block[..])
    };
    let mut pkg = Package::single(format!(
      r#"
      {top}
      fn main() {{ println(run()); }}
      #[test] fn tally() {{ assert(run() == (5, 8, 7, 6)); }}
      fn run() -> (i32, i32, i32, i32) {{
        let row: {model}::Row = {model}::Row::new(5);
        let doubled = {{
          {first}
          let n = {scores}::sum([2, 2]);
          {last}
          n
        }};
        let f = {model}::keep::<i32>;
        (sum(row), doubled, f({model}::STEP), [1, 2, 3].sum())
      }}
      {bottom}
      "#
    ));
    for (path, text) in [
      (
        "game/model.goo",
        r#"
        struct Row { n: i32 }
        impl Row {
          fn sum(self) -> i32 { self.n }
          fn new(n: i32) -> Self { Self { n } }
        }
        const STEP: i32 = 7;
        fn keep<T>(x: T) -> T { x }
        "#,
      ),
      (
        "game/scores.goo",
        "fn sum(xs: [i32]) -> i32 { xs.fold(0, (n, x) => n + 2 * x) }",
      ),
      ("api/Row.goo", "fn new(n: i32) -> i32 { n }"),
      ("api.goo", "const STEP: i32 = 30;"),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: text.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build("", true), &["tally"]);
  for alias in ["api", "模型"] {
    for early in [true, false] {
      let mut pkg = build(alias, early);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, file) in artifacts(&pkg, &["tally"]).iter().enumerate() {
          assert!(file == &expected[i], "alias {alias} changed artifact {i}");
        }
      }
    }
  }
}

#[test]
fn from_keys_uses_the_same_dictionary_code_through_aliases_and_owner_arguments() {
  let build = |owner: &str, call: &str, import: &str| {
    let mut main = format!(
      r#"
      fn main() {{ println(run()); }}
      #[test] fn score() {{ assert(run() == (10, 2)); }}
      fn run() -> (i32, i32) {{
        let offset = 7;
        let d: dict<str, (i32) => i32> = {owner}::fromkeys("aba", n => n + offset);
        let row = model::Ticket {{ value: d["a"](3) }};
        let tickets = dict::fromkeys(range(3), row);
        let t = tickets[1];
        ({call}, d.len())
      }}
      "#
    );
    main.push_str(import);
    let mut pkg = Package::single(main);
    for (path, source) in [
      (
        "model.goo",
        r#"
        struct Ticket { value: i32 }
        impl Ticket { fn fromkeys(self) -> i32 { self.value } }
        type Letters<V> = dict<str, V>;
        type Rules = Letters<(i32) => i32>;
        "#,
      ),
      (
        "other.goo",
        "fn fromkeys(t: model::Ticket) -> i32 { t.value + 1 }",
      ),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: source.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build("dict", "model::Ticket::fromkeys(t)", ""), &["score"]);
  for (owner, import) in [
    ("dict::<str, (i32) => i32>", ""),
    ("model::Rules", ""),
    ("Map", "use model::Letters as Map;"),
    ("m::Letters::<(i32) => i32>", "use mod model as m;"),
  ] {
    for call in ["fromkeys(t)", "t.fromkeys()"] {
      let mut pkg = build(owner, call, &format!("use other::fromkeys; {import}"));
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, file) in artifacts(&pkg, &["score"]).iter().enumerate() {
          assert!(
            file == &expected[i],
            "{owner} or {call} changed artifact {i}"
          );
        }
      }
    }
  }
}

#[test]
fn dictionary_projections_preserve_artifacts_through_spelling_and_result_hints() {
  let package = |items: &str, column: &str, score: &str| {
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(run()); }}
      #[test] fn projected() {{ assert(run() == 9); }}
      fn run() -> i32 {{
        let blank: [(str, [i32])] = {items};
        let n = blank.len() + 7;
        let callbacks: [(i32) => i32] = {column};
        let ticket = hall::Ticket {{ n: callbacks[0](2) }};
        {score}
      }}
      use mod seats as hall;
      use bonus::sum;
      "#
    ));
    for (path, source) in [
      (
        "seats.goo",
        r#"
        type Row<T> = dict<str, T>;
        struct Ticket { n: i32 }
        impl Ticket { fn sum(self) -> i32 { self.n } }
        "#,
      ),
      (
        "bonus.goo",
        r#"
        fn items() -> i32 { 2 }
        fn values() -> i32 { 5 }
        fn sum(t: seats::Ticket) -> i32 { t.n + 1 }
        "#,
      ),
    ] {
      pkg.sources.push(Source {
        path: path.into(),
        text: source.into(),
      });
    }
    pkg
  };
  let explicit = package(
    "dict::<str, [i32]>().items()",
    r#"dict::<str, (i32) => i32>::fromkeys("x", i => i + n).values()"#,
    "hall::Ticket::sum(ticket)",
  );
  let expected = artifacts(&explicit, &["projected"]);
  for (empty, column, score) in [
    (
      "dict().items()",
      r#"hall::Row::fromkeys("x", i => i + n).values()"#,
      "ticket.sum()",
    ),
    (
      "items({})",
      r#"values(dict::fromkeys("x", i => i + n))"#,
      "sum(ticket)",
    ),
    (
      "items(dict())",
      r#"values(hall::Row::fromkeys("x", i => i + n))"#,
      "ticket.sum()",
    ),
  ] {
    let mut pkg = package(empty, column, score);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, bytes) in artifacts(&pkg, &["projected"]).iter().enumerate() {
        assert!(
          bytes == &expected[i],
          "{empty} or {column} changed artifact {i}"
        );
      }
    }
  }
}

#[test]
fn set_relations_preserve_artifacts_through_method_selection_and_sibling_names() {
  let build = |dot: bool, explicit: bool, unrelated: bool| {
    let owner = if explicit { "set::<str>" } else { "set" };
    let call = if dot {
      format!("{owner}().issubset(names), mask.issuperset([1]), mask.isdisjoint(range(3))")
    } else {
      format!("issubset({owner}(), names), issuperset(mask, [1]), isdisjoint(mask, range(3))")
    };
    let score = match (explicit, dot) {
      (true, _) => "model::Rule::issubset(rule)",
      (false, true) => "rule.issubset()",
      _ => "issubset(rule)",
    };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(run()); }}
      #[test] fn policies() {{ assert(run() == (true, true, false, 3)); }}
      fn run() -> (bool, bool, bool, i32) {{
        let names = ["red"];
        let mask = frozenset([1, 2]);
        let rule = model::Rule {{ n: 3 }};
        ({call}, {score})
      }}
      "#
    ));
    pkg.sources.push(Source {
      path: "model.goo".into(),
      text: "struct Rule { n: i32 } impl Rule { fn issubset(self) -> i32 { self.n } }".into(),
    });
    if unrelated {
      pkg.sources.push(Source {
        path: "other.goo".into(),
        text: r#"
          fn issuperset(n: i32) -> i32 { n }
          struct Test { isdisjoint: (str) => str }
          impl Test { fn issubset(self) -> bool { true } }
          fn issubset(rule: model::Rule) -> i32 { -1 }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["policies"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, bytes) in artifacts(&pkg, &["policies"]).iter().enumerate() {
          assert!(
            bytes == &expected[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn keyed_operators_preserve_artifacts_under_file_order_and_type_hints() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let (one, other, empty, array) = if explicit {
      (
        "1n",
        "frozenset::<int>",
        "dict::<int, bytearray>()",
        "bytearray(b\"x\")",
      )
    } else {
      ("1", "frozenset", "{}", "b\"x\"")
    };
    let invoke = |name: &str, arg: &str| {
      if dot {
        format!("({arg}).{name}()")
      } else {
        format!("{name}({arg})")
      }
    };
    let a = invoke("score", &format!("{{ {{{one},}} | choose(1) }}"));
    let b = invoke(
      "read",
      &format!("{{ {{1n: {array}}} | {{2: bytearray(b\"y\")}} }}"),
    );
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(run()); }}
      #[test] fn operators() {{ assert(run() == (2, 120, 3, 1)); }}
      fn run() -> (i32, i32, i32, i32) {{
        let mut ids: set<int> = {{3,}};
        ids |= {other}([{one}, 2]);
        let rows: dict<int, bytearray> = {empty} | {{{one}: {array}}};
        ({a}, {b}, ids.len(), rows.len())
      }}
      use ranking::{{score, read, choose}};
      "#
    ));
    pkg.sources.push(Source {
      path: "ranking.goo".into(),
      text: r#"
        fn score(xs: frozenset<int>) -> i32 { xs.len() }
        fn read(d: dict<int, bytearray>) -> i32 { d[1][0] }
        multi fn choose(n: i32) -> frozenset<int> { {2,} }
        multi fn choose(n: str) -> set<str> { {n,} }
      "#
      .into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "sibling.goo".into(),
        text: r#"
          fn score(x: str) -> i32 { -1 }
          struct Other {}
          impl Other {
            fn read(self) -> bool { true }
            fn score(self) -> i32 { 0 }
            fn choose(self) -> i32 { 42 }
          }
          struct Fields { score: () => int, read: () => int }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["operators"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, bytes) in artifacts(&pkg, &["operators"]).iter().enumerate() {
          assert!(
            bytes == &expected[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn binary_operators_keep_output_stable_across_imports_calls_and_file_order() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let byte = if explicit {
      "bytearray(b\"+\")"
    } else {
      "b\"+\""
    };
    let invoke = |expr: &str| {
      if dot {
        format!("({expr}).read()")
      } else {
        format!("read({expr})")
      }
    };
    let a = invoke(&format!("{{ {byte} + suffix(1) }}"));
    let b = invoke(&format!("loop {{ break 2 * {byte} + suffix(1); }}"));
    let c = invoke(&format!("{{ keep({byte} + suffix(1)) * 2 }}"));
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn buffers() {{ assert(build() == ("+go", "++go", "+go+go")); }}
      fn build() -> (str, str, str) {{
        let parts = ({a}, {b}, {c});
        use packet::decode as read;
        parts
      }}
      fn keep<T>(x: T) -> T {{ x }}
      use packet::suffix;
      "#
    ));
    pkg.sources.push(Source {
      path: "packet.goo".into(),
      text: r#"
        fn decode(x: bytearray) -> str { x.decode() }
        multi fn suffix(i: i32) -> memoryview { b".go".memoryview()[i..] }
        multi fn suffix(i: str) -> bytes { i.encode() }
      "#
      .into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "unrelated.goo".into(),
        text: r#"
          fn read(x: str) -> i32 { -1 }
          struct Test {}
          impl Test {
            fn keep(self) -> i32 { 0 }
            fn read(self) -> bool { true }
            fn suffix(self) -> i32 { 0 }
          }
          struct Other { read: () => str, keep: () => i32 }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["buffers"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, bytes) in artifacts(&pkg, &["buffers"]).iter().enumerate() {
          assert!(
            bytes == &expected[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn nominal_union_tags_keep_identity_and_binary_order_when_lookups_need_qualification() {
  use goolang::types::Ty;
  use std::collections::{BTreeMap, BTreeSet, HashSet};

  let mut pkg = Package::load("tests/fixtures/union_tags").unwrap();
  let noise = pkg
    .sources
    .iter()
    .position(|s| s.path.ends_with("noise.goo"))
    .unwrap();
  let unrelated = pkg.sources.remove(noise);
  let signatures = |pkg: &Package| {
    pkg
      .check()
      .unwrap_or_else(|err| panic!("{}", pkg.render(&err)))
      .functions
      .into_iter()
      .filter(|f| f.public)
      .map(|f| (f.name, (f.params, f.result)))
      .collect::<BTreeMap<_, _>>()
  };
  let expected = artifacts(&pkg, &["tags"]);
  let before = signatures(&pkg);
  assert_eq!(before["tagged"].1.to_string(), "Alpha | Beta");
  pkg.sources.push(unrelated);
  let after = signatures(&pkg);
  assert_eq!(before, after);
  assert_eq!(after["tagged"].1.to_string(), "zoo::Alpha | Beta");
  assert_eq!(after["event"].1.to_string(), "zoo::Cold | Warm");
  assert_eq!(after["foreign"].1.to_string(), "zoo::Alpha | kit::Alpha");
  assert_eq!(after["seats"].1.to_string(), "bank::Seat | zoo::Seat");
  assert_eq!(
    serde_json::to_value(&after["tagged"].1).unwrap(),
    serde_json::json!({"Union": [{"Struct": ["zoo::Alpha", []]}, {"Struct": ["Beta", []]}]})
  );

  // A set of the types from both builds collapses only references
  // to the same declaration. The imported Alpha and both Seats survive.
  let types = [&before, &after].into_iter().flat_map(|sigs| {
    ["tagged", "foreign", "seats"].into_iter().flat_map(|f| {
      let Ty::Union(types) = &sigs[f].1 else {
        panic!("expected union")
      };
      types
    })
  });
  assert_eq!(types.clone().collect::<HashSet<_>>().len(), 5);
  assert_eq!(types.collect::<BTreeSet<_>>().len(), 5);

  for alternate in [false, true] {
    if alternate {
      let api = pkg
        .sources
        .iter_mut()
        .find(|s| s.path.ends_with("api.goo"))
        .unwrap();
      api.text = api
        .text
        .replace("Local", "Resident")
        .replace("Guest", "Visitor")
        .replace("Beta | Resident", "Resident | Beta");
    }
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      assert_eq!(before, signatures(&pkg));
      for (i, bytes) in artifacts(&pkg, &["tags"]).iter().enumerate() {
        assert!(bytes == &expected[i], "artifact {i}, alternate {alternate}");
      }
    }
  }
}

#[test]
fn nominal_union_tags_reach_alias_expansions_collections_callbacks_and_overloads() {
  let mut pkg = Package::single(
    r#"
    struct A { n: i32 }
    struct A0 { n: i32 }
    type Row<T> = (i32, dict<str,[T]>);
    type Rows = Row<A0> | Row<A>;
    type Read = (() => A0) | (() => A);
    pub fn rows(first: bool) -> Rows {
      if first { (1, {"a": [A { n: 1 }]}) } else { (2, {"b": [A0 { n: 2 }]}) }
    }
    fn one() -> A { A { n: 1 } }
    fn two() -> A0 { A0 { n: 2 } }
    pub fn choose(first: bool) -> Read { if first { one } else { two } }
    multi fn value(x: A) -> i32 { x.n + 10 }
    multi fn value(x: A0) -> i32 { x.n + 20 }
    pub fn number(f: Read) -> i32 {
      if f is (() => A) { value(f()) } else { f().value() }
    }
    fn main() { println(rows(false), number(choose(true)), number(choose(false))); }
    #[test] fn ids() { assert(number(choose(true)) == 11 && number(choose(false)) == 22); }
    "#,
  );
  let expected = artifacts(&pkg, &["ids"]);
  for declaration in ["type A = bool;", "fn A() {}", "struct A {}", "enum A { X }"] {
    pkg.sources.push(Source {
      path: "zoo.goo".into(),
      text: declaration.into(),
    });
    pkg.sources.reverse();
    for (i, bytes) in artifacts(&pkg, &["ids"]).iter().enumerate() {
      assert!(bytes == &expected[i], "{declaration} changed artifact {i}");
    }
    pkg.sources.remove(0);
  }
}

#[test]
fn append_context_matches_explicit_types_in_both_call_forms_and_every_file_order() {
  let build = |dot: bool, typed: bool, extra: bool| {
    let invoke = |x: &str, name: &str, args: &str| {
      if dot {
        format!("({x}).{name}({args})")
      } else {
        format!("{name}({x}, {args})")
      }
    };
    let blank = if typed { "list::<int>()" } else { "[]" };
    let value = if typed { "2n" } else { "2" };
    let first = invoke(blank, "append", value);
    let numbers = invoke(&first, "append", value);
    let bytes = if typed {
      r#"bytearray(b"goo")"#
    } else {
      r#"b"goo""#
    };
    let word = invoke(&format!("keep({bytes})"), "append", "100");
    let title = invoke(&word, "with_byte", "0, 71");
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn updates() {{ assert(build() == (4n, "Good")); }}
      fn build() -> (int, str) {{
        let total = {numbers}.sum();
        use parts::add as sum;
        (total, {title}.decode())
      }}
      fn keep<T>(x: T) -> T {{ x }}
      "#
    ));
    pkg.sources.push(Source {
      path: "parts.goo".into(),
      text: "fn add(xs: [int]) -> int { sum(xs) }".into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "unrelated.goo".into(),
        text: r#"
          struct A {}
          impl A {
            fn append(self) -> bool { true }
            fn with_byte(self) -> bool { true }
            fn sum(self) -> bool { true }
          }
          struct B { append: () => str, with_byte: () => str }
          fn append(xs: [i32], y: i32) -> i32 { -1 }
          fn with_byte(x: bytes, i: i32, n: i32) -> str { "unused" }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["updates"]);
  for dot in [false, true] {
    for typed in [false, true] {
      let mut pkg = build(dot, typed, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, bytes) in artifacts(&pkg, &["updates"]).iter().enumerate() {
          assert!(
            bytes == &expected[i],
            "artifact {i}, dot {dot}, typed {typed}"
          );
        }
      }
    }
  }
}

#[test]
fn extend_infers_the_same_types_and_calls_through_aliases_in_every_file_order() {
  let build = |dot: bool, typed: bool, extra: bool| {
    let merge = |prefix: &str, arg: &str| {
      if dot {
        format!("({prefix}).extend({arg})")
      } else {
        format!("extend({prefix}, {arg})")
      }
    };
    let blank = if typed { "list::<int>()" } else { "[]" };
    let word = if typed {
      r#"bytearray(b"g")"#
    } else {
      r#"b"g""#
    };
    let first = merge(&format!("keep({blank})"), "numbers(3)");
    let total = merge(&first, if typed { "[2n]" } else { "[2]" });
    let line = merge(&format!("keep({word})"), "b\".oo\".memoryview()[1..]");
    let rows = merge("range(3).reversed()", "range(2)");
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn extra_rows() {{ assert(build() == (5n, "goo", [2, 1, 0, 0, 1])); }}
      fn build() -> (int, str, [i32]) {{
        let total = {total}.sum();
        use data::total as sum;
        (total, {line}.decode(), {rows})
      }}
      fn keep<T>(x: T) -> T {{ x }}
      use data::numbers;
      "#
    ));
    pkg.sources.push(Source {
      path: "data.goo".into(),
      text: r#"
        fn total(xs: [int]) -> int { xs.sum() }
        multi fn numbers(x: i32) -> [int] { [int(x)] }
        multi fn numbers(x: str) -> [str] { [x] }
      "#
      .into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "noise.goo".into(),
        text: r#"
          fn extend(xs: [i32], ys: range) -> bool { true }
          struct Card { extend: (str) => str }
          impl Card { fn sum(self) -> i32 { 9 } }
          struct Ticket {}
          impl Ticket {
            fn extend(self) -> str { "unused" }
            fn keep(self) -> i32 { 9 }
            fn numbers(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["extra_rows"]);
  for dot in [false, true] {
    for typed in [false, true] {
      let mut pkg = build(dot, typed, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, bytes) in artifacts(&pkg, &["extra_rows"]).iter().enumerate() {
          assert!(
            bytes == &expected[i],
            "artifact {i}, dot {dot}, typed {typed}"
          );
        }
      }
    }
  }
}

#[test]
fn checked_octets_resolve_the_same_declarations_before_and_after_reordering() {
  let build = |dot: bool, extra: bool| {
    let call = |name: &str, value: &str| {
      if dot {
        format!("({value}).{name}()")
      } else {
        format!("{name}({value})")
      }
    };
    let order = call("bytes", "codes");
    let bytes = call("bytearray", "range(4).reversed()");
    let typed = call("bytes", "set()");
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(output()); }}
      #[test] fn first_byte() {{ assert(output() == ("AB", "04020100", 0)); }}
      fn output() -> (str, str, i32) {{
        let codes = {{65n: true, 66: false}};
        let mut data = {bytes};
        data[0] = {{ let code = read("4"); code }};
        ({order}.decode(), data.hex(), {typed}.len())
      }}
      use parser::read;
      "#
    ));
    pkg.sources.push(Source {
      path: "parser.goo".into(),
      text: r#"
        multi fn read(raw: i32) -> i32 { raw }
        multi fn read(raw: str) -> int { int(raw) }
      "#
      .into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "noise.goo".into(),
        text: r#"
          fn read(raw: str) -> bool { false }
          struct Frame { bytes: (int) => str }
          impl Frame {
            fn read(self) -> int { 7 }
            fn bytearray(self) -> str { "unused" }
            fn reversed(self) -> i32 { 8 }
          }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, false), &["first_byte"]);
  for dot in [true, false] {
    let mut pkg = build(dot, true);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, bytes) in artifacts(&pkg, &["first_byte"]).iter().enumerate() {
        assert!(bytes == &expected[i], "artifact {i}, dot {dot}");
      }
    }
  }
}

#[test]
fn argument_context_emits_the_explicit_call_in_both_spellings_and_all_file_orders() {
  let build = |style: &str, sibling: bool| {
    let (items, selected, applied) = match style {
      "dot" => ("[].join([4])", "Slot::Blank.sum(9)", "(n => n + 1).run(5)"),
      "free" => ("join([], [4])", "sum(Slot::Blank, 9)", "run(n => n + 1, 5)"),
      "named" => (
        "join(a: [], b: [4])",
        "sum(Slot::Blank, other: 9)",
        "run(f: n => n + 1, x: 5)",
      ),
      _ => (
        "ops::merge::<i32>([], [4])",
        "Slot::<i32>::sum(Slot::Blank, 9)",
        "ops::invoke::<i32, i32>(n => n + 1, 5)",
      ),
    };
    let mut pkg = Package::single(format!(
      r#"
      use choices::Slot;
      use tools::merge as join;
      use mod tools as ops;
      fn main() {{ println(result()); }}
      #[test] fn values() {{ assert(result() == ([4], 9, 6)); }}
      fn result() -> ([i32], i32, i32) {{
        use tools::invoke as run;
        let values = {items};
        let value = {selected};
        let out = {applied};
        (values, value, out)
      }}
      fn sum(x: i32, y: i32) -> str {{ "not selected" }}
      "#
    ));
    pkg.sources.push(Source {
      path: "tools.goo".into(),
      text: "fn merge<T>(a: [T], b: [T]) -> [T] { a + b }
        fn invoke<T, U>(f: (T) => U, x: T) -> U { f(x) }"
        .into(),
    });
    pkg.sources.push(Source {
      path: "choices.goo".into(),
      text: "enum Slot<T> { Blank, Item(T) }
        impl<T> Slot<T> { fn sum(self, other: T) -> T { other } }"
        .into(),
    });
    if sibling {
      pkg.sources.push(Source {
        path: "unrelated.goo".into(),
        text: "struct Other {}
          impl Other {
            fn join(self) -> i32 { 1 }
            fn sum(self) -> i32 { 2 }
            fn run(self) -> i32 { 3 }
          }
          fn join(a: [int], b: [int]) -> int { 0 }"
          .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build("explicit", false), &["values"]);
  for style in ["dot", "free", "named", "explicit"] {
    let mut pkg = build(style, true);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, bytes) in artifacts(&pkg, &["values"]).iter().enumerate() {
        assert!(bytes == &expected[i], "artifact {i}, spelling {style}");
      }
    }
  }
}

#[test]
fn qualifying_a_missing_dependency_call_preserves_all_artifacts_after_reordering() {
  use std::fs;
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  for (file, text) in [
    (
      "Goo.toml",
      "[package]\nname='client'\n[dependencies]\nshop={path='dep'}",
    ),
    ("dep/Goo.toml", "[package]\nname='pricing'"),
    (
      "dep/src/package/rates.goo",
      "pub fn cost(x: i32) -> i32 { x * 3 }",
    ),
    (
      "dep/src/another.goo",
      "pub fn cost(x: i32) -> i32 { x * 4 }",
    ),
    ("src/main.goo", ""),
    ("src/rates.goo", "fn cost(x: i32) -> i32 { x * 5 }"),
    ("src/shop_rates.goo", "fn cost(x: i32) -> i32 { x * 6 }"),
  ] {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
  }
  let mut package = Package::load(root).unwrap();
  let body = r#"
    fn total() -> i32 { shop::package::rates::cost(3) + rates::cost(2) + shop_rates::cost(1) }
    fn main() { println(total()); }
    #[test] fn prices() { assert(total() == 25); }
  "#;
  let mut expected = None;
  for _ in 0..package.sources.len() {
    package.sources.rotate_left(1);
    let main = package
      .sources
      .iter()
      .position(|s| s.path.ends_with("main.goo"))
      .unwrap();
    package.sources[main].text = body.into();
    let err = package.check().unwrap_err();
    let import = "use mod shop::package::rates as shop_rates_2;";
    let qualified = "shop_rates_2::cost";
    assert_eq!(
      err.help,
      Some(format!("Add `{import}` and use `{qualified}` here.")),
      "{}",
      package.render(&err),
    );
    let text = &mut package.sources[main].text;
    text.replace_range(err.span.start..err.span.end, qualified);
    text.push_str(import);
    let fixed = artifacts(&package, &["prices"]);
    package.sources[main].text = format!(
      "use mod shop::package::rates as original; {}",
      body.replace("shop::package::rates::cost", "original::cost")
    );
    let reference = expected.get_or_insert_with(|| artifacts(&package, &["prices"]));
    assert!(&fixed == reference);
  }
}

#[test]
fn iterable_join_keeps_artifacts_across_calls_and_unrelated_files() {
  let build = |dot: bool, extra: bool| {
    let join = |sep: &str, parts: &str| {
      if dot {
        format!("{sep}.join({parts})")
      } else {
        format!("join({sep}, {parts})")
      }
    };
    let keys = join(r#""/""#, "route");
    let text = join(r#""·""#, "label");
    let body = join(r#"b":""#, r#"[code(3), code(true), code("ok")]"#);
    let custom = join("gate", "[]");
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(show()); }}
      #[test] fn route_label() {{ assert(show() == ("bay/oak", "N·2", "a:b:c", 7)); }}
      fn show() -> (str, str, str, i32) {{
        let route = {{"bay": 5, "oak": 8}};
        let label = "N2";
        let packet: bytearray = {body};
        let gate = Gate {{ number: 7 }};
        ({keys}, {text}, packet.decode(), {custom})
      }}
      use parts::{{code, Gate}};
      "#
    ));
    pkg.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        multi fn code(k: i32) -> bytes { b"a" }
        multi fn code(k: bool) -> bytearray { b"b" }
        multi fn code(k: str) -> memoryview { b"(c)".memoryview()[1..2] }
        struct Gate { number: i32 }
        impl Gate {
          fn join(self, tags: [str]) -> i32 { self.number + tags.len() }
        }
        fn join(gate: Gate, tags: [int]) -> i32 { 99 }
      "#
      .into(),
    });
    if extra {
      pkg.sources.push(Source {
        path: "other.goo".into(),
        text: r#"
          fn join(label: str, keys: dict<str, i32>) -> str { "unused" }
          fn code(n: i32) -> i32 { 0 }
          struct Gate { join: (str) => bool }
          impl Gate {
            fn join(self, input: bytes) -> bool { true }
          }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, false), &["route_label"]);
  for dot in [true, false] {
    let mut pkg = build(dot, true);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      for (i, file) in artifacts(&pkg, &["route_label"]).iter().enumerate() {
        assert!(file == &expected[i], "artifact {i}, dot {dot}");
      }
    }
  }
}

#[test]
fn binary_context_matches_explicit_arrays_in_both_call_forms_and_file_orders() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let raw = if explicit {
      r#"bytearray(b"goo")"#
    } else {
      r#"b"goo""#
    };
    let mut code = String::from("fn show() {\n");
    let methods = [
      ("upper", ""),
      ("lower", ""),
      ("capitalize", ""),
      ("title", ""),
      ("swapcase", ""),
      ("replace", r#"b"o", b"0""#),
      ("removeprefix", r#"b"go""#),
      ("removesuffix", r#"b"oo""#),
      ("strip", ""),
      ("lstrip", ""),
      ("rstrip", ""),
      ("ljust", r#"8, b".""#),
      ("rjust", r#"8, b".""#),
      ("center", r#"8, b".""#),
      ("zfill", "8"),
      ("expandtabs", "2"),
      ("translate", "None"),
      ("join", r#"[b"x", b"y"]"#),
      ("split", r#"b"o""#),
      ("rsplit", r#"b"o""#),
      ("splitlines", "true"),
      ("partition", r#"b"o""#),
      ("rpartition", r#"b"o""#),
      ("slice", ""),
    ];
    for (i, (name, args)) in methods.into_iter().enumerate() {
      let call = match name {
        "slice" => format!("{raw}[1..]"),
        _ if dot => format!("{raw}.{name}({args})"),
        _ if args.is_empty() => format!("{name}({raw})"),
        _ => format!("{name}({raw}, {args})"),
      };
      let (ty, projection) = match name {
        "split" | "rsplit" | "splitlines" => ("[bytearray]", "[0]"),
        "partition" | "rpartition" => ("(bytearray, bytearray, bytearray)", ".0"),
        _ => ("bytearray", ""),
      };
      code.push_str(&format!("  let v{i}: {ty} = {call}; println(v{i});\n"));
      if !projection.is_empty() {
        code.push_str(&format!(
          "  let f{i}: bytearray = {call}{projection}; println(f{i});\n"
        ));
      }
    }
    code.push_str("}\nfn main() { show(); }\n#[test] fn labels() { show(); }\n");
    let mut pkg = Package::single(code);
    if extra {
      pkg.sources.push(Source {
        path: "tickets.goo".into(),
        text: r#"
          fn split(ticket: i32) -> str { "none" }
          struct Ticket { upper: (str) => str }
          impl Ticket {
            fn split(self, places: [str]) -> i32 { places.len() }
            fn partition(self) -> str { "unused" }
          }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false, true, false), &["labels"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, file) in artifacts(&pkg, &["labels"]).iter().enumerate() {
          assert!(
            file == &expected[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn shared_parameters_preserve_method_and_function_artifacts_across_files() {
  let build = |style: &str, explicit: bool, reverse: bool| {
    let empty = if explicit { "list::<int>()" } else { "[]" };
    let extras = if explicit { "[3n, 5n]" } else { "[3, 5]" };
    let lambda = if explicit {
      "(n: int) => n + 2n"
    } else {
      "n => n + 2"
    };
    let sum = |extra: &str, code: &str| match style {
      "dot" => format!("cart.sum({extra}, {code})"),
      "qualified" => format!("Cart::sum(cart, {extra}, {code})"),
      _ => format!("sum(cart, {extra}, {code})"),
    };
    let first = sum(empty, "true");
    let second = sum(extras, r#""tea""#);
    let mut pkg = Package::single(format!(
      r#"
      use prices::{{Cart, change, sum}};
      fn main() {{ println(bill()); }}
      #[test] fn charges() {{ assert(bill() == (7n, 15n, 9n)); }}
      fn bill() -> (int, int, int) {{
        let cart = Cart {{ price: 7 }};
        ({first}, {second}, change(apply: {lambda}, code: "tea"))
      }}
      "#
    ));
    let mut methods = [
      "multi fn sum(self, items: [int], key: bool) -> int { items.fold(self.price, (x, y) => x + y) }",
      "multi fn sum(self, items: [int], key: str) -> int { items.fold(self.price, (x, y) => x + y) }",
    ];
    let mut functions = [
      "multi fn change(code: bool, apply: (int) => int) -> int { apply(0n) }",
      "multi fn change(apply: (int) => int, code: str) -> int { apply(7n) }",
    ];
    if reverse {
      methods.reverse();
      functions.reverse();
    }
    let members = methods.join("\n");
    let functions = functions.join("\n");
    pkg.sources.push(Source {
      path: "prices.goo".into(),
      text: format!(
        r#"
        struct Cart {{ price: int }}
        impl Cart {{ {members} }}
        fn sum(cart: Cart, rows: [str], key: bool) -> int {{ 0n }}
        {functions}
        "#
      ),
    });
    if reverse {
      pkg.sources.push(Source {
        path: "unused.goo".into(),
        text: r#"
          struct Cart { sum: ([str], str) => str }
          fn sum(rows: [str]) -> str { "unused" }
          impl Cart {
            fn change(self, f: (bool) => int) -> int { f(false) }
          }
        "#
        .into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build("qualified", true, false), &["charges"]);
  for style in ["ordinary", "dot", "qualified"] {
    for explicit in [true, false] {
      let mut pkg = build(style, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, file) in artifacts(&pkg, &["charges"]).iter().enumerate() {
          assert!(
            file == &expected[i],
            "artifact {i}, {style}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn shared_parameters_keep_typed_matches_and_union_injection_in_place() {
  let build = |other: &str| {
    Package::single(format!(
      r#"
      type Maybe = Option<int> | None;
      type Rates = [(int) => [int]];

      multi fn quote(k: i32, tax: Maybe, rates: Rates) -> [int] {{ rates[0](3n) }}
      multi fn quote(k: str, {other}) -> [int] {{ [] }}
      fn run(flag: bool) -> [int] {{
        quote(
          7,
          if flag {{ Option::None }} else {{ Option::Some(2147483647 + 1 + 0n) }},
          [(n: int) => match flag {{
            true => [],
            false => [2147483647 + 1 + 0n, n],
          }}],
        )
      }}
      fn main() {{ println(run(false)); }}
      #[test] fn first() {{ assert(run(true).len() == 0); }}
      "#
    ))
  };
  let independent = artifacts(&build("tax: bool, rates: str"), &["first"]);
  for (i, file) in artifacts(&build("tax: Maybe, rates: Rates"), &["first"])
    .iter()
    .enumerate()
  {
    assert!(file == &independent[i], "artifact {i}");
  }
}

#[test]
fn reexports_preserve_application_and_test_artifacts_across_file_orders() {
  let program = "
    fn main() { println(price()); }
    fn price() -> i32 {
      let x: Entry<i32> = Entry { value: START };
      let saved: Number = x;
      let step: (i32) => i32 = plus;
      let total = sum(saved) + x.sum() + prices::sum(x);
      let extra = [START].map(step)[0];
      total + extra + prices::sum(saved, fee: 4)
    }
    const START: i32 = OFFSET + 1;
    #[test] fn forwarding() { assert(price() == 22); }
    use prices::{Entry, Number, plus, sum, OFFSET};
  ";
  let definitions = [
    "pub struct Boxed<T> { value: T }",
    "pub type Amount = Boxed<i32>;",
    "pub const BASE: i32 = 2;",
    "pub fn increment(n: i32) -> i32 { n + 1 }",
    "pub fn delivery(x: Amount, fee: i32 = BASE) -> i32 { x.value + fee }",
  ];
  let direct = "source::{Boxed as Entry, Amount as Number, increment as plus,
    delivery as sum, BASE as OFFSET}";
  let build = |forward: bool, reverse: bool| {
    let mut sources = definitions;
    if reverse {
      sources.reverse();
    }
    let (main, owner) = if forward {
      (program.to_string(), "prices::Entry")
    } else {
      (
        program
          .replace("prices::{Entry, Number, plus, sum, OFFSET}", direct)
          .replace("prices::sum", "source::delivery"),
        "source::Boxed",
      )
    };
    let mut pkg = Package::single(main);
    let mut add = |name: &str, text: String| {
      pkg.sources.push(Source {
        path: name.into(),
        text,
      });
    };
    add("source.goo", sources.join("\n"));
    add(
      "methods.goo",
      format!("impl<T> {owner}<T> {{ fn sum(self) -> T {{ self.value }} }}"),
    );
    if forward {
      add("middle.goo", format!("pub use {direct};"));
      let mut groups = [
        "pub use middle::{sum, plus};",
        "pub use middle::{Number, OFFSET, Entry};",
      ];
      if reverse {
        groups.reverse();
      }
      add("prices.goo", groups.join("\n"));
      // These aliases are only source paths. Sharing names with other
      // public declarations here cannot change their host spelling.
      add(
        "again.goo",
        "pub use source::{Boxed, BASE, delivery};".into(),
      );
    }
    pkg
  };
  let expected = artifacts(&build(false, false), &["forwarding"]);
  for reverse in [false, true] {
    let mut pkg = build(true, reverse);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      let actual = artifacts(&pkg, &["forwarding"]);
      for (i, (a, b)) in expected.iter().zip(actual).enumerate() {
        assert!(*a == b, "changed artifact {i}, reverse {reverse}");
      }
    }
  }
}

#[test]
fn publishing_overload_groups_preserves_every_binary_and_host_spelling() {
  let build = |public: bool, flipped: bool| {
    let mut pkg = Package::single(
      r#"
      use model::Meter;
      use rates::apply;
      pub fn sum(x: i32) -> i32 { rates::sum(x) }
      pub const BASE: i32 = 2;
      fn total() -> int {
        let m = Meter::make([2, 3]);
        let n = Meter::make(4);
        let rows = rates::sum([1, 2]);
        let add = apply(n, x => x + 1);
        sum(m) + m.sum([], "SAVE") + m.sum([2], 1n) + add + int(sum(rows))
      }
      fn main() { println(total()); }
      #[test] fn charge() { assert(total() == 26n); }
      "#,
    );
    let mut add = |path: &str, mut items: Vec<&str>| {
      if flipped {
        items.reverse();
      }
      let mut text = items.join("\n");
      if public {
        text = text.replace("multi fn", "pub multi fn");
      }
      pkg.sources.push(Source {
        path: path.into(),
        text,
      });
    };
    add(
      "rates.goo",
      vec![
        "use model::Meter;",
        "multi fn sum(n: i32) -> i32 { n * main::BASE }",
        "multi fn sum(ns: [i32]) -> i32 { ns.fold(0, (s, n) => s + n) }",
        "multi fn apply(x: int, f: (int) => int) -> int { f(x) }",
        "multi fn apply(m: Meter, f: (int) => int) -> int { f(m.sum()) }",
        "multi fn BASE(n: i32) -> i32 { n }",
        "multi fn unused() {}",
      ],
    );
    add(
      "model.goo",
      vec![
        "pub struct Meter { rows: [i32] }",
        "impl Meter { multi fn make(n: i32) -> Self { Self { rows: [n] } } }",
        "impl Meter { multi fn sum(self) -> int { int(self.rows.sum()) } }",
      ],
    );
    add(
      "extras.goo",
      vec![
        "use model::Meter as M;",
        "impl M { multi fn make(rows: [i32]) -> Self { Self { rows } } }",
        "impl M { multi fn sum(self, extra: [int], discount: int) -> int {
        self.sum() + extra.sum() - discount
      } }",
        r#"impl M { multi fn sum(self, extra: [int], code: str) -> int {
        self.sum(extra, if code == "SAVE" { 1n } else { 0n })
      } }"#,
      ],
    );
    pkg
  };
  let reference = artifacts(&build(false, false), &["charge"]);
  for flipped in [false, true] {
    let mut pkg = build(true, flipped);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      let program = pkg.check().unwrap();
      let names: Vec<_> = program
        .functions
        .iter()
        .filter(|f| f.public)
        .map(|f| f.name.as_str())
        .collect();
      assert_eq!(names, ["sum"]);
      assert!(program.constants.contains_key("BASE"));
      for (i, (a, b)) in reference
        .iter()
        .zip(artifacts(&pkg, &["charge"]))
        .enumerate()
      {
        assert!(*a == b, "visibility or source order changed artifact {i}");
      }
    }
  }
}

#[test]
fn named_callbacks_preserve_selection_and_closure_ids() {
  let build = |explicit: bool, flipped: bool| {
    let mut main = r#"
    use api::{Price, rate, keep};

    fn total() -> i32 {
      let create: (i32) => Price<i32> = Price::new;
      let read: (Price<i32>) => i32 = Price::get;
      let t = create(4);
      let add: (i32) => i32 = rate;
      let costs = [1, 2].map(rate).map(keep).map(t.get);
      let pairs = costs.map(t.pair);
      read(t) + add(3) + costs.sum() + pairs[0].0 + pairs[1].1
    }

    fn main() { println(total()); }
    #[test] fn checkout() { assert(total() == 36); }
    "#
    .to_owned();
    if explicit {
      main = main
        .replace("Price::", "Price::<i32>::")
        .replace("map(keep)", "map(keep::<i32>)")
        .replace("map(t.pair)", "map(t.pair::<i32>)");
    }
    let mut pkg = Package::single(main);
    for (path, source) in [
      (
        "api.goo",
        r#"
        pub use model::Ticket as Price;
        pub use fees::{charge as rate, keep};
        "#,
      ),
      (
        "fees.goo",
        r#"
        pub multi fn charge<T>(value: T) -> i32 { 3 }
        pub multi fn charge(value: i32) -> i32 { value + 5 }
        pub multi fn charge(values: [i32]) -> i32 { values.sum() }
        pub fn keep<T>(x: T) -> T { x }
        "#,
      ),
      (
        "model.goo",
        r#"
        pub struct Ticket<T> { item: T }
        impl<T> Ticket<T> { multi fn new(item: T) -> Self { Self { item } } }
        impl<T> Ticket<T> { multi fn get(self) -> T { self.item } }
        "#,
      ),
      (
        "extras.goo",
        r#"
        use model::Ticket;
        impl<U> Ticket<U> { multi fn new(a: U, b: U) -> Self { Self { item: b } } }
        impl<U> Ticket<U> { multi fn get(self, other: U) -> U { other } }
        impl<U> Ticket<U> { fn pair<V>(self, other: V) -> (U, V) { (self.item, other) } }
        "#,
      ),
      (
        "hidden.goo",
        r#"
        multi fn rate(v: i32) -> i32 { 0 }
        fn keep(x: bool) -> bool { false }
        struct Other {}
        impl Other { fn map(self) -> i32 { 0 } }
        "#,
      ),
    ] {
      let mut lines: Vec<_> = source.trim().lines().collect();
      if flipped {
        lines.reverse();
      }
      pkg.sources.push(Source {
        path: path.into(),
        text: lines.join("\n"),
      });
    }
    pkg
  };
  let reference = artifacts(&build(true, false), &["checkout"]);
  for flipped in [true, false] {
    let mut pkg = build(false, flipped);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      assert!(artifacts(&pkg, &["checkout"]) == reference);
    }
  }
}

#[test]
fn selected_literals_preserve_artifacts_across_file_and_declaration_order() {
  let build = |explicit: bool, flipped: bool| {
    let mut main = r#"
    use crates::Row;
    fn total() -> i32 {
      use fees::{sum, keep};
      let row = Row { n: 3 };
      let stored: (Row) => i32 = [sum][0];
      let id: (i32) => i32 = (false, keep).1;
      let packet: bytearray = [{true: b"A"}][0][true];
      let pending: Option<int> | None = [Option::None][0];
      let extra: [int] = {i: [] for i in range(2)}[1];
      assert(pending is None);
      sum(row) + row.sum() + stored(row) + id(packet[0]) + extra.len()
    }
    fn main() { println(total()); }
    #[test] fn dispatch() { assert(total() == 84); }
    "#
    .to_owned();
    if explicit {
      main = main
        .replace("false, keep", "false, keep::<i32>")
        .replace(r#"b"A""#, r#"bytearray(b"A")"#)
        .replace("Option::None", "Option::<int>::None")
        .replace("i: []", "i: list::<int>()");
    }
    let mut pkg = Package::single(main);
    for (path, source) in [
      (
        "crates.goo",
        "struct Row { n: i32 }
        impl Row { fn sum(self) -> i32 { self.n } }",
      ),
      (
        "fees.goo",
        "use crates::Row;
        multi fn sum(row: Row) -> i32 { row.n + 10 }
        multi fn sum(n: i32) -> i32 { n * 2 }
        fn keep<T>(x: T) -> T { x }",
      ),
      (
        "hidden.goo",
        "fn sum(row: crates::Row) -> i32 { 90 }
        fn keep(x: i32) -> i32 { 91 }",
      ),
    ] {
      let mut lines: Vec<_> = source.lines().collect();
      if flipped {
        lines.reverse();
      }
      pkg.sources.push(Source {
        path: path.into(),
        text: lines.join("\n"),
      });
    }
    pkg
  };
  let reference = artifacts(&build(true, false), &["dispatch"]);
  for flipped in [false, true] {
    let mut pkg = build(false, flipped);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      assert!(artifacts(&pkg, &["dispatch"]) == reference);
    }
  }
}

#[test]
fn dictionary_lookup_artifacts_are_independent_of_file_and_declaration_order() {
  let build = |explicit: bool, flipped: bool| {
    let mut main = r#"
    fn total() -> i32 {
      use tariff::{Quote, sum, keep};
      let row = Row { cost: 4 };
      let price: (Row) => i32 = Quote::fromkeys("p", sum)["p"];
      let id: (i32) => i32 = dict().get(1, keep);
      let tag: bytearray = dict([("zone", b"A")])["zone"];
      let rest: [int] = supply::bins(["a"])["a"];
      let absent: Option<[int]> = get(dict::fromkeys([], []), "west");
      assert(absent == Option::None);
      sum(row) + row.sum() + price(row) + id(tag[0]) + rest.len()
    }
    fn main() { println(total()); }
    #[test] fn billing() { assert(total() == 87); }
    use supply::Row;
    "#
    .to_owned();
    if explicit {
      main = main
        .replace("get(1, keep)", "get(1, keep::<i32>)")
        .replace(r#"b"A""#, r#"bytearray(b"A")"#)
        .replace("supply::bins(", "supply::bins::<int>(")
        .replace("fromkeys([], [])", "fromkeys(list::<str>(), list::<int>())")
        .replace(", sum)[", ", tariff::sum)[");
    }
    let mut pkg = Package::single(main);
    for (path, source) in [
      (
        "supply.goo",
        "struct Row { cost: i32 }
        impl Row { fn sum(self) -> i32 { self.cost } }
        fn bins<T>(rooms: [str]) -> dict<str, [T]> { dict::fromkeys(rooms, []) }",
      ),
      (
        "tariff.goo",
        "use supply::Row;
        type Quote<V> = dict<str, V>;
        multi fn sum(row: Row) -> i32 { row.cost + 10 }
        multi fn sum(n: i32) -> i32 { n * 2 }
        fn keep<T>(item: T) -> T { item }",
      ),
      (
        "private.goo",
        "fn sum(row: supply::Row) -> i32 { 90 }
        fn keep(i: i32) -> i32 { 91 }
        fn get(k: bool) -> i32 { 92 }
        fn hidden(i: i32) -> i32 { 93 }",
      ),
    ] {
      let mut lines: Vec<_> = source.lines().collect();
      if flipped {
        lines.reverse();
      }
      pkg.sources.push(Source {
        path: path.into(),
        text: lines.join("\n"),
      });
    }
    pkg
  };
  let reference = artifacts(&build(true, false), &["billing"]);
  for flipped in [false, true] {
    let mut pkg = build(false, flipped);
    for _ in 0..pkg.sources.len() {
      pkg.sources.rotate_left(1);
      assert!(artifacts(&pkg, &["billing"]) == reference);
    }
  }
}

#[test]
fn unrelated_methods_and_fields_cannot_change_dictionary_lookup_types() {
  let mut package = Package::single(
    r#"
      multi fn amount(n: i32) -> int { int(n) }
      multi fn amount(text: str) -> str { text }
      fn keep<T>(v: T) -> T { v }
      fn store<T>(v: T) -> dict<str, T> { {"a": v} }
      fn score() -> int {
        let f: Option<(i32) => int> = dict([("a", (n: i32) => 2147483647 + 1 + 0n)]).get("a");
        let g: (i32) => int = {"a": (n: i32) => 2147483647 + 1 + 0n}.dict().get("a", n => 0n);
        let choice: Option<int> = keep(store(amount(3))).get("a");
        f.unwrap_or(n => 0n)(1) + g(2) + choice.unwrap_or(0n)
      }
      fn main() { println(score()); }
      #[test] fn wide() { assert(score() == 4294967299n); }
    "#,
  );
  let expected = artifacts(&package, &["wide"]);
  for extra in [
    "struct Row { dict: (str) => i32 }",
    "struct Row { n: i32 } impl Row { fn dict(self) -> i32 { self.n } }",
    "struct Row { get: (int) => i32 } impl Row { fn get(self) -> str { \"a\" } }",
    "struct Row {} impl Row { fn amount(self) {} fn store(self) {} fn keep(self) {} }",
  ] {
    package.sources.push(Source {
      path: "unrelated.goo".into(),
      text: extra.into(),
    });
    for _ in 0..2 {
      let actual = artifacts(&package, &["wide"]);
      assert!(actual == expected, "changed artifacts with {extra}");
      package.sources.reverse();
    }
    package.sources.pop();
  }
}

#[test]
fn ascii_constants_and_converted_fields_preserve_artifacts_under_reordering() {
  let build = |reverse| {
    let mut code = [
      r#"const TARGET: str = f"{CITY!a}";"#,
      r#"fn line(s: str) -> str { f"{s!a:>12s} {TARGET}" }"#,
      r#"const CITY: str = "東京";"#,
      r#"fn main() { println(line(CITY), banner(CITY)); }"#,
      r#"#[test] fn escaped() { assert(TARGET == CITY.ascii() && TARGET == ascii(CITY)); }"#,
      "use station::banner;",
    ];
    let mut other = [
      r#"fn ascii(s: str) -> str { s }"#,
      r#"fn banner(s: str) -> str { f"{ascii(s)} {s!a}" }"#,
    ];
    if reverse {
      code.reverse();
      other.reverse();
    }
    let mut p = Package::single(code.join("\n"));
    p.sources.push(Source {
      path: "station.goo".into(),
      text: other.join("\n"),
    });
    p
  };
  let expected = artifacts(&build(false), &["escaped"]);
  let mut reversed = build(true);
  for _ in 0..2 {
    assert!(artifacts(&reversed, &["escaped"]) == expected);
    reversed.sources.reverse();
  }
}

#[test]
fn interpolation_labels_preserve_artifacts_under_reordering_and_explicit_prefixes() {
  let build = |reverse: bool, labelled: bool| {
    let mut code = [
      r#"const CITY: str = f"{station::NAME=!a}";"#,
      r#"fn line(x: str) -> str { f"{x=}|{x=:}|{x.len() = :04d}" }"#,
      r#"fn main() { println(CITY, line(station::NAME)); }"#,
      r#"#[test] fn escaped() { assert(line("a") == "x=\"a\"|x=a|x.len() = 0001"); }"#,
    ];
    if reverse {
      code.reverse();
    }
    let mut source = code.join("\n");
    if !labelled {
      source = source
        .replace("{station::NAME=!a}", "station::NAME={station::NAME!a}")
        .replace("{x=}", "x={x!r}");
    }
    let mut p = Package::single(source);
    p.sources.push(Source {
      path: "station.goo".into(),
      text: r#"const NAME: str = "海";"#.into(),
    });
    p
  };
  let baseline = artifacts(&build(false, true), &["escaped"]);
  for labelled in [false, true] {
    let mut p = build(true, labelled);
    for _ in 0..2 {
      assert!(artifacts(&p, &["escaped"]) == baseline);
      p.sources.reverse();
    }
  }
}

#[test]
fn inclusive_slices_and_edits_preserve_artifacts_under_reordering() {
  let build = |reverse| {
    let mut main = [
      "use route::{LAST, first};",
      "fn section() -> [i32] { stops()[first()..=LAST] }",
      "fn stops() -> [i32] { range(6).reversed()[..=4] }",
      "fn main() { println(section(), route::edit(stops())); }",
      "#[test] fn verify() { assert(section() == [4, 3]); }",
    ];
    let mut other = [
      "const LAST: i32 = 2;",
      "fn first() -> i32 { 1 }",
      "fn edit(values: [i32]) -> [i32] { let mut v = values; v[..=LAST] = []; v }",
    ];
    if reverse {
      main.reverse();
      other.reverse();
    }
    let mut p = Package::single(main.join("\n"));
    p.sources.push(Source {
      path: "route.goo".into(),
      text: other.join("\n"),
    });
    p
  };
  let baseline = artifacts(&build(false), &["verify"]);
  let mut reversed = build(true);
  for _ in 0..2 {
    assert!(artifacts(&reversed, &["verify"]) == baseline);
    reversed.sources.reverse();
  }
}

#[test]
fn prelude_adapters_keep_their_ids_under_reordering_and_dead_references() {
  let build = |reverse, dead| {
    let mut main = vec![
      "fn width(s: str, f: (str) => i32 = len) -> i32 { f(s) }",
      "fn total() -> i32 { rows().map(len).sum() + width(\"go\") }",
      "use labels::rows;",
      "fn main() { println(total(), labels::scores()); }",
      "#[test] fn verify() { assert(total() == 5); assert(labels::scores() == [9, 9]); }",
    ];
    if dead {
      main.push("fn earlier() -> (str) => i32 { len }");
    }
    let mut labels = [
      "fn rows() -> [str] { [\"hi\", \"月\"] }",
      "fn scores() -> [i32] { rows().map(len) }",
      "fn len(s: str) -> i32 { 9 }",
    ];
    if reverse {
      main.reverse();
      labels.reverse();
    }
    let mut package = Package::single(main.join("\n"));
    package.sources.push(Source {
      path: "labels.goo".into(),
      text: labels.join("\n"),
    });
    package
  };
  let baseline = artifacts(&build(false, false), &["verify"]);
  for dead in [false, true] {
    let mut package = build(true, dead);
    for _ in 0..2 {
      assert!(artifacts(&package, &["verify"]) == baseline);
      package.sources.reverse();
    }
  }
}

#[test]
fn qualified_callbacks_keep_the_same_artifacts_through_owner_aliases() {
  let build = |aliased: bool, dead: bool| {
    let mut main = vec![
      "use wire::{Packet, Rows};",
      "fn main() { println(parse(), wire::decode()); }",
      "#[test] fn verify() { assert(parse() == 65); }",
      r#"fn parse() -> int {
        let rows: (str, int) => dict<str, int> = dict::fromkeys;
        let table: (bytes, bytes) => bytes = bytes::maketrans;
        let data = ["41"].map(bytes::fromhex);
        let code = data[0].translate(table(b"B", b"C"));
        rows("a", int::from_bytes(code))["a"]
      }"#,
    ];
    if dead {
      main.push("fn unused() -> (str) => bytes { Packet::fromhex }");
    }
    let mut wire = [
      "type Packet = bytes;",
      "type Rows<T> = dict<str, T>;",
      r#"fn decode() -> [[i32]] { ["42"].map(Packet::fromhex).map(list::<i32>) }"#,
    ];
    if aliased {
      main.reverse();
      wire.reverse();
    }
    let mut text = main.join("\n");
    if aliased {
      text = text
        .replace("dict::fromkeys", "Rows::<int>::fromkeys")
        .replace("bytes::maketrans", "bytearray::maketrans")
        .replace("bytes::fromhex", "Packet::fromhex");
    }
    let mut pkg = Package::single(text);
    pkg.sources.push(Source {
      path: "wire.goo".into(),
      text: wire.join("\n"),
    });
    pkg
  };
  let baseline = artifacts(&build(false, false), &["verify"]);
  for dead in [false, true] {
    let mut pkg = build(true, dead);
    for _ in 0..2 {
      assert!(artifacts(&pkg, &["verify"]) == baseline);
      pkg.sources.reverse();
    }
  }
}

#[test]
fn range_expressions_keep_the_artifacts_of_the_two_argument_constructor() {
  let build = |use_bounds: bool, reverse: bool| {
    let mut main = [
      "use hours::{first, last, sum};",
      "fn numbers() -> range { range(first(), last()) }",
      "fn main() { println(numbers().sum(), hours::active(4)); }",
      "#[test] fn opens() { assert(sum(numbers()) == 15 && hours::active(4)); }",
    ];
    let mut hours = [
      "fn first() -> i32 { 1 }",
      "fn last() -> i32 { 6 }",
      "fn active(n: i32) -> bool { n in range(first(), last()) }",
      "fn sum(r: range) -> i32 { r.fold(0, (v, x) => v + x) }",
    ];
    if reverse {
      main.reverse();
      hours.reverse();
    }
    let source = |text: String| {
      if use_bounds {
        text.replace("range(first(), last())", "first()..last()")
      } else {
        text
      }
    };
    let mut pkg = Package::single(source(main.join("\n")));
    pkg.sources.push(Source {
      path: "hours.goo".into(),
      text: source(hours.join("\n")),
    });
    pkg
  };
  let baseline = artifacts(&build(false, false), &["opens"]);
  for reverse in [false, true] {
    let mut package = build(true, reverse);
    for _ in 0..2 {
      assert!(artifacts(&package, &["opens"]) == baseline);
      package.sources.reverse();
    }
  }
}

#[test]
fn tuple_queries_use_the_same_artifacts_for_both_call_orders() {
  let build = |dot: bool, reverse: bool| {
    let mut main = [
      "fn main() { println(points(), marks::sum(data())); }",
      "fn points() -> i32 { let inputs = (data(), (2, 3, 4)); inputs.map(sum).sum() + data()[0] }",
      "use marks::{data, Marks};",
      "#[test] fn totals() { let row: Marks = data(); assert(points() == 16 && row.sum() == 6); }",
    ];
    let mut marks = [
      "fn sum(row: Marks) -> i32 { row[1..].fold(0, (total, n) => total + n) }",
      "fn data() -> Marks { (1, 2, 3) }",
      "type Marks = (i32, i32, i32);",
    ];
    if reverse {
      main.reverse();
      marks.reverse();
    }
    let mut text = main.join("\n");
    if !dot {
      text = text
        .replace("inputs.map(sum).sum()", "sum(map(inputs, sum))")
        .replace("row.sum()", "sum(row)");
    }
    let mut package = Package::single(text);
    package.sources.push(Source {
      path: "marks.goo".into(),
      text: marks.join("\n"),
    });
    package
  };
  let expected = artifacts(&build(false, false), &["totals"]);
  for reverse in [false, true] {
    for dot in [false, true] {
      let mut package = build(dot, reverse);
      for _ in 0..2 {
        assert!(artifacts(&package, &["totals"]) == expected);
        package.sources.reverse();
      }
    }
  }
}

#[test]
fn format_calls_share_the_same_artifacts_for_literal_and_named_specs_in_any_order() {
  let build = |dot: bool, literal: bool, reverse: bool| {
    let mut main = [
      "fn main() { println(FIRST, label(20), [2, 5].map(format)); }",
      r#"fn label(n: i32) -> str { format(n, CODE) }"#,
      "const FIRST: str = format(17, CODE);",
      "use style::HEX as CODE;",
      r##"#[test] fn labels() { assert(label(31) == "0x001f"); }"##,
    ];
    let mut style = [
      "const HEX: str = PREFIX + DIGITS;",
      r##"const PREFIX: str = "#";"##,
      r#"const DIGITS: str = "06x";"#,
      r#"fn format(n: i32) -> str { "sibling" }"#,
    ];
    if reverse {
      main.reverse();
      style.reverse();
    }
    let mut text = main.join("\n");
    if dot {
      text = text
        .replace("format(n, CODE)", "n.format(CODE)")
        .replace("format(17, CODE)", "17.format(CODE)");
    }
    if literal {
      text = text.replace("CODE)", r##""#06x")"##);
    }
    let mut package = Package::single(text);
    package.sources.push(Source {
      path: "style.goo".into(),
      text: style.join("\n"),
    });
    package
  };
  let expected = artifacts(&build(false, false, false), &["labels"]);
  for reverse in [false, true] {
    for dot in [false, true] {
      for literal in [false, true] {
        let mut package = build(dot, literal, reverse);
        for _ in 0..2 {
          assert!(artifacts(&package, &["labels"]) == expected);
          package.sources.reverse();
        }
      }
    }
  }
}

#[test]
fn sequence_insert_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let edit = |base: &str, pos: &str, item: &str| {
      if dot {
        format!("({base}).insert({pos}, {item})")
      } else {
        format!("insert({base}, {pos}, {item})")
      }
    };
    let list = if explicit { "list::<int>()" } else { "[]" };
    let bytes = if explicit {
      r#"bytearray(b"ac")"#
    } else {
      r#"b"ac""#
    };
    let values = edit(&format!("keep({list})"), "AT", "make(7)");
    let bytes = edit(&format!("keep({bytes})"), "AT", "98n");
    let rows = edit("range(3).reversed()", "AT", "8");
    let table = edit(r#"{"key": 1}"#, r#""key""#, "9");
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn changed() {{
        assert(build() == ([7n], "abc", [2, 1, 8, 0], 9));
      }}
      fn build() -> ([int], str, [i32], i32) {{
        ({values}, {bytes}.decode(), {rows}, {table}["key"])
      }}
      fn keep<T>(x: T) -> T {{ x }}
      use parts::{{POSITION as AT, make}};
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        const POSITION: i32 = -1;
        multi fn make(n: i32) -> int { int(n) }
        multi fn make(text: str) -> str { text }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn insert(raw: bytes, i: i32, n: int) -> bool { false }
          struct Point { insert: (int) => str }
          struct Spare {}
          impl Spare {
            fn insert(self) -> str { "unused" }
            fn keep(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["changed"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["changed"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn tuple_join_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, single: bool, extra: bool| {
    let part = if dot { "7.part()" } else { "part(7)" };
    let head = if single {
      "(LABEL, [])"
    } else {
      "(LABEL,) + ([],)"
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn joined() {{
        assert(build() == ("id", 0, 7n, "x!", 5));
      }}
      fn build() -> (str, i32, int, str, i32) {{
        let row: Row = {head} + {part} + (b"x!", 5);
        (row.0, row.1.len(), row.2, row.3.decode(), row.4)
      }}
      type Row = (str, [int], int, bytearray, i32);
      use parts::{{NAME as LABEL, part}};
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        const NAME: str = "id";
        multi fn part(n: i32) -> (int,) { (int(n),) }
        multi fn part(text: str) -> (str, i32) { (text, text.len()) }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn part(n: i32) -> bool { false }
          struct Point { part: (int) => str }
          struct Spare {}
          impl Spare {
            fn part(self) -> str { "unused" }
            fn len(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["joined"]);
  for dot in [false, true] {
    for single in [false, true] {
      let mut pkg = build(dot, single, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["joined"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, single {single}"
          );
        }
      }
    }
  }
}

#[test]
fn keyed_update_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let scores = if explicit {
      "dict::<str, [int]>()"
    } else {
      "dict()"
    };
    let ids = if explicit { "set::<int>()" } else { "set()" };
    let fixed = if explicit {
      "frozenset::<str>()"
    } else {
      "frozenset()"
    };
    let call = |first: &str, op: &str, args: &str| {
      if dot {
        format!("{first}.{op}({args})")
      } else {
        format!("{op}({first}, {args})")
      }
    };
    let d = call(scores, "insert", "LABEL, [make(4)]");
    let s = call(ids, "add", "make(7)");
    let f = call(fixed, "remove", "make(true)");
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn changed() {{
        assert(build() == (4n, 1, 0, "abc", [1, 2]));
      }}
      fn build() -> Row {{
        let d = {d};
        let s = {s};
        let f = {f};
        let text = b"ac".insert(-1, 98);
        (d[LABEL][0], s.len(), f.len(), text.decode(), [1].insert(1, 2))
      }}
      type Row = (int, i32, i32, str, [i32]);
      use parts::{{make, NAME as LABEL}};
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        const NAME: str = "id";
        multi fn make(n: i32) -> int { int(n) }
        multi fn make(test: bool) -> str { "other" }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn insert(n: i32, key: i32, value: i32) -> bool { false }
          fn add(n: i32, key: i32) -> bool { false }
          fn remove(n: i32, key: i32) -> bool { false }
          struct Point { add: (int) => int, remove: (str) => int }
          struct Spare {}
          impl Spare {
            fn insert(self) -> str { "unused" }
            fn add(self) -> bool { true }
            fn remove(self) -> i32 { 4 }
            fn make(self) -> i32 { 7 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["changed"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["changed"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn sequence_removal_uses_the_same_code_in_either_spelling_and_module_order() {
  let build = |dot: bool, explicit: bool, extra: bool| {
    let typed = |ty: &str| {
      if explicit {
        format!(": {ty}")
      } else {
        String::new()
      }
    };
    let call = |first: &str, key: &str| {
      if dot {
        format!("{first}.remove({key})")
      } else {
        format!("remove({first}, {key})")
      }
    };
    let items = call("[1, 2, 1]", "make(1)");
    let packet = call(r#"b"goo""#, "make(111)");
    let rows = call("range(7).reversed().step_by(2)", "4");
    let names = call(r#"[NAME, "B", NAME]"#, "make(true)");
    let nums = typed("[i32]");
    let array = typed("bytearray");
    let labels = typed("[str]");
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn changed() {{
        assert(build() == ([2, 1], "go", [6, 2, 0], ["B", "A"], 0));
      }}
      fn build() -> Row {{
        let x{nums} = {items};
        let b{array} = {packet};
        let y{nums} = {rows};
        let z{labels} = {names};
        let d = dict().insert(NAME, 1).remove(NAME);
        (x, b.decode(), y, z, d.len())
      }}
      type Row = ([i32], str, [i32], [str], i32);
      use parts::{{make, TAG as NAME}};
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        const TAG: str = "A";
        multi fn make(n: i32) -> int { int(n) }
        multi fn make(test: bool) -> str { TAG }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn remove(values: [i32], item: int) -> bool { false }
          fn make(n: i32) -> str { "hidden" }
          struct Point { remove: (str) => int }
          struct Spare {}
          impl Spare {
            fn remove(self) -> i32 { 4 }
            fn make(self) -> i32 { 7 }
            fn reversed(self) -> str { "" }
            fn step_by(self) -> str { "" }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["changed"]);
  for dot in [false, true] {
    for explicit in [false, true] {
      let mut pkg = build(dot, explicit, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["changed"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, explicit {explicit}"
          );
        }
      }
    }
  }
}

#[test]
fn tuple_product_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, reverse: bool, extra: bool| {
    let part = if dot { "7.part()" } else { "part(7)" };
    let product = if reverse { "COUNT * row" } else { "row * 2n" };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn repeated() {{
        assert(build() == ("id", 7n, 0, "x!", 7n));
      }}
      fn build() -> (str, int, i32, str, int) {{
        let row: Row = {part} + (LABEL, [], b"x!");
        let fields = {product};
        (fields.1, fields.0, fields.6.len(), fields.7.decode(), fields.4)
      }}
      type Row = (int, str, [int], bytearray);
      use parts::{{NAME as LABEL, part, TIMES as COUNT}};
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        const TIMES: i32 = 1 + 1;
        const NAME: str = "id";
        multi fn part(n: i32) -> (int,) { (int(n),) }
        multi fn part(text: str) -> (str, i32) { (text, text.len()) }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn part(n: i32) -> bool { false }
          struct Point { part: (int) => str }
          const COUNT: i32 = 3;
          struct Spare {}
          impl Spare {
            fn part(self) -> str { "unused" }
            fn len(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["repeated"]);
  for dot in [false, true] {
    for reverse in [false, true] {
      let mut pkg = build(dot, reverse, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["repeated"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, reverse {reverse}"
          );
        }
      }
    }
  }
}

#[test]
fn tuple_rest_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, short: bool, extra: bool| {
    let part = if dot { "7.part()" } else { "part(7)" };
    let skip = if short {
      "(name, .., active)"
    } else {
      "(name, _, _, _, active)"
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn unpacked() {{
        assert(build() == ("id", 7n, 0, "go", true));
      }}
      fn build() -> (str, int, i32, str, bool) {{
        let row = {part};
        let (_, ..body, _) = row;
        let {skip} = row;
        (name, body.0, body.1.len(), body.2.decode(), active)
      }}
      use parts::part;
      "#
    ));
    package.sources.push(Source {
      path: "parts.goo".into(),
      text: r#"
        multi fn part(n: i32) -> Row { ("id", int(n), [], b"go", true) }
        multi fn part(text: str) -> (str, i32) { (text, text.len()) }
        type Row = (str, int, [int], bytearray, bool);
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn part(n: i32) -> bool { false }
          struct Point { part: (int) => str }
          type Row = (str, bool);
          struct Spare {}
          impl Spare {
            fn part(self) -> str { "unused" }
            fn len(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["unpacked"]);
  for dot in [false, true] {
    for short in [false, true] {
      let mut pkg = build(dot, short, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["unpacked"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, short {short}"
          );
        }
      }
    }
  }
}

#[test]
fn reduce_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let step = if alias { "subtract" } else { "ops::combine" };
    let call = if dot {
      format!("numbers.reduce({step})")
    } else {
      format!("reduce(numbers, {step})")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn combined() {{ assert(build() == (13n, "a/b", 0)); }}
      fn build() -> (int, str, i32) {{
        let numbers: [Score] = [20, 4, 3];
        let total = {call};
        let joined = ["a", "b"].reduce(subtract);
        let empty: Option<i32> = [].reduce(max);
        (total.unwrap_or(0n), joined.unwrap_or(""), empty.unwrap_or(0))
      }}
      use ops::combine as subtract;
      use ops::Score;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        multi fn combine(a: Score, b: Score) -> Score { a - b }
        multi fn combine(a: str, b: str) -> str { a + "/" + b }
        type Score = int;
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn reduce(n: i32) -> bool { false }
          fn subtract(a: int, b: int) -> int { b }
          struct Point { reduce: (int) => str }
          struct Spare {}
          impl Spare {
            fn reduce(self) -> str { "unused" }
            fn max(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["combined"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["combined"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn scan_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let step = if alias { "subtract" } else { "ops::combine" };
    let call = if dot {
      format!("numbers.scan(30n, {step})")
    } else {
      format!("scan(numbers, 30n, {step})")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn balances() {{ assert(build() == (3n, "start/a/b", 5)); }}
      fn build() -> (int, str, i32) {{
        let numbers: [Score] = [20, 4, 3];
        let total = {call};
        let joined = ["a", "b"].scan("start", subtract);
        let empty: [i32] = list::<i32>().scan(5, max);
        (total[3], joined[2], empty[0])
      }}
      use ops::combine as subtract;
      use ops::Score;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        multi fn combine(a: Score, b: Score) -> Score { a - b }
        multi fn combine(a: str, b: str) -> str { a + "/" + b }
        type Score = int;
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn scan(n: i32) -> bool { false }
          fn subtract(a: int, b: int) -> int { b }
          struct Point { scan: (int) => str }
          struct Spare {}
          impl Spare {
            fn scan(self) -> str { "unused" }
            fn max(self) -> i32 { 9 }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["balances"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["balances"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn predicate_window_spelling_and_module_order_preserve_all_artifacts() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let test = if alias { "positive" } else { "ops::valid" };
    let call = if dot {
      format!("numbers.drop_while({test})")
    } else {
      format!("drop_while(numbers, {test})")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn split() {{ assert(build() == (24n, 0n, 1)); }}
      fn build() -> (int, int, i32) {{
        let numbers: [Score] = [20, 4, 0, 3];
        let tail = {call};
        let head = numbers.take_while(positive);
        let names = ["one", "", "two"].take_while(positive);
        (head.sum(), tail[0], names.len())
      }}
      use ops::valid as positive;
      use ops::Score;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        multi fn valid(x: Score) -> bool { x > 0n }
        multi fn valid(s: str) -> bool { s.len() > 0 }
        type Score = int;
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn take_while(n: i32) -> bool { false }
          fn drop_while(n: i32) -> bool { false }
          fn positive(n: int) -> bool { false }
          struct Point { take_while: (int) => str }
          struct Spare {}
          impl Spare {
            fn take_while(self) -> str { "unused" }
            fn drop_while(self) -> str { "unused" }
          }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["split"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["split"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn tuple_arguments_preserve_artifacts_across_calls_and_module_order() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let maker = if alias { "pair" } else { "ops::parts" };
    let call = if dot {
      format!("point.join(...{maker}(3))")
    } else {
      format!("join(point, ...{maker}(3))")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn spread() {{ assert(build() == (234, 567, 19)); }}
      fn build() -> (i32, i32, i32) {{
        let point = Point {{ n: 2 }};
        let args = (Point {{ n: 5 }}, 6, 7);
        let last = (1, 9);
        ({call}, join(...args), finish(...last))
      }}
      fn join(point: Point, a: i32, b: i32) -> i32 {{ -1 }}
      use ops::parts as pair;
      use ops::digits as finish;
      use ops::Point;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        impl Point {
          fn join(self, a: i32, b: i32) -> i32 { self.n * 100 + digits(a, b) }
        }
        struct Point { n: i32 }
        fn parts(a: i32) -> (i32, i32) { (a, a + 1) }
        multi fn digits(a: i32, b: i32) -> i32 { 10 * a + b }
        multi fn digits(a: str, b: str) -> str { a + b }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn finish(a: i32, b: i32) -> i32 { -1 }
          fn pair(a: i32) -> (i32, i32) { (8, 9) }
          fn hidden(a: i32, b: i32) -> i32 { -1 }
          struct Spare {}
          impl Spare { fn join(self, s: str) -> str { s } }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["spread"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["spread"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn pairwise_uses_the_same_visible_source_in_either_spelling() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let read = if alias { "heights" } else { "ops::values" };
    let call = if dot {
      format!("{read}(3).pairwise()")
    } else {
      format!("pairwise({read}(3))")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn paths() {{ assert(build() == ([4, -2], 8)); }}
      fn build() -> ([Score], i32) {{
        let delta = {call}.map(((a, b)) => b - a);
        let nums = [1, 2, 3];
        (delta, nums.pairwise().map(((a, b)) => a + b).sum())
      }}
      use ops::values as heights;
      use ops::Score;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        fn values(n: Score) -> [Score] { [n, n + 4, n + 2] }
        type Score = i32;
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn pairwise(xs: [i32]) -> i32 { 0 }
          fn heights(n: i32) -> i32 { 0 }
          struct Point { pairwise: () => str }
          struct Spare {}
          impl Spare { fn pairwise(self) -> str { "unused" } }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["paths"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["paths"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}
#[test]
fn tuple_truth_preserves_method_and_import_scope_across_files() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let read = if alias { "visits" } else { "ops::records" };
    let call = if dot {
      format!("{read}(3).any()")
    } else {
      format!("any({read}(3))")
    };
    let flag = if dot { "base.bool()" } else { "bool(base)" };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn paths() {{ assert(build() == (true, [true, true], true, true)); }}
      fn build() -> (bool, [bool], bool, bool) {{
        let base: Entry = (0, "");
        let f: (Entry) => bool = bool;
        let rows = [base, (0, "")];
        let yes = rows.map(f);
        let each = rows.all();
        ({call}, yes, {flag}, each)
      }}
      use ops::records as visits;
      use ops::Entry;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        fn records(n: i32) -> [Entry] { [(n, "")] }
        type Entry = (i32, str);
        fn any(xs: [Entry]) -> i32 { 0 }
        fn all(xs: [Entry]) -> str { "x" }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn all(xs: [i32]) -> i32 { 0 }
          fn visits(n: i32) -> i32 { 0 }
          struct Point { bool: () => str }
          struct Spare {}
          impl Spare { fn bool(self) -> str { "unused" } }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["paths"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["paths"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn unzip_preserves_aliases_and_file_scope_under_source_reordering() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let read = if alias { "data" } else { "ops::pairs" };
    let call = if dot {
      format!("{read}(3).unzip()")
    } else {
      format!("unzip({read}(3))")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn paths() {{ assert(build() == (([3], [""]), [0, 1])); }}
      fn build() -> (Columns, [i32]) {{
        let rows: [Entry] = [(0, "a"), (1, "b")];
        let split: ([Entry]) => Columns = unzip;
        let left = split(rows).0;
        let both = {call};
        (both, left)
      }}
      use ops::Columns;
      use ops::pairs as data;
      use ops::Entry;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        fn pairs(n: i32) -> [Entry] { [(n, "")] }
        type Entry = (i32, str);
        type Columns = ([i32], [str]);
        fn unzip(xs: [Entry]) -> str { "x" }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn unzip(xs: [i32]) -> i32 { 0 }
          fn data(n: i32) -> i32 { 0 }
          struct Point { unzip: () => str }
          struct Spare {}
          impl Spare { fn unzip(self) -> str { "unused" } }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["paths"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["paths"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn flatten_preserves_local_lookup_around_hidden_helpers_and_methods() {
  let build = |dot: bool, alias: bool, extra: bool| {
    let read = if alias { "data" } else { "ops::pairs" };
    let call = if dot {
      format!("{read}(3).flatten()")
    } else {
      format!("flatten({read}(3))")
    };
    let mut package = Package::single(format!(
      r#"
      fn main() {{ println(build()); }}
      #[test] fn paths() {{ assert(build() == ([3, 4], [0, 2, 1, 3])); }}
      fn build() -> (Numbers, [i32]) {{
        let rows: [Entry] = [(0, 2), (1, 3)];
        let collect: ([Entry]) => Numbers = flatten;
        let left = collect(rows);
        let both = {call};
        (both, left)
      }}
      use ops::Numbers;
      use ops::pairs as data;
      use ops::Entry;
      "#
    ));
    package.sources.push(Source {
      path: "ops.goo".into(),
      text: r#"
        fn pairs(n: i32) -> [Entry] { [(n, n + 1)] }
        type Entry = (i32, i32);
        type Numbers = [i32];
        fn flatten(xs: [Entry]) -> str { "x" }
      "#
      .into(),
    });
    if extra {
      package.sources.push(Source {
        path: "extra.goo".into(),
        text: r#"
          fn flatten(xs: [i32]) -> i32 { 0 }
          fn data(n: i32) -> i32 { 0 }
          struct Point { flatten: () => str }
          struct Spare {}
          impl Spare { fn flatten(self) -> str { "unused" } }
        "#
        .into(),
      });
    }
    package
  };
  let original = artifacts(&build(false, true, false), &["paths"]);
  for dot in [false, true] {
    for alias in [false, true] {
      let mut pkg = build(dot, alias, true);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        for (i, generated) in artifacts(&pkg, &["paths"]).iter().enumerate() {
          assert!(
            generated == &original[i],
            "artifact {i}, dot {dot}, alias {alias}"
          );
        }
      }
    }
  }
}

#[test]
fn implicit_and_explicit_iteration_agree_across_module_order() {
  let build = |explicit: bool, local: bool| {
    let suffix = if explicit { ".iter()" } else { "" };
    let import = "use views::items as iter;";
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(read()); }}
      #[test] fn rows() {{ assert(read() == [4, 5, 6]); }}
      fn read() -> [i32] {{
        let batch = data::Batch {{ rows: [4, 5] }};
        let ids = data::Window {{ end: 1 }};
        let result = [x for x in batch{suffix}] + [i + 6 for i in ids{suffix}];
        {}
        result
      }}
      {}
      "#,
      if local { import } else { "" },
      if local { "" } else { import },
    ));
    pkg.sources.push(Source {
      path: "data.goo".into(),
      text: r#"
        impl Window { fn iter(self) -> range { range(self.end) } }
        struct Window { end: i32 }
        fn iter(b: Batch<i32>) -> str { "hidden" }
        struct Batch<T> { rows: [T] }
      "#
      .into(),
    });
    pkg.sources.push(Source {
      path: "views.goo".into(),
      text: "fn items<T>(batch: data::Batch<T>) -> [T] { batch.rows }".into(),
    });
    pkg
  };
  let reference = artifacts(&build(true, false), &["rows"]);
  for explicit in [true, false] {
    for local in [true, false] {
      let mut pkg = build(explicit, local);
      for _ in 0..pkg.sources.len() {
        pkg.sources.rotate_left(1);
        let result = artifacts(&pkg, &["rows"]);
        assert!(result == reference, "explicit {explicit}, local {local}");
      }
    }
  }
}

#[test]
fn declared_parameter_patterns_match_explicit_bindings_across_files() {
  let build = |explicit: bool| {
    let mut pkg = Package::single(
      r#"
      fn main() { println(score(row: source::build(3))); }
      #[test] fn sample() { assert(score(row: source::build(3)) == 10); }
      use links::score;
      "#,
    );
    let (param, bind) = if explicit {
      ("row", "let Item { meta: (x, y), .. } = row;")
    } else {
      ("row @ Item { meta: (x, y), .. }", "")
    };
    pkg.sources.push(Source {
      path: "ops.goo".into(),
      text: format!(
        r#"
        pub multi fn score({param}: Item<i32>, n: i32 = {{ {bind} x + y }}) -> i32 {{
          {bind}
          x + y + n
        }}
        use links::Row as Item;
        "#,
      ),
    });
    pkg.sources.push(Source {
      path: "source.goo".into(),
      text: r#"
      fn build(n: i32) -> Row<i32> { Row { meta: (n, 2), mark: true } }
      pub struct Row<T> { meta: (T, i32), mark: bool }
      "#
      .into(),
    });
    pkg.sources.push(Source {
      path: "links.goo".into(),
      text: "pub use ops::score; pub use source::Row;".into(),
    });
    pkg
  };
  let reference = artifacts(&build(true), &["sample"]);
  let mut pkg = build(false);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["sample"]) == reference);
  }
}

#[test]
fn a_declared_lambda_result_matches_contextual_typing_through_a_reexport() {
  let build = |local: bool| {
    let declaration = if local {
      "let f = (x: i32) -> Item"
    } else {
      "let f: (i32) => Item = (x: i32) =>"
    };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(score(3)); }}
      #[test] fn check() {{ assert(score(4) == 9); }}
      fn score(cap: i32) -> i32 {{
        {declaration} {{ return make(x + cap); }};
        f(5).n
      }}
      use api::Label as Item;
      use data::create as make;
      "#,
    ));
    pkg.sources.push(Source {
      path: "data.goo".into(),
      text: "fn create(n: i32) -> Row { Row { n } } pub struct Row { n: i32 }".into(),
    });
    pkg.sources.push(Source {
      path: "api.goo".into(),
      text: "pub use data::Row as Label;".into(),
    });
    pkg
  };
  let expected = artifacts(&build(false), &["check"]);
  let mut pkg = build(true);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["check"]) == expected);
  }
}

#[test]
fn contextual_callbacks_match_explicit_references_in_every_file_order() {
  let build = |implicit: bool| {
    let (free, method) = if implicit {
      ("", "")
    } else {
      (", score", ", model::Fee::score")
    };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(sum()); }}
      #[test] fn check() {{ assert(sum() == 15); }}
      fn sum() -> i32 {{
        let a = call(6{free});
        let b = ops::invoke(model::Fee {{ n: 6 }}{method});
        use api::adjust as score;
        a + b
      }}
      use ops::invoke as call;
      "#,
    ));
    for (name, text) in [
      (
        "ops",
        "fn invoke<T>(x: T, using score: (T) => i32) -> i32 { x.score() }
        fn score(x: i32) -> i32 { 0 }",
      ),
      ("api", "pub use model::adjust;"),
      (
        "model",
        "pub fn adjust(x: i32) -> i32 { x + 1 }
        struct Fee { n: i32 }
        impl Fee { fn score(self) -> i32 { self.n + 2 } }",
      ),
    ] {
      pkg.sources.push(Source {
        path: format!("{name}.goo").into(),
        text: text.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false), &["check"]);
  let mut pkg = build(true);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["check"]) == expected);
  }
}

#[test]
fn callbacks_infer_the_same_results_as_explicit_types_through_imports() {
  let build = |annotate: bool| {
    let types = if annotate { "::<Item, [i32]>" } else { "" };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(run()); }}
      #[test] fn check() {{ assert(run() == [5, 6]); }}
      fn run() -> [i32] {{
        let item = Item {{ n: 5 }};
        let result = compute{types}(item);
        use api::values as key;
        result
      }}
      use api::Row as Item;
      use helper::project as compute;
      "#,
    ));
    for (name, text) in [
      (
        "helper",
        "fn project<T, U>(x: T, using key: (T) => U) -> U { key(x) }",
      ),
      ("api", "pub use model::{Row, values};"),
      (
        "model",
        "pub struct Row { n: i32 }
      pub fn values(r: Row) -> [i32] { [r.n, r.n + 1] }",
      ),
      ("unrelated", "fn key(x: model::Row) -> bool { false }"),
    ] {
      pkg.sources.push(Source {
        path: format!("{name}.goo").into(),
        text: text.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(true), &["check"]);
  let mut pkg = build(false);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["check"]) == expected);
  }
}

#[test]
fn a_contextual_callback_can_type_an_earlier_lambda_across_module_boundaries() {
  let build = |typed: bool| {
    let render = if typed { "(n: i32) => [n]" } else { "n => [n]" };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(values()); }}
      #[test] fn check() {{ assert(values() == [8]); }}
      fn values() -> [i32] {{
        let row = api::Row {{ n: 7 }};
        let out = transform(render: {render}, value: row);
        use api::score as key;
        out
      }}
      use ops::convert as transform;
      "#,
    ));
    for (name, text) in [
      (
        "ops",
        "
        fn convert<S, T, R>(value: S, render: (T) => R, using key: (S) => T) -> R {
          render(key(value))
        }
        fn key(x: model::Row) -> str { \"hidden\" }
      ",
      ),
      ("api", "pub use model::{Row, score};"),
      (
        "model",
        "
        pub fn score(row: Row) -> i32 { row.n + 1 }
        pub struct Row { n: i32 }
      ",
      ),
    ] {
      pkg.sources.push(Source {
        path: format!("{name}.goo").into(),
        text: text.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(true), &["check"]);
  let mut pkg = build(false);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["check"]) == expected);
  }
}

#[test]
fn partial_arguments_erase_to_the_same_calls_after_reordering_modules() {
  let build = |partial: bool| {
    let value = if partial { "_" } else { "i32" };
    let owner = if partial { "_" } else { "Boxed<i32>" };
    let mut pkg = Package::single(format!(
      r#"
      fn main() {{ println(points()); }}
      #[test] fn check() {{ assert(points() == 8); }}
      fn points() -> i32 {{
        let row = Boxed::<{value}> {{ item: 7 }};
        let f: (Boxed<i32>) => i32 = Boxed::<{value}>::take;
        let n = transform::<{owner}, str, {value}>(x: row, read: f, tag: "n");
        use ops::convert as transform;
        n + 1
      }}
      use api::Boxed;
      "#,
    ));
    for (name, text) in [
      (
        "ops",
        "
        fn convert<X, Y, Z>(x: X, tag: Y, read: (X) => Z) -> Z { read(x) }
      ",
      ),
      ("api", "pub use model::Boxed;"),
      (
        "model",
        "
        impl<T> Boxed<T> { pub fn take(self) -> T { self.item } }
        pub struct Boxed<T> { item: T }
      ",
      ),
    ] {
      pkg.sources.push(Source {
        path: format!("{name}.goo").into(),
        text: text.into(),
      });
    }
    pkg
  };
  let expected = artifacts(&build(false), &["check"]);
  let mut pkg = build(true);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["check"]) == expected);
  }
}

#[test]
fn exhaustive_bindings_resolve_aliases_and_defaults_before_their_uses() {
  let mut pkg = Package::single(
    r#"
    fn main() { println(sum()); }
    #[test] fn prices() { assert(sum() == 11); }
    fn sum() -> i32 {
      let Batch::Rows(items) = Batch::Rows([Unit::Cash(4), Unit::Card("A", 7)]);
      let take = (Unit::Cash(x) | Unit::Card(_, x): Unit<i32>) => x;
      use api::{Batch, Payment as Unit};
      cost(row: items[0]) + take(items[1])
    }
    use ops::price as cost;
  "#,
  );
  for (name, text) in [
    (
      "ops",
      "
      fn price<T>(row @ (Charge::Cash(n) | Charge::Card(_, n)): Charge<T>, value: T = n) -> T {
        value
      }
      use api::Payment as Charge;
    ",
    ),
    ("api", "pub use model::{Batch, Pay as Payment};"),
    (
      "model",
      "
      pub type Pay<T> = Event<T>;
      pub enum Batch<T> { Rows([Pay<T>]) }
      pub enum Event<T> { Cash(T), Card(str, T) }
    ",
    ),
  ] {
    pkg.sources.push(Source {
      path: format!("{name}.goo").into(),
      text: text.into(),
    });
  }
  let expected = artifacts(&pkg, &["prices"]);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["prices"]) == expected);
  }
}

#[test]
fn type_defaults_erase_across_modules_and_forward_declarations() {
  let mut pkg = Package::single(
    r#"
    fn main() { println(total()); }
    #[test] fn read() { assert(total() == 14); }

    fn total() -> i32 {
      use facade::{Row, Line};
      let a = Row::<_>::make(2, 3, [4]);
      let b: Line = Line { key: 7, value: 5, rows: [] };
      let value: (Row<i32>) => i32 = Row::<_>::take;
      a.rows[0] + value(a) + b.key
    }

    struct Common {}
    "#,
  );
  for (name, text) in [
    ("facade", "pub use model::{Entry as Line, Item as Row};"),
    ("shared", "pub type Common = i32; pub type Words<T> = [T];"),
    (
      "model",
      "
      pub type Item<K, V = K> = Entry<K, V>;
      impl<K, V, S> Entry<K, V, S> {
        pub fn make(key: K, value: V, rows: S) -> Self { Self { key, value, rows } }
        pub fn take(self) -> V { self.value }
      }

      pub struct Entry<K = Common, V = K, S = Words<V>> { key: K, value: V, rows: S }
      use shared::{Words, Common};
    ",
    ),
  ] {
    pkg.sources.push(Source {
      path: format!("{name}.goo").into(),
      text: text.into(),
    });
  }
  let expected = artifacts(&pkg, &["read"]);
  for _ in 0..pkg.sources.len() {
    pkg.sources.rotate_left(1);
    assert!(artifacts(&pkg, &["read"]) == expected);
  }
  pkg.sources[0].text = pkg.sources[0]
    .text
    .replace("Row::<_>", "Row::<i32, i32>")
    .replace("Line =", "Line<i32, i32, [i32]> =")
    .replace("Row<i32>", "Row<i32, i32>");
  pkg.sources[3].text = pkg.sources[3]
    .text
    .replace(
      "Item<K, V = K> = Entry<K, V>",
      "Item<K, V> = Entry<K, V, [V]>",
    )
    .replace("K = Common, V = K, S = Words<V>", "K, V, S");
  assert!(artifacts(&pkg, &["read"]) == expected);
}

#[test]
fn comma_separated_managers_emit_the_same_code_as_nested_blocks() {
  let build = |header: &str| {
    let source = r#"
      fn enter(n: i32) -> i32 { print(n); n }
      fn exit(n: i32) { print(-n); }
      fn sum(a: i32, b: i32) -> i32 { a + b }
      fn compute(n: i32) -> i32 { HEADER }
      fn main() { println(compute(4)); }
      #[test] fn result() { assert(compute(4) == 9); }
    "#;
    artifacts(
      &Package::single(source.replace("HEADER", header)),
      &["result"],
    )
  };
  let grouped = build("with a = n, b = sum(a, 1) { return a + b; }");
  let nested = build("with a = n { with b = sum(a, 1) { return a + b; } }");
  assert!(grouped == nested);
}
