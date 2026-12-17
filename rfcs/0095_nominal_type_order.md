# RFC 0095 · Union tags across file modules

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Package builds](0001_package_compilation.md), [Target interfaces](0003_targets.md), [Union dispatch](0007_union_dispatch.md), [Local dependencies](0020_local_dependencies.md), [File modules](0082_file_modules.md), [Qualified file imports](0089_module_aliases.md)

## Problem

A host that calls a public function returning `Alpha | Beta` needs to know which tag denotes `Alpha`. Today an unrelated `struct Alpha` in another file can reverse the tags. The resolver qualifies the original type as `main::Alpha`, and sorting by that spelling places it after `Beta`. A program compiled in one step still prints the right value, but a host that supplies the previous tag now selects the wrong branch. Overload ordering can change for the same reason.

## Guide

Save this as `src/main.goo` in a package.

```rust
struct Alpha { n: i32 }
struct Beta { n: i32 }

pub fn tagged(first: bool) -> Alpha | Beta {
  if first { Alpha { n: 1 } } else { Beta { n: 2 } }
}

pub fn read(value: Alpha | Beta) -> i32 {
  if value is Alpha { value.n } else { -value.n }
}

fn main() {
  println(tagged(true), tagged(false));
  println(read(tagged(true)), tagged(false).read());
}
```

```text
Alpha { n: 1 } Beta { n: 2 }
1 -2
```

Now add `src/other.goo`.

```rust
struct Alpha { note: str }
```

The program still refers to the type declared in its own file. A CPython host calling `tagged(True)` receives `(0, (1,))` in both builds. A Wasm host reads zero from the tag word of the result. Passing that value back into `read` gives 1.

The two declarations remain distinct. Passing `other::Alpha { note: "hi" }` to `read` fails. An import alias changes how a type is written in the importing file and leaves its declaration identity intact.

## Rules

- Keep the existing order of type kinds, such as `i32` before a struct and structs before enums. Keep the current structural comparisons of arguments, fields, element types and function types.
- Within structs and within enums compare the declared name with its canonical dependency prefix, if any. Obtain the prefix from the same shortest dependency path used for [dependency identities](0020_local_dependencies.md). A local `Alpha` sorts under `Alpha` and a dependency's `Alpha` under `kit::Alpha`. A file qualifier added to disambiguate names plays no part in this comparison.
- If two declarations have the same name in the same package, compare their defining module paths from the source root, in lexical order. Do this even when one declaration is public and can keep a shorter lookup key. Compare concrete type arguments after declaration identity. Aliases expand before comparison.
- Use that ordering recursively for union construction, specialization, overload ordering, narrowing, injection and widening. Tags count from zero in the resulting member order. Keep enum variant tags in declaration order. Preserve lexical name resolution, method priority, distinct nominal types and the existing rules for choosing an overload.
- The resolved spelling shown by `goo ir` can gain a qualifier. The relative order of existing members must survive adding an unused declaration, changing an import alias or permuting sources and declarations. Adding a member to a union or renaming one of its distinct types may change the mapping. Moving one of two like-named declarations to a different module can also affect their relative order.
- For a linked method that shares its name and owner spelling with another reachable method, retain each owner's defining file in the label. Apply this even when one owner can keep a short public key. A single reachable private label keeps its short form. Public host exports and test names keep their existing lookup rules.

## Alternatives and costs

Sorting by the final component alone cannot distinguish two files or isolate a local type from a dependency with the same name. Always putting file paths first would make moving a distinct type between files change the host layout. Reordering only exported results would need adapters for callbacks, arguments and nested collections, and leave internal comparisons inconsistent.

Store a stable comparison key with each declared type, sharing it across type occurrences. Keep the resolved lookup key for name resolution, diagnostics and the existing string representation in serialized IR.

## Compatibility

This corrects an observable host interface. Existing unions that include file-qualified names may change tag assignments once. Rebuild matching callers and check `goo ir` before passing or decoding union values. Unions ordered entirely by distinct names without file qualifiers keep their order. No new Goolang syntax, runtime objects or host slots are needed.

The Rust compiler interface carries a `types::TypeName` in `Ty::Struct` and `Ty::Enum`. For a resolved declaration, clone the name from its template to preserve identity. Use `name.as_str()` to look up its metadata and `name.to_string()` for an owned spelling. The serialized IR still uses a string in the same position.

## Verification

Compare host input and output tags, displays, comparisons, overloads and retagging on both targets before and after introducing unrelated names. Include a local type and dependency type with identical spelling, repeated private and public declarations, aliases, structural and generic members, and rejected substitutions of the wrong type. Check the serialized type names and byte-for-byte application and test artifacts across file orders.

## Decision and evidence

Implemented. An [identity shared by type occurrences](../src/types/name.rs) makes ordering, equality and hashing independent of the lookup spelling. The [file scopes](../src/package/imports.rs) retain both spellings for repeated names. The [linker](../src/link/names.rs) needs both even for a public struct. In a test with `bank::Seat::sum` and `zoo::Seat::sum` the latter could be labelled `Seat::sum` until a third file declared a public `Seat`. Keeping both live methods qualified stabilizes the name and index of each one.

The [order tests](../tests/order.rs) check aliases, overloads, nested types, method labels and serialized IR. The [host fixture](../tests/fixtures/union_tags/src/api.goo) supplies the [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) tests with exact cases for input tags, output tags, enum payloads, widening and narrowing. The [dependency test](../tests/cli/dependencies.rs) changes the route to a shared type and checks the emitted binaries. A comparison over 9,072 generated package pairs found 2,538 changes with the previous compiler and none after this correction.
