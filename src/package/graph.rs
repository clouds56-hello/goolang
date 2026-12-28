//! Load the complete local graph before parsing any bodies. Breadth-first
//! discovery with sorted edges gives every directory a stable shortest
//! import path, independent of the physical location of the project.

use super::*;
use std::collections::VecDeque;

#[derive(Clone, Debug, Default)]
pub(super) struct Graph {
  pub units: Vec<Unit>,
  pub sources: Vec<(usize, Source)>,
  /// Direct and transitive dependencies before their dependents, excluding the root.
  pub dependency_order: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct Unit {
  pub root: PathBuf,
  pub prefix: String,
  pub edges: BTreeMap<String, usize>,
  pub native: BTreeMap<String, PathBuf>,
  pub python: PythonMetadata,
}

impl Graph {
  pub fn load(root: &Path, dependencies: BTreeMap<String, Dependency>) -> Result<Self, String> {
    if dependencies.is_empty() {
      return Ok(Self::default());
    }
    let mut graph = Self::default();
    let mut seen = BTreeMap::from([(root.to_owned(), 0)]);
    graph.units.push(Unit {
      root: root.to_owned(),
      prefix: String::new(),
      edges: BTreeMap::new(),
      native: BTreeMap::new(),
      python: PythonMetadata::default(),
    });
    let mut pending = VecDeque::from([(0, dependencies)]);
    while let Some((id, dependencies)) = pending.pop_front() {
      for (name, dependency) in dependencies {
        let parent = &graph.units[id];
        let manifest = parent.root.join(MANIFEST);
        if !parser::valid_identifier(&name) || name == "_" {
          return Err(format!(
            "{}: invalid dependency key `{name}`",
            manifest.display()
          ));
        }
        let context =
          |message: String| format!("{}: dependency `{name}`: {message}", manifest.display());
        if dependency.path.as_os_str().is_empty() {
          return Err(context("expected a package directory".to_owned()));
        }
        let dir = parent.root.join(dependency.path);
        let root = dir
          .canonicalize()
          .map_err(|e| context(format!("{}: {e}", dir.display())))?;
        let target = if let Some(&known) = seen.get(&root) {
          known
        } else {
          let child = Package::manifest(&root).map_err(context)?;
          let sources = Package::read_sources(&root).map_err(context)?;
          let next = graph.units.len();
          graph.sources.extend(sources.into_iter().map(|s| (next, s)));
          seen.insert(root.clone(), next);
          // Local module keys can begin with package:: to disambiguate
          // a file from a dependency. Keep a dependency literally named
          // package in its own namespace. @ cannot begin a module name.
          let key = if name == "package" { "@package" } else { &name };
          graph.units.push(Unit {
            root,
            prefix: format!("{}{key}::", parent.prefix),
            edges: BTreeMap::new(),
            native: child.native,
            python: child.python,
          });
          pending.push_back((next, child.dependencies));
          next
        };
        graph.units[id].edges.insert(name, target);
      }
    }
    graph.dependency_order = graph.order_dependencies()?;
    Ok(graph)
  }

  // Keep the active chain separate from completed nodes. Sharing a node
  // across siblings is legal. A back edge to the active chain is a cycle.
  fn order_dependencies(&self) -> Result<Vec<usize>, String> {
    let mut order = Vec::new();
    let mut done = vec![false; self.units.len()];
    let mut active = vec![None; self.units.len()];
    active[0] = Some(0);
    let mut stack = vec![(0, self.units[0].edges.values())];
    while let Some((id, edges)) = stack.last_mut() {
      if let Some(&next) = edges.next() {
        if done[next] {
          continue;
        }
        if let Some(start) = active[next] {
          let cycle = stack[start..]
            .iter()
            .map(|(i, _)| *i)
            .chain(std::iter::once(next))
            .map(|i| self.units[i].root.join(MANIFEST).display().to_string())
            .collect::<Vec<_>>()
            .join(" -> ");
          return Err(format!("package dependency cycle: {cycle}"));
        }
        active[next] = Some(stack.len());
        stack.push((next, self.units[next].edges.values()));
      } else {
        done[*id] = true;
        active[*id] = None;
        if *id != 0 {
          order.push(*id);
        }
        stack.pop();
      }
    }
    Ok(order)
  }
}
