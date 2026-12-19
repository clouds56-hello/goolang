# RFC 0157 · Lexical paths

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Portable standard library](0140-standard-library.md), [protocol methods](0151-protocol-methods.md), [streaming training](0155-streaming-training.md)

## Problem

A program preparing dataset shards needs to derive a checkpoint or index name,
move a relative path to another root and keep the final extension separate
from the dataset name. These computations can run on any target, including
a Wasm module with no filesystem access.

## Guide

```rust
use std::path::Path;

fn main() {
  let root = Path::new("/datasets/");
  let shard = root.join("train/./part.02.txt");
  println(str(shard.parent()), shard.stem(), shard.suffix());
  if let Option::Some(index) = shard.with_suffix(".idx") {
    if let Option::Some(key) = index.relative_to(root) {
      println(str(Path::new("cache").join(str(key))));
    }
  }
  assert(shard.with_name("other/file") == Option::None);
}
```

```text
/datasets/train part.02 .txt
cache/train/part.02.idx
```

Use `join` to add a path. `with_name` accepts just one component.
Use the constructor for parsing. `str(p)` returns the normalized spelling.

## Rules

- Bundle `std::path::Path` as ordinary Goo code. Use POSIX separators on
  every target. `Path::new(text)` skips empty components and single dots.
  Exactly two leading slashes give the distinct root `//`. Other nonempty
  runs of leading slashes give `/`. The empty relative path prints as `.`.
  Preserve Unicode, backslashes, dot-dot components and case.
- `is_absolute()` tests for a root. `parts()` includes any root as the first
  component. `join(text)` appends relative components. An absolute operand
  replaces the base. `parent()` removes one name and leaves a bare root
  or empty relative path unchanged. `name()` returns the final component or
  the empty string if there is none.
- `suffix()` returns the last dot and following characters if some
  non-dot character precedes that dot. Otherwise it returns the empty
  string. `stem()` removes that suffix. `suffixes()` collects each suffix
  after skipping leading dots. A trailing dot is a suffix, including in
  `name.`. The name `.env` has no suffix.
- `with_name(text)` and `with_suffix(text)` return `Option<Path>`. Both
  need an existing name. A new name must be nonempty, differ from `.`
  and contain no slash. A suffix is empty to remove it, or starts with a
  dot. It must contain no slash. An invalid edit returns `Option::None`.
- `relative_to(base)` requires equal roots and a complete component prefix.
  On success return `Option::Some` of the remaining relative path. Equal
  paths give `.`. Other inputs give `Option::None`. `is_relative_to(base)`
  tests the same condition. These are lexical operations. A path such as
  `data/../outside` has the prefix `data`. Never use this as a filesystem
  access check.

## Alternatives and costs

Using a host path library would add a host dependency and could give the same
manifest different meanings. A lexical POSIX type stores a root and component
list. It needs space for the components but avoids repeated string splitting.
Resolving symlinks, validating host filenames and handling other path styles
are separate operations.

## Compatibility

The new module requires an import and follows the existing package and
visibility rules. No additional compiler operation, Wasm import, Python
package or native runtime entry point is needed.

## Verification

Exercise the guide on all targets, compare generated paths against a POSIX
reference, and cover absolute joins, lexical parents, invalid replacements,
multiple extensions, Unicode and mismatched roots. Check module scoping and
the bytes emitted with unused imports.

## Open questions

Host I/O and explicit filesystem resolution need a separate interface.

## Decision and evidence

Adopt a single POSIX spelling across targets. The
[Goo module and tests](../std/src/path.goo) ran on both Wasm hosts, three
CPython versions and native. The [reference test](../tests/python.rs)
compares 672 paths and 6,720 combinations per interpreter using
`PurePosixPath`. The suffix convention follows Python 3.14 where earlier
versions differ. [Package checks](../tests/packages/standard.rs) verify
file-local imports and unchanged artifacts for unused imports. The
[shard example](../examples/shard_paths.goo) derives index paths for
training and evaluation data.
