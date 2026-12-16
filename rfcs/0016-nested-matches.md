# RFC 0016 · Nested match patterns

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Expressions and data](0002-language-core.md), [generic data](0004-generic-data.md), [destructuring](0015-destructuring.md)

## Problem

A returned `Option<(bool, T)>` can be unpacked in one arm, but testing the flag requires a nested `match` or a guard. A guard gives the compiler no evidence that both boolean values have been handled. Several independent flags produce a similar problem.

## Guide

```rust
enum Message<T> { Data(T), Stop }
struct Entry { urgent: bool, code: i32 }
type Event = Option<Message<Entry>>;

fn label(event: Event) -> str {
  match event {
    Option::None => "empty",
    Option::Some(Message::Stop) => "done",
    Option::Some(Message::Data(Entry { code: 0, .. })) => "ignored",
    Option::Some(Message::Data(Entry { urgent: true, code })) => "urgent " + str(code),
    Option::Some(Message::Data(Entry { urgent: false, .. })) => "queued",
  }
}

fn main() {
  println(label(Option::None), label(Option::Some(Message::Stop)));
  for (urgent, code) in [(true, 0), (false, 1), (true, 2)] {
    println(label(Option::Some(Message::Data(Entry { urgent, code }))));
  }
}
```

This prints

```text
empty done
ignored
queued
urgent 2
```

In `match flags { (true, _) => 1, (_, false) => 2 }` the input `(false, true)` still needs a case. Add that pattern or a final `_`. An arm for `(true, true)` after `(true, _)` is unreachable.

## Rules

- In `match`, any tuple element, struct field, variant payload or selected union member may itself be a pattern. Resolve it against that projection's static type, including generic arguments. A struct field uses `field: pattern`. On a union, `pattern: Type` selects the member before testing its value. `None` can directly select a union's `NoneType` member.
- The subject runs once. Visit arms in source order. Test a tag before projecting its payload. Bind names only on success and run the guard once with those bindings. A false guard proceeds to the next arm. Only the successful body runs.
- A pattern is a conjunction of tests on fields. To check an arm, ask whether any input matches those tests while escaping all earlier unguarded arms. Reject an arm if there is no such input. Apply the same check to an implicit final wildcard to find missing cases. Guarded arms add no coverage.
- Treat both booleans, all declared variants and all union members as finite choices. Tuples and structs have one layout. Unit and `NoneType` each have one value. Other scalar patterns use literal equality, including equal positive and negative zeros. Require an unrestricted case to cover arbitrary numbers, strings and byte strings.
- Check only projections constrained by patterns. Tests must distinguish the same field in different variants. Unmentioned fields, recursive payloads and open scalar cases can be represented by `_`. Diagnostics give a missing pattern and identify the span of an unreachable arm. Bound the work for combinations of many independent choices and diagnose excessive analysis.
- Ordinary `let` and `for` retain the unconditional binding rules of [RFC 0015](0015-destructuring.md). Keep both target layouts and the package compilation model unchanged.

## Alternatives and costs

Guards alone already express individual tests, but proving arbitrary executable conditions exhaustive is impractical. Enumerating complete input values would expand untested fields and recursive types. Working with only the tests written in the source keeps ordinary cases small. In the worst case the number of combinations can still grow exponentially.

## Compatibility

Existing patterns retain their bindings, source order and guard semantics. This extends previously rejected subpatterns. Each backend receives ordinary conditional code, projections and equality operations. No library or host changes are required.

## Verification

Run the guide on both targets. Check variant-specific payload layouts, combinations of booleans, nested union tags, recursive data, closure captures and effects in guards. Compare checker coverage with an independent enumeration of small finite domains. Test malformed, redundant and incomplete arms, stress limits, and package permutations.

## Decision and evidence

Use field paths to keep variants distinct and avoid expanding fields that no arm inspects. The checker uses an explicit stack and a budget of four million analysis steps for each match. The [analysis tests](../tests/patterns.rs) compare all 512 subsets of boolean pair patterns with enumerated values. They also check missing examples, a 1,500-field tuple and a match that exceeds the work limit. The [execution tests](../tests/conformance/patterns.rs) run the guide, check guards and closures, and consume a 20,001-element recursive value on both targets.
