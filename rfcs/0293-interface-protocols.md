# RFC 0293 · Length and indexing through structural interfaces

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Protocol methods](0151-protocol-methods.md), [Operators](0154-operator-protocols.md), [Python sequence reads](0290-python-sequence-reads.md), [Structural interfaces](0291-structural-interfaces.md), [Interface bounds](0292-interface-bounds.md)

## Problem

Reading the last item of a batch needs a length and one indexed read.
The batch could be a Goo list, a struct that computes items or a live
Python dataset. Copying every item to use the same function is expensive.
Requiring the dataset to inherit a particular base class excludes
otherwise compatible objects.

## Guide

Save this as `last.goo` and run `goo run last.goo`.

```rust
use std::collections::Sequence;

fn last<T>(items: Sequence<T>) -> T {
  items[items.len() - 1]
}

fn main() {
  println(last([4, 9]));
  println(last("Goo"));
}
```

```text
9
o
```

`last` expects a nonempty sequence. Passing a set fails at compile
time because it has no indexed read. Choose a list when position
matters. A Python caller can use the same helper through a wrapper.

```rust
pub fn last_number(items) -> i32 {
  last::<i32>(items)
}
```

The item type here is explicit. No method runs until `last` asks for
the length and the item. A Python error from either operation propagates.

The standard library declares the interface in ordinary Goo.

```rust
pub interface Sequence<T> {
  #[protocol(len)]
  fn len(self) -> i32;

  #[protocol(getitem)]
  fn at(self, index: i32) -> T;
}
```

A reader can also require just one operation. For example,
`#[protocol(getitem)] fn read(self, key: str) -> V;` in an interface
describes a required string key lookup on a Goo dictionary or a live
Python mapping. It does not require a length.

## Rules

- Allow one `#[protocol(len)]` or `#[protocol(getitem)]` on an
  interface method. Check the whole declaration for duplicate roles
  and conflicting names. A length has only `self` and returns `i32`
  or `int`. An item read has one argument after `self`. All other
  method rules from RFC 0291 apply.
- The written name and role name refer to the same slot. Only an
  explicit `getitem` requirement enables `value[key]` on an interface
  or a parameter bounded by it. Evaluate the receiver and key once,
  in that order. The signature supplies the key context and result.
- Match a protocol by its operation. On Goo structs and enums, use
  the visible receiver `len` or its protocol alias and the explicit
  `getitem` role for indexing. Signatures must match, including
  when forwarding from another interface. A free function, an
  unrelated `at` method or a field cannot supply an operator.
  Unannotated interface methods keep ordinary method lookup.
- Built-in Goo sequences supply their existing length and item
  operations. An indexed tuple must have a common item type.
  Dictionaries supply length and required reads for the exact key
  and value types. Sets supply length alone. Preserve the original
  errors for out-of-range positions and missing keys. An unambiguous
  item type can determine a type argument as in RFC 0292.
- A known item signature supplies context to fresh list, tuple and
  dictionary literals, including an empty list, and to list or
  dictionary comprehensions. Existing values keep their types.
  For example, `let xs: Sequence<int> = [1, 2];` builds an `[int]`
  directly. Passing an existing `[i32]` there is a type error.
- Use `i32` in the standard interface to match Goo positions and
  existing `impl` length signatures. A custom interface may request
  `int` length or positions. Widen a built-in length exactly. Check
  the range of a wide position before using it for a Goo sequence.
  Dictionary key types and user method signatures stay exact.
- Python receivers use `len(value)` and `value[key]` with Python's
  special method lookup. Check known declarations at the use site,
  and check results on each operation. A known index type can select
  an unambiguous Python overload for item inference. If the input
  type is open, only a shared result supplies evidence.
  A result required as `i32`
  must fit. Preserve identity, mutations, descriptors and exceptions.
  Do not probe items, require registration or infer an unknown item
  type by executing Python. RFC 0290's explicit import of
  `python::collections::abc::Sequence` keeps its existing ABC check.
- Ship `std::collections::Sequence` as an explicitly imported Goo
  declaration. Neither the checker nor the runtime reserves its name.
  Use the same dispatch for Goo code on WebAssembly, native Linux
  and CPython. Live Python operations require a Python host.

## Alternatives and costs

A separate collection representation would give each target a
specific layout and require adapters or copies at every crossing.
An interface adds an indirect call for each operation. In exchange
the original representation remains available and users can express
smaller requirements. The checker verifies operations alone. It
cannot prove that every key from zero to the length is present, or
that two reads will see the same length.

## Compatibility

Ordinary member calls and concrete indexing keep their existing
semantics. No implicit standard import, conversion of a Python object
to a Goo list, or change to host function signatures is required.

## Verification

Run the guide on all targets. Test method aliases, bounds and
interface projection, dictionary keys, tuple and text positions,
wide indices and lengths, saved methods, visibility and incorrect
signatures. On both Python hosts, exercise a dataset outside the
ABC, observe the exact reads, mutate it, raise an exception and
check the result of a tensor operation.

## Open questions

Iteration, slices, mutation and exporting these contracts to
Python tooling are separate decisions. A length and an item read
alone imply none of those operations in Goo.

## Decision and evidence

The local discussion called for a reusable sequence contract while
keeping the identity of each collection. The [library declaration](../std/src/collections.goo)
is ordinary Goo. The compiler recognizes the two roles independently
of the interface name. The same roles also support a one-method
dictionary lookup. Matching Goo's existing `i32` positions lets
structs and enums with a length protocol participate directly.
The [Python tests](../tests/fixtures/interface_sequences.py) exercise
a larger length through a custom `int` interface.

The [protocol tests](../tests/cli/interface_protocols.rs) run the guide
with the library and with a local declaration on WebAssembly, native
Linux and CPython. They check aliases, visibility, contextual literals,
inference from stubs, invalid keys and mismatched signatures. The
[CPU PyTorch example](../docs/python.md#share-a-dataset-algorithm-with-goo)
checks reads, object identity, mutation and gradients on both Python
hosts. Python operations use the class even when the instance shadows
its special methods.
