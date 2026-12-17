//! Keep the file boundaries given in each executable RFC.
use goolang::{Package, Source};

pub fn packages() -> impl Iterator<Item = (Package, &'static str)> {
  let single = &["main"][..];
  [
    (
      include_str!("../../rfcs/0001_package_compilation.md"),
      &["main", "math/parity"][..],
      "true\n",
    ),
    (
      include_str!("../../rfcs/0002_language_core.md"),
      single,
      "15\n",
    ),
    (include_str!("../../rfcs/0003_targets.md"), single, "-2\n"),
    (
      include_str!("../../rfcs/0004_generic_data.md"),
      single,
      "21\n",
    ),
    (
      include_str!("../../rfcs/0082_file_modules.md"),
      &["main", "settings", "math/parity"][..],
      "true true\n",
    ),
    (
      include_str!("../../rfcs/0083_uniform_calls.md"),
      &["main", "metrics"][..],
      "10 10 12\n19 19\n3\n",
    ),
    (
      include_str!("../../rfcs/0089_module_aliases.md"),
      &["main", "math/squares"][..],
      "6 14 8\n14 6\n",
    ),
    (
      include_str!("../../rfcs/0095_nominal_type_order.md"),
      &["main", "other"][..],
      "Alpha { n: 1 } Beta { n: 2 }\n1 -2\n",
    ),
    (
      include_str!("../../rfcs/0103_named_reexports.md"),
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
