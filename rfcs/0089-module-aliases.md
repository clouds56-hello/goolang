# RFC 0089 · Qualified names for imported files

**Status** Proposed
**Opened** 2026-12-17
**Related work** [Package compilation](0001-package-compilation.md), [Dependencies](0020-local-dependencies.md), [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md), [Block imports](0086-block-imports.md)

## Problem

Calling several functions from `math::squares` repeats the path. Importing each function separately would also bring those names into lexical scope. In particular, a local `sum` could change the meaning of `marks.sum()`. Readers need a short way to identify the file while keeping its declarations qualified.

## Guide

In `src/main.goo`, give the file a short name.

```rust
fn main() {
  let marks = [1, 2, 3];
  println(marks.sum(), totals::sum(marks), totals::double(4));
  println({
    use math::squares::sum;
    marks.sum()
  }, marks.sum());
}

use mod math::squares as totals;
```

In `src/math/squares.goo`, define the scoring functions.

```rust
fn sum(items: [i32]) -> i32 {
  items.fold(0, (total, x) => total + x * x)
}

fn double(n: i32) -> i32 { 2 * n }
```

```text
6 14 8
14 6
```

`totals::sum` selects the function in the scoring file. Only the inner block imports that function as `sum`. Elsewhere the ordinary sum of the list is still 6.

Neither `4.double()` nor `double(4)` can call the other function with just the module import. Use `totals::double(4)` or add `use math::squares::double;` to the enclosing scope. With `use mod math::squares;` the short path is `squares::double(4)`.

## Rules

- `use mod path;` imports one file module with its final segment as the local name. `use mod path as name;` sets the local name explicitly. Recognize `mod` here only when another identifier follows. Keep `use mod::value;` as an ordinary declaration import from a file named `mod`.
- Use the same source-root and dependency rules as declaration imports. A direct dependency needs a file path, for example `use mod shop::inventory as stock;` for `shop`'s `src/inventory.goo`. Use `package::` to select a local file explicitly. Import paths start at a root, including when another alias is visible.
- Each alias supplies a qualifier for declarations in exactly that file. It does not export the file's own imports or open files below a directory with the same spelling. Only public declarations are accessible through a dependency. A module import grants no permission to add implementations to a dependency type.
- A qualified name may select a function, overload group, callback, constant, type, constructor or pattern. `stock::Part::new` selects a member of `Part`. A file qualifier itself is neither a value nor a type. Qualified calls select their target explicitly. A member name only enters ordinary lookup through a separate lexical declaration or import.
- Use the same scope and order rules as for other imports. An alias applies throughout its file or block. The nearest binding wins, and the enclosing binding resumes after the block. A module alias can hide a same-named file path. `package::` still selects the original module. A same-scope collision with another import or declaration is an error. Reject `_`, built-in type names, `Self` and `package` as module aliases.
- Keep compilation and linking independent of alias spelling, file order and declaration order. A module import is a compile-time name only.

## Alternatives and costs

Inferring the target kind from `use math::squares as totals;` makes the choice depend on the declarations in `math.goo`. That file can define an unrelated `squares` function while `math/squares.goo` also exists. The extra contextual word keeps both choices explicit. Binding a directory instead would require rules for submodule discovery and collisions at every level.

## Compatibility

The new form uses a previously invalid sequence of tokens. Existing declaration imports, including grouped imports and files named `mod`, keep their meaning. Existing host names and binary formats are unchanged. In the Rust syntax API a file import carries a path and a local name without a selected member.

## Verification

Run the guide and rejected calls. Check aliases in files, nested blocks, callbacks, methods, generic arguments, patterns and defaults. Exercise collisions with declarations, types, source files, contextual words and dependencies. Reject private or missing names and foreign implementations. Compare the four application and test formats under alias renaming, direct qualification and source permutations.

## Open questions

Directory aliases and public re-exports would change what a file makes available and can be considered separately.

## Decision and evidence

Evaluate the prototype against the guide, visibility rules and source-order tests.
