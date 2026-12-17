# RFC 0047 · Record updates

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Generic data](0004_generic_data.md), [managed values](0008_managed_values.md), [destructuring](0015_destructuring.md), [related literals](0029_related_literals.md)

## Problem

To change a single field of a record today, a caller repeats every other field and often introduces a temporary for the original. Adding a field then breaks callers that only need to preserve it. An update should describe which fields change and leave the original value available.

## Guide

```rust
struct Batch<T> { label: str, rows: [T], ready: bool }

fn main() {
  let draft = Batch { label: "draft", rows: [2, 4, 8], ready: false };
  let label = "final";
  let saved = Batch { label, ready: true, ..draft };
  let empty = Batch { rows: [], ..saved };
  println(draft.label, draft.rows, draft.ready);
  println(saved.label, saved.rows, saved.ready);
  println(empty.label, empty.rows, empty.ready);
}
```

The program prints

```text
draft [2, 4, 8] false
final [2, 4, 8] true
final [] true
```

The shorthand `label` supplies the new label. The saved batch gets its rows from `draft`. The empty batch keeps the saved label and flag. Its base also tells the compiler which kind of empty list to use.

Write `Batch { ready: true, ..draft }`. Writing `Batch { ..draft, ready: true }` is an error because the base must be last. The bare `..` in a pattern such as `let Batch { rows, .. } = saved;` keeps its existing meaning.

## Rules

- A record constructor may end with one `..expression` after zero or more comma-separated fields. Allow a trailing comma. Each explicit field may use shorthand and may appear once. Without a base, require every field as before.
- The base and result must have the same nominal struct type and the same type arguments after alias expansion. This applies even if the caller supplies every field. A type alias can name the constructor or the base. A similarly shaped struct or a union containing the right type must first be converted or narrowed.
- Explicit type arguments and a unique surrounding context supply the usual field types. In their absence, a known base type can supply context for earlier fields, including `[]`, `b"..."`, `Option::None` and lambdas. The [bounded preview](0029_related_literals.md) never runs the base. Ordinary source-order inference still checks the fields and base and can give the base its own missing type arguments. Add an annotation or explicit arguments when the evidence is incomplete.
- Evaluate written field values once from left to right, then evaluate the base once. A field can change a local read by the base. Rebinding a local does not change previously evaluated values. A return, failed `?` or trap stops subsequent evaluation. The base still runs when every field was supplied.
- Read omitted fields from that base and construct the result in declaration order. `Batch { ..draft }` may reuse `draft` directly. All values follow the usual garbage collection and sharing rules. Updating a nested field uses an ordinary nested constructor. Updating a top-level field never changes the base.
- The expression has the same layout and host interface as a complete constructor. There is no additional runtime operation, recursive copy or dynamic field lookup.

## Alternatives and costs

A separate method for each field adds generated names and needs chaining for several changes. An ordered sequence of multiple bases would require precedence rules and could discard a second base silently. One final base fits the existing expression syntax and fixes evaluation order. Updating a record still takes work proportional to its field count.

## Compatibility

The new form previously failed to parse. In the compiler’s Rust API, `ExprKind::Record` gains an optional base expression as its third field. Patterns, ranges, slices, open-ended list rests and ordinary complete constructors keep their syntax. Constructors still need parentheses immediately before the opening brace of a condition's body.

## Verification

Exercise the example and errors on both targets. Check shorthand, generic aliases, nested updates, effects and failures, references in default expressions, imports, shuffled packages and retained host results after collection. Compare a pure update with the equivalent complete constructor. Test a large iteration that retains only the current record.

## Decision and evidence

Keep a single base at the end. It makes effects predictable and keeps the update compatible with the existing field layout. Local type evidence in the base can come from a block binding, a pattern or narrowing an immutable union. If the preview reaches its limit, give the constructor explicit type arguments or annotate its result.

The [execution tests](../tests/conformance/record_updates.rs) cover the guide, short-circuiting, aliases, defaults, captures and recursive values. [Parser and checker tests](../tests/record_updates.rs) check error locations, preview limits and emitted field reads. The [package suite](../tests/order.rs) compares a pure update with its expanded form. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) keep the same [20,000 rows](../tests/fixtures/record_updates.goo) through 100,000 updates and collection. The [leaderboard](../examples/leaderboard.goo) uses an update when a player gains a score.
