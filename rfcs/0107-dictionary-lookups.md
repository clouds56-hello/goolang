# RFC 0107 · Type context for dictionary lookups

**Status** Proposed
**Opened** 2026-12-18
**Related work** [Keyed collections](0010-keyed-collections.md), [Result context](0049-result-context.md), [Uniform calls](0083-uniform-calls.md), [Fallbacks](0088-get-default.md), [Shared initializers](0090-dict-fromkeys.md), [Dictionary projections](0091-dictionary-projections.md), [Literal selections](0106-literal-selection.md)

## Problem

With an expected `[int]`, `dict::fromkeys("ab", []).values()[0]` works but `dict::fromkeys("ab", [])["a"]` loses the element type. In the other direction, `let p: bytearray = {1: b"x"}[1];` supplies a type to the literal, while the equivalent hit using `get` reports a type mismatch. The three ways of looking up a key should agree on the information available from that key and the result.

## Guide

```rust
multi fn ticket(n: i32) -> str { f"#{n:03d}" }
multi fn ticket(name: str) -> str { name.upper() }

fn bins<T>(rooms: [str]) -> dict<str, [T]> {
  dict::fromkeys(rooms, [])
}

fn main() {
  let rooms = ["north", "south"];
  let seats: [int] = bins(rooms)["north"];
  let print_ticket: (i32) => str = dict::fromkeys(rooms, ticket)["south"];
  let mut stamp: bytearray = {"north": b"n"}.get("south", b"s");
  stamp[0] = 83;
  println(stamp.decode(), print_ticket(7), seats.append(7).sum());
  let none: Option<[int]> = get(dict::fromkeys([], []), "west");
  println(none);
}
```

```text
S #007 7
Option::None
```

The selected seat list fixes `T` in `bins`. The signature of `print_ticket` chooses the integer overload before the dictionary is built. The default for the south entrance and the stored north template are both editable. In the last call `"west"` supplies the key type and `Option<[int]>` supplies the value type even though there are no keys.

A previously stored dictionary keeps its type. For `let stamps = {"a": b"a"};`, writing `let code: bytearray = stamps["a"];` still fails. Give `stamps` a `dict<str, bytearray>` annotation or copy the selected value with `bytearray(stamps["a"])`.

## Rules

- Use normal lexical and receiver lookup. Only the built-in `get` has dictionary lookup semantics. Keep `table.get(key)` and `get(table, key)` equivalent, including the form with an explicit fallback. A qualified call, visible function, local callback, callable field or receiver method uses the signature selected by the [uniform call rules](0083-uniform-calls.md).
- For `source[key]` and `source.get(key, fallback)`, use the expected result as evidence for the dictionary value. For `source.get(key)`, use the payload of one matching `Option` result. An eager fallback can supply a missing value type under [RFC 0088](0088-get-default.md). Preserve independently established value types, arithmetic widths, union members and explicit arguments. Do not infer a type from the presence of a particular key.
- Direct dictionary literals and comprehensions can use the same context for their values in either form as in a required subscript. For a built-in `dict` construction or `dict::fromkeys` call, including a dictionary alias, use known components from its inputs and fill missing ones. The value context can also select a literal representation when the default would fail, such as `bytearray` for a byte literal. Leave stored data intact.
- A computed dictionary with an incomplete result can use enough context to finish that type. This includes a unique generic signature such as `bins`. Apply the usual result inference rules. Do not choose a competing overload, replace a concrete key or value type on a declared result, or turn an unrelated call into a dictionary constructor.
- Infer a missing key type from the lookup expression and validate it with the existing scalar key rules. The empty literal `{}` needs evidence for both components, as does `dict()`. A known key type provides the context for its lookup argument. If the value type is still missing, ask for a type annotation. Leave unit blocks, sequences, sets and tuples under their existing rules.
- Evaluate the receiver, key and any fallback once in that order. A dictionary with no keys still evaluates its initializer. Early exits skip subsequent expressions. Preserve ordinary key validation, including NaN rejection, and duplicate-key replacement. An absent key still traps for `[]`, returns `Option::None` for `get`, and selects the eager default in the three-argument form. Keep both emitters and GC representation unchanged.

## Alternatives and costs

A typed intermediate binding or explicit type arguments fix the missing information today. A key cannot supply the unknown value type of `dict()`. Guessing that type, rechecking a receiver for several possible overloads or using a fallback to change the type of a stored value would make evaluation and dispatch harder to predict. Use bounded preview and, where necessary, save the checked key expression until the receiver has run.

## Compatibility

Extend programs that lack a dictionary component or literal type. Keep earlier valid programs and host formats intact. This proposal introduces no syntax and no new public runtime operation.

## Verification

Run the guide and an explicitly typed equivalent on both targets. Exercise each lookup with constructor calls, aliases, generic results, named arguments, callbacks, branches, mutable variables and byte arrays. Compare package and declaration orders. Reject type conflicts, unsupported keys, invisible functions and ambiguous references. Test source order with traps, early exits, empty inputs and retained values. Compare previously accepted binaries and diagnostics, including stress cases near the nesting and inference limits.

## Open questions

Inference of generic key constraints in declarations and searches across multiple overload results are outside this proposal.

## Decision and evidence

The proposed approach keeps the established key and value types whenever they suffice. A baseline of 12,600 cases accepts 4,200 explicitly typed controls and 2,130 inferred versions and rejects 4,200 incompatible variants. The implementation must preserve every previously accepted control.
