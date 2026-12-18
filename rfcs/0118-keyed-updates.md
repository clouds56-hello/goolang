# RFC 0118 · Types for dictionary and set updates

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Keyed collections](0010-keyed-collections.md), [Uniform calls](0083-uniform-calls.md), [Dictionary constructors](0090-dict-fromkeys.md), [Projections](0091-dictionary-projections.md), [Keyed operators](0093-keyed-operators.md), [Lookup context](0107-dictionary-lookups.md), [Sequence insertion](0116-sequence-insert.md)

## Problem

An empty dictionary has no keys or values to inspect. The first score added to it supplies both. Yet `dict().insert("blue", 4)` previously required explicit constructor arguments, even inside a function returning `dict<str, i32>`. The same problem affects `set().add("Jo")` and dictionaries with just one missing part, such as `{"blue": []}.insert("rose", [7])`.

## Guide

```rust
fn main() {
  let scores = dict().insert("blue", 4).insert("rose", 7);
  let next = scores.insert("blue", 9);
  println(scores, next);

  let names = set().add("Jo").add("Jo").add("Ada");
  println(names, names.remove("Jo"));

  let rounds: dict<str, [int]> = dict().insert("final", []);
  println(rounds["final"]);
}
```

```text
{"blue": 4, "rose": 7} {"blue": 9, "rose": 7}
{"Ada", "Jo"} {"Ada",}
[]
```

The first insertion determines that `scores` is a `dict<str, i32>`. Replacing a score preserves the team's position. The original still has its old values. The first call to `add` gives `names` its string element type. The annotation on `rounds` tells the compiler what an empty round will contain.

A removal supplies only a key. In `dict().remove("old")` the compiler knows the key is a string, but nothing identifies the value type. Write `let scores: dict<str, int> = dict().remove("old");` or supply both arguments in `dict::<str, int>().remove("old")`.

## Rules

- Apply these rules to the prelude operations `d.insert(k, v)`, `d.remove(k)`, `s.add(k)` and `s.remove(k)`. Both kinds of set support both operations. Passing the receiver as the first argument works identically. Resolve a lexical function, receiver method or callable field by the usual uniform call rules before assuming a prelude operation. A user-defined `insert` can still take unit.
- An update returns a new collection of the receiver's type. A matching result type can supply the receiver's key and value types. For a result union, require one compatible collection shape before using that context. When there is more than one, check the ordinary inferred result against the union. Do not choose a member by declaration order.
- A written `set(...)` or `frozenset(...)` determines the kind of set. A fresh set literal can take the kind from an unambiguous result, for example `let ids: frozenset<int> = {1,}.add(2);`. An existing binding keeps its exact type. The usual key restrictions and runtime checks still apply.
- Without a result type, use a key or member argument to complete an empty key type. For a dictionary insertion use the new value to complete a missing value type. Retain any known parts, including the inputs and computed result of a typed callback. A known receiver checks each argument against its corresponding type. Continue to reject conflicting types. An unannotated `dict().insert("a", [])` needs more information about the element type.
- An empty block `{}` can supply the empty dictionary for an insertion or removal. It remains unit without a dictionary context. Empty sets use their constructor. A stored unit is never a dictionary. The set and dictionary constructors, literals, branches, aliases and generic calls keep the same limits on contextual typing. A nested update can receive information from a later update or a lookup.
- Evaluate the receiver, key and any value once, in that order, even if checking an argument first supplies the receiver's type. An early exit skips all remaining work. Do not speculate about an overload's result. A computed key or value may be checked before the receiver with its instructions saved for the proper position.
- Keep existing replacement order, duplicate set handling, missing-key removal, snapshots, captures and garbage collection. Dictionary insertion still uses its key. Positions for list and byte-array insertion keep the rules in [RFC 0116](0116-sequence-insert.md).

## Alternatives and costs

Explicit types at every empty constructor are easy to implement and still useful when the surrounding code is ambiguous. They repeat information in common calls. Inferring a new collection type solely from the last argument could silently change an existing key width, a callback signature or the kind of a buffer. Checking the receiver's shape first lets an argument supply only what is missing. This requires a bounded type preview and sometimes a saved argument.

## Compatibility

Existing successful programs keep their lexical lookup, evaluation order and layouts. Programs lacking enough information at an empty receiver may now succeed. Some diagnostics move to the mismatched key or value. The checker continues to emit the existing collection operations for Wasm and CPython. The ABI and the public syntax and IR variants stay the same.

## Verification

Compare explicit and inferred updates and both call spellings in applications and package tests. Exercise empty, partial, stored and chained inputs, set kinds, unions, generics, overloads, callbacks with independent types, side effects, exits, nested values and precise errors. Vary file and declaration order. Check dictionary order and set membership on both targets and keep values alive across collection. Compare old binaries and check clean builds.

## Open questions

The rules for inferring empty update inputs do not change which types can serve as keys. A broader choice of key types would need separate equality, ordering and representation rules.

## Decision and evidence

In the first local prototype a later argument could replace the known input of a lambda in the receiver. For `{"a": (x: i32) => x + 1}.insert("b", x => x + 2)` that lost the parameter type of the second callback. Inspecting independently typed callbacks first preserves the earlier information. The revised prototype kept all 7,648 successful cases in a generated suite of 31,360 callback updates.

The [checker](../src/check/calls/keyed_updates.rs) now uses the receiver preview and the existing saved argument mechanism. In 36,096 generated calls it kept all 2,664 successful cases and accepted 2,974 more. These include 354 calls where an early return in the receiver skips the arguments of `add` or `remove`. The callback suite gained 1,632 successes. A separate set of 36,096 positional insertion cases kept the same results and diagnostics. Explicit and inferred calls across 2,304 package variations produced identical application and test binaries.

The [language tests](../tests/conformance/keyed_updates.rs) exercise both call spellings, effects and exits. The [host fixture](../tests/fixtures/keyed_updates.goo) retains a pair of score tables in a closure and keeps a view across a packet replacement. Each of the five hosts passed 32,000 sets of inputs. The [standings example](../examples/standings.goo) starts with the first score and keeps earlier rounds available.
