# RFC 0010 · Dictionaries and sets

**Status** Implemented, extended by [0294](0294-type-requirements.md)
**Opened** 2026-12-16
**Related work** [Expressions and data](0002-language-core.md), [generic data](0004-generic-data.md), [managed values](0008-managed-values.md), [primitive values](0009-python-primitives.md)

## Problem

Counting occurrences, looking up a value by name and removing duplicates currently require manual list scans. Native Python programs also need to exchange dictionaries and sets without encoding them as strings. Goolang needs deterministic iteration, typed lookups and the same sharing semantics as its existing lists.

## Guide

```rust
fn main() {
  let initial: dict<str, int> = {"pear": 2, "lime": 5};
  let stock = initial.insert("pear", 3).insert("apple", 1);
  for key in stock {
    println(key, stock[key]);
  }
  let fruit: set<str> = {"pear", "lime", "pear"};
  let wanted = frozenset(["pear", "apple"]);
  for key in fruit | wanted { println(key); }
  println(initial["pear"], stock.get("fig").count(), "lime" in fruit);
}

fn count(found: Option<int>) -> int {
  match found { Option::Some(n) => n, Option::None => 0 }
}
```

The output is

```text
pear 3
lime 5
apple 1
apple
lime
pear
2 0 true
```

`stock[1]` fails type checking. The dictionary takes string keys. `stock["fig"]` fails at runtime. `stock.get("fig")` yields `Option::None`.

## Rules

- `dict<K, V>`, `set<T>` and `frozenset<T>` are distinct built-in types. Keys, values and set members may be generic. A key or member carries a [type requirement](0294-type-requirements.md) until its concrete type is known. Accept `i32`, `int`, `bool`, `str`, `bytes`, `float` and `None`. Reject NaN as a key. Validate the types after alias expansion.
- A dictionary literal contains `key: value` pairs. A set literal contains comma-separated elements. A single-element set needs a trailing comma because `{x}` already means a block yielding `x`. Keep `{}` as an empty block unless an expected dictionary type supplies both type arguments. In that case it creates an empty dictionary. Use `dict()`, `set()` and `frozenset()` with a type annotation for empty values. Type a nonempty literal from its context or first entry. Evaluate entries once from left to right. Repeated dictionary keys retain their first position and take the last value.
- `dict(pairs)` accepts a list of two-element tuples. `set(xs)` and `frozenset(xs)` deduplicate iterable elements. `list(xs)` collects an iterable into a list. `list<T>` is an alternative spelling of `[T]`. `len` and `bool` inspect the size of a collection.
- Iterate dictionaries by key in insertion order. `keys()`, `values()` and `items()` produce ordinary lists in that order. Each item is a tuple. `d.insert(k, v)` replaces or appends one entry. `d.remove(k)` leaves all other entries in their original order. `a | b` merges dictionaries with priority given to values in `b`. When value equality is defined, dictionary equality compares their entries independently of key order.
- `x in collection` and `collection.contains(x)` check membership. For a dictionary these operations check keys. Both spellings provide the key type as context to integer literals. The `in` operator evaluates its left side before its right side. `d[key]` returns the value or fails. `d.get(key)` is the recoverable form returning `Option<V>`.
- Iterate sets in ascending order, including when constructing a list. `add` and `remove` return the corresponding set with a member added or removed. Duplicate additions and missing removals are valid. Use `|`, `&`, `-` and `^` for union, intersection, difference and symmetric difference. Membership also works on lists, substrings and byte sequences. A binary set operation keeps the left operand's type. Equality and subset comparisons are independent of insertion order.
- Collection updates return fresh values. Existing bindings and captured values keep their contents. The rule is the same for `set` and `frozenset`. The distinct types preserve the native [Python dictionary and set interfaces](https://docs.python.org/3/library/stdtypes.html#mapping-types-dict) at module boundaries. Hosts must pass well-typed contents and leave shared inputs unchanged during calls.
- Wasm stores entries in traced objects. It builds a private sorted index for dictionary keys and keeps sets in order. CPython uses ordinary `dict`, `set` and `frozenset` objects. Sort set elements when projecting them to a sequence. The [target guide](../docs/targets.md) specifies the layouts.

## Alternatives and costs

Adopting Python's in-place update methods would make captured values change unexpectedly for existing Goolang users. Persistent updates cost a copy. Building a dictionary from a list of pairs avoids repeated copies. Ordering sets trades sorting work for reproducible iteration. Restricting keys to concrete scalar types keeps their equality and ordering consistent with erased generics.

## Compatibility

Reserve the new type names. Preserve block parsing and the original list and tuple forms. A comma distinguishes a singleton set from a block. Membership shares comparison precedence. The existing `for name in sequence` syntax stays intact.

## Verification

Run the guide on both targets. Cover empty and repeated keys, effects and evaluation order, generic values, set identities, nested collections, membership, missing keys, source permutations, invalid types and host calls. Hold objects through repeated collection and verify release. Compare native CPython types, ordering and host lookup behavior.

## Decision and evidence

Use immutable updates and ordered iteration. Contextual `{}` construction keeps dictionary initialization short while preserving ordinary blocks. The [collection tests](../tests/conformance/collections.rs) check the guide, operation order, signed-zero keys, duplicates and an 8,192-row lookup case. [Wasm host tests](../tests/wasm.rs) verify tracing of nested values and unindexed inputs. [Python host tests](../tests/python.rs) exercise exact native object types. The [example](../examples/collections.goo) counts occurrences across this interface.
