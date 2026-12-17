//! Generate explicit imports when an artifact test moves declarations
//! between files. The source layouts share the same dependency graph.
use goolang::{Source, parse};
use std::collections::BTreeSet;

pub fn connect(sources: &mut [Source]) {
  let mut imports = Vec::new();
  for (i, source) in sources.iter().enumerate() {
    let parsed = parse(&source.text).unwrap();
    let names: BTreeSet<_> = parsed
      .items
      .into_iter()
      .filter(|item| !item.name.value.contains("::"))
      .map(|item| item.name.value)
      .collect();
    let path = source.path.strip_prefix("src").unwrap().with_extension("");
    let module = path
      .to_str()
      .unwrap()
      .replace(std::path::MAIN_SEPARATOR, "::");
    if !names.is_empty() {
      let names = names.into_iter().collect::<Vec<_>>().join(", ");
      imports.push((i, format!("\nuse {module}::{{{names}}};")));
    }
    for import in parsed.imports {
      let path = import.dependency.value;
      let local = import.local.value;
      let line = match import.name {
        Some(member) => format!("\nuse {path}::{} as {local};", member.value),
        None => format!("\nuse mod {path} as {local};"),
      };
      imports.push((i, line));
    }
  }
  for (i, source) in sources.iter_mut().enumerate() {
    for (owner, line) in &imports {
      if *owner != i {
        source.text.push_str(line);
      }
    }
  }
}
