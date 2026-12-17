# RFC 0020 · Local package dependencies and imports

**Status** Implemented
**Opened** 2026-12-16
**Scope revision** [RFC 0082](0082-file-modules.md) supersedes the original package-wide import scope.
**Related work** [Package compilation](0001-package-compilation.md), [generic data](0004-generic-data.md), [generic aliases](0018-generic-aliases.md)

## Problem

Two Goolang packages cannot currently reuse a function or share an enum without copying its source. Merging their directories makes private declarations collide and obscures which declarations a library promises to expose. Each package needs a separate scope and the application needs a single linked artifact per target.

## Guide

Create two directories, `app` and `units`. In `units/Goo.toml` write

```toml
[package]
name = "units"
```

In `units/src/length.goo` write

```rust
pub struct Length { cm: int }

pub fn meters(n: int) -> Length {
  Length { cm: n * CENTIMETERS }
}

const CENTIMETERS: int = 100;
```

In `app/Goo.toml` write

```toml
[package]
name = "app"

[dependencies]
units = { path = "../units" }
```

In `app/src/main.goo` write

```rust
fn main() {
  println(imports::centimeters(3));
}
```

In `app/src/imports.goo` write

```rust
use units::{Length, meters as m};

fn centimeters(n: int) -> int {
  let distance: Length = m(n);
  distance.cm
}
```

`goo run app` and `goo run app -t python` both print `300`. Moving the import below `centimeters` preserves the result. It applies only in `imports.goo`. `use units::CENTIMETERS;` fails because that constant is private. Export it explicitly with `pub const` if callers need it.

## Rules

- An optional `[dependencies]` table maps local identifiers to records containing a `path` to a package directory. Resolve relative paths from the declaring manifest's directory. Require that directory's own `Goo.toml` and `src/`. Preserve source discovery and nested package boundaries from RFC 0001. Resolve paths locally with no registry, download, build script or runtime import.
- A dependency key is the name used in `use`, independent of the target package's display name. Canonical directories identify packages for the duration of the build. Two paths to the same directory share one definition and one nominal type identity. Distinct directories stay distinct even with equal package names. Reject dependency cycles, including self-dependencies. Report the dependency path involved.
- Check every declared package and every body, even when unused. Compile each dependency once per build. Sort edges by dependency key. Use stable logical names derived from the dependency graph for linking. Never include absolute filesystem locations in emitted symbols or ordering.
- Import a public declaration of a direct dependency with `use dep::name;`, `use dep::name as local;` or `use dep::{a, b as c};`. Require nonempty groups. Collect imports and declarations across all files before resolving any bodies or aliases. Each import introduces one name in the importing file. Reject missing, private or duplicate names, including collisions with declarations in that file and built-in types. Local bindings retain their ordinary shadowing behavior.
- Imports can select public functions, constants, structs, enums and aliases. An imported alias preserves type identity. The original package continues to resolve the body, fields, constants and signatures of imported declarations in its own scope. All fields of a visible struct and variants of a visible enum remain accessible. The visibility rule controls declaration names. A public alias can deliberately expose a type by a different name.
- An imported name is private to its package. Access to a transitive dependency requires a direct edge or an explicit public wrapper or type alias. No wildcard import, ambient dependency names or automatic re-export is provided.
- Select the root package from the command-line input as before. Only the root's `main` can start the program. Only its `pub` functions and constants are host exports. Only its tests can run under `goo test`. A dependency's `main` and tests are checked and can be selected by invoking the CLI on that package directly.
- Link reachable definitions into ordinary standalone Wasm and CPython bytecode. Preserve shared GC, type erasure, host interfaces, source-specific diagnostics and the existing order-independent build contract.

## Alternatives and costs

Source inclusion would let dependencies capture unrelated names from the importing package. Explicit imports keep collisions local and make renaming available without changing the library. Using directory identity avoids duplicating a transitively shared type. A path-based build depends on the local source tree. Registry distribution, version selection and incremental caching can be specified independently.

## Compatibility

[RFC 0103](0103-named-reexports.md) adds `pub use` for selected public names. A consumer can import those names through its direct dependency. Other declarations in the transitive dependency stay out of scope.

Existing manifests, package roots and loose files need no changes. `use` and `as` are contextual in import declarations. An existing function or binding with either spelling retains its meaning. Both targets continue to emit one artifact each.

## Verification

Build the guide through the root, a member, a subdirectory and a manifest. Test moved imports and members, aliased generic constructors, overloaded helpers, private and transitive names, declaration conflicts, missing and cyclic dependencies, same-name packages, diamond sharing, source locations, test isolation and host export boundaries. Compare both application and test binaries for all formats across reordered and relocated trees. Execute the linked artifacts without their source packages.

## Decision and evidence

Use local dependency keys for imports and canonical directories for shared identity. The [invoice package](../examples/invoice) uses two libraries with one shared model. [Graph and import tests](../tests/packages.rs) exercise visibility, diagnostics, conflicting names and cycles. [CLI tests](../tests/cli/dependencies.rs) run the guide in a fresh directory, discard the source tree, execute both artifacts and inspect host interfaces. [Order tests](../tests/order.rs) move declarations, files and dependency roots and compare both application and test artifacts.
