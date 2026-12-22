//! Keep the file boundaries given in each executable RFC.
use goolang::{Package, Source};

pub fn packages() -> impl Iterator<Item = (Package, &'static str)> {
  let single = &["main"][..];
  [
    (
      include_str!("../../rfcs/0001-package-compilation.md"),
      &["main", "math/parity"][..],
      "true\n",
    ),
    (
      include_str!("../../rfcs/0002-language-core.md"),
      single,
      "15\n",
    ),
    (include_str!("../../rfcs/0003-targets.md"), single, "-2\n"),
    (
      include_str!("../../rfcs/0295-python-i32-addition.md"),
      single,
      "-2147483648\n",
    ),
    (
      include_str!("../../rfcs/0004-generic-data.md"),
      single,
      "21\n",
    ),
    (
      include_str!("../../rfcs/0082-file-modules.md"),
      &["main", "settings", "math/parity"][..],
      "true true\n",
    ),
    (
      include_str!("../../rfcs/0083-uniform-calls.md"),
      &["main", "metrics"][..],
      "10 10 12\n12 12 12\n19 19\n3\n",
    ),
    (
      include_str!("../../rfcs/0089-module-aliases.md"),
      &["main", "math/squares"][..],
      "6 14 8\n14 6\n",
    ),
    (
      include_str!("../../rfcs/0095-nominal-type-order.md"),
      &["main", "other"][..],
      "Alpha { n: 1 } Beta { n: 2 }\n1 -2\n",
    ),
    (
      include_str!("../../rfcs/0103-named-reexports.md"),
      &["main", "api", "shop/orders"][..],
      "8 8 10\n10 12\n",
    ),
  ]
  .into_iter()
  .map(|(doc, paths, output)| {
    let blocks = doc.split("```rust\n").skip(1);
    let mut pkg = Package::single("");
    pkg.sources = blocks
      .enumerate()
      .map(|(i, block)| Source {
        path: format!("src/{}.goo", paths[i]).into(),
        text: block.split("```").next().unwrap().to_owned(),
      })
      .collect();
    assert_eq!(pkg.sources.len(), paths.len());
    (pkg, output)
  })
}
