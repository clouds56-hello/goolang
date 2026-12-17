# RFC 0082 · File modules and lexical imports

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Package compilation](0001_package_compilation.md), [Local dependencies](0020_local_dependencies.md), [Associated functions](0056_associated_functions.md), [Receiver methods](0057_receiver_methods.md)

## Problem

The whole package is the right place to resolve mutually recursive definitions and check an application. Sharing every name across every source file has a separate cost. Adding a helper or an import to one file can silently change a call in another file. Two modules cannot give independent helpers the same name.

## Guide

A file's path under `src/` names its module. In `src/main.goo`, call a sibling by its path or import exactly the names this file uses.

```rust
use math::parity::even;

fn main() {
  println(even(settings::limit), math::parity::odd(7));
}
```

In `src/settings.goo`, a constant can refer to a declaration later in the same file.

```rust
const limit: i32 = base + 1;
const base: i32 = 41;
```

In `src/math/parity.goo`, these functions can call each other in either order.

```rust
fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
```

The program prints `true true`. A bare `odd(7)` in `main.goo` fails. Import it in that file with `use math::parity::{even, odd};` or write its path. A `use` in `settings.goo` has no effect in `main.goo`.

## Rules

- Keep package discovery, checking, root selection and linking. Every source file defines its own scope. Use the file path under `src/` without the final `.goo`, with `::` between components. Paths start at the package source root even inside a nested file. Use valid identifiers for each directory and file stem in a multi-file package. A loose file remains a complete single-file application or library.
- Collect every module and its declarations before binding imports, resolving signatures, sorting constant and alias dependencies or checking bodies. Declaration order and file enumeration order do not affect resolution. References between files may form cycles. Retain the existing rejection of constant cycles, alias cycles and package dependency cycles.
- Bare names see lexical bindings, declarations and imports of the current file, and the language prelude. Sibling declarations are available through a path such as `math::parity::even` or a file-local `use`. This applies to constants, type names, callbacks, overloaded functions and functions in dot calls. Imported names stay private to their file. An import names a declaration, never another import.
- The last component of a qualified declaration has the same uses as an imported name. This includes `model::Row`, `model::Row { value: 3 }`, `model::State::Ready`, `model::Row::new(3)` and `tools::identity::<i32>(3)`. An `impl` may refer to a type declared in another file of the same package. An imported type from another package cannot acquire a new implementation here.
- A visible type or imported name keeps priority over a module of the same spelling in a member path. For example, `Record::new()` refers to the type and `package::Record::helper()` names the file’s declaration. The same rule covers qualified types. Given `struct Row` in `model.goo` and a file `model/Row.goo`, `model::Row::new()` names a member of the type and `package::model::Row::new()` calls the file’s function. An import in `model.goo` alone cannot make `model::Row` a type in other files. Determine this before checking bodies, even if the type or import appears later.
- Group imports and `as` aliases work for local modules and dependencies. `use dep::item;` still imports a public declaration from a direct dependency. Use `use dep::module::item;` to choose a particular file in that dependency. Every module segment after the dependency key names a directory or file in that package, including a directory named `package`. If a dependency and a local module share a name, `use` prefers the dependency and `use package::module::item;` selects the local module.
- Keep `pub` as the external package boundary. Code inside a package may reach its private declarations by path or explicit import. External imports require `pub`. Unique public host names keep their spelling. If multiple modules export a name, use the module path to distinguish them. A package still has at most one `main` function.
- Different modules may declare unrelated functions, types or constants with the same name. Overload groups are local to the defining module. Combining a local declaration and an import of the same name is an error. Use an alias to avoid a collision. Functions cannot gain a new candidate from an unrelated file.

## Alternatives and costs

Flattening files simplifies the first pass but hides dependencies and links unrelated helpers into an overload set. Making every file an independent compilation unit would complicate mutual recursion, cross-file generics and deterministic linking. Collecting modules together preserves the original package model while making the choice of imported names explicit.

A file move can change its module path. Update the references and imports at the same time. Aliases can preserve local spellings when paths change.

## Compatibility

[RFC 0103](0103_named_reexports.md) adds an explicit exception for `pub use`. A public re-export introduces a file member that points to the original public declaration. Ordinary imports remain local.

[RFC 0095](0095_nominal_type_order.md) corrects the union tag order for types with file-qualified names. Hosts using these tags should check `goo ir` when rebuilding.

This supersedes the shared-scope rules of [RFC 0001](0001_package_compilation.md) and the package-wide imports of [RFC 0020](0020_local_dependencies.md). Previously implicit cross-file references need an explicit path or import. Package selection, dependency visibility, code generation and the order of evaluation are unchanged.

## Verification

Check the guide on both targets. Exercise unrelated same-named declarations, lexical imports, qualified functions and values, aliases, generic data, constants, mutual recursion, defaults, overloads, type members, shadowing and test discovery. Verify that hidden definitions cannot affect bare or dot calls. Check file permutations, dependency graphs, precise diagnostics, example binaries and fresh offline builds.

## Decision and evidence

Keep the package as the compilation unit and the source file as the scope for imports and unqualified declarations. The [binder](../src/package/imports.rs) indexes modules and gives each declaration a stable internal name. After collecting the declarations it resolves each import against a declaration in the specified module or dependency. After a failed lookup the [diagnostic code](../src/package/imports/hints.rs) can suggest an import from a sibling or a direct dependency. That suggestion introduces no candidates into the program.

The [package tests](../tests/packages.rs) cover unknown names, distinct nominal types, private declarations and imports. The [CLI tests](../tests/cli/modules.rs) exercise generic references, shadowing, repeated public names and test filters. The [order tests](../tests/order.rs) relocate declarations with explicit imports and compare all four formats for the application and test suite. A generated 96-module dependency cycle of function calls also preserved byte-identical outputs over 12 declaration shuffles. A second run covered 48 modules with 144 nested files sharing the names of structs, aliases and enums. The four output formats stayed identical through 12 shuffles and the program selected each type member and file function explicitly.
