# RFC 0224 · Several managers in one with header

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python managers](0148-python-contexts.md), [Goo managers](0150-core-context-managers.md), [protocol attributes](0151-protocol-methods.md)

## Problem

The [rotary decoder](../workloads/rotary_lm/src/generation.goo)
saves random state, disables gradients, controls precision and
restores individual training flags. Four managers cover the same
operation. A single header can express the order without forcing
the model call four indentation levels deeper.

## Guide

Use commas between the managers that share a body. Each entry
can use earlier bindings. Run this example on Wasm or either
Python-capable host.

```rust
struct Stage { number: i32 }

fn stage(number: i32) -> Stage { Stage { number } }

impl Stage {
  #[protocol(enter)]
  fn start(self) -> i32 {
    println("start", self.number);
    self.number
  }

  #[protocol(exit)]
  fn finish(self) { println("finish", self.number); }
}

fn main() {
  with a = stage(1), b = stage(a + 1), stage(b + 1) {
    println("body", a, b);
  }
}
```

```text
start 1
start 2
start 3
body 1 2
finish 3
finish 2
finish 1
```

`with a = stage(b), b = stage(2) { ... }` fails if no outer `b`
exists. The second binding starts only after its own successful
entry. `with stage(1), { ... }` is also an error.

## Rules

- A `with` statement has one or more comma-separated items and a
  block. Each item is a manager expression optionally preceded by
  `name =` or `_ =`. Require another item after every comma.
  A newline has no effect. Commas within expressions keep their
  usual roles, including in calls and generic arguments.
- Use the existing context statement lookahead. In particular,
  `with(x)` remains a valid call and `{with(x), y}` remains a set
  expression. A grouped first manager before a comma therefore
  needs an explicit binding, such as
  `with _ = (Stage { number: 1 }), stage(2) { ... }`.
  Parenthesize a record literal as usual. Do not reinterpret a
  tuple expression as a list of managers.
- Give `with x = a, y = b { body }` exactly the meaning of
  `with x = a { with y = b { body } }`. Apply the same rule to
  the rest of a longer list. Enter each manager once from left to
  right. The immutable result binding is visible in later items
  and in the body. The usual rules for shadowing, lexical protocol
  lookup, macros and body-local imports apply. A binding in the
  body cannot supply a protocol in the header.
- Leave only successfully entered managers, once each, in reverse
  order. If evaluating or entering a later manager fails, earlier
  managers still run their exits. Apply [status hooks](0301-context-outcomes.md),
  `return`, `!`, loop transfers, Python exception suppression and chaining
  as in the explicit nesting. Keep the existing limits on hard traps.
- Count each additional item against the ordinary parser nesting
  limit. Preserve the source position of each expression and
  binding for diagnostics. Reuse the existing syntax tree for
  nested statements. This needs no new instructions or ABI.

## Alternatives and costs

A separate group protocol would have to represent unrelated entry
types and partial failure. Parsing the list into nested statements
keeps a single implementation of those behaviors. A whole-list
parenthesis convention could consume existing calls or tuples.
Requiring a binding or `_ =` on a grouped first expression before a comma
keeps those spellings available.

## Compatibility

Existing single-manager statements and ordinary function calls
keep their meaning. Goo-only contexts work on all targets. Mixed
headers that use CPython still require a Python-capable host.

## Verification

Run the guide, compare grouped and nested artifacts, check nesting
bounds and invalid bindings and preserve calls named `with`. Test
later managers that read a previous binding, protocol visibility,
early exits, failed entry, cleanup errors, suppression and chaining.
Exercise mixed Python and Goo managers in bytecode and compiled
extensions. Convert the training and generation scopes, rerun their
checks and verify both wheel types.

## Open questions

Patterns in bindings and asynchronous managers remain separate
design questions.

## Decision and evidence

On 2026-12-22 each item adopted the [binding prefix](0150-core-context-managers.md)
to keep mixed headers consistent with single managers. For example,
the training loop uses `with side = warmup, cuda::stream(side)`.

Implemented by [parsing](../src/parser.rs) each additional item
inside a nested block. The existing checker and emitters handle
evaluation, binding scope and cleanup on every target. Looking for a
block after `with(x)` preserves calls in set expressions.
The grouping affects no existing binary format.

The [guide and control-flow cases](../tests/conformance/contexts.rs)
passed on Wasm, Python and native Linux. [Order checks](../tests/order.rs)
matched grouped and nested programs and suites on Wasm and all
three Python versions. The guide also produced byte-identical native
executables. [CLI checks](../tests/cli/contexts.rs) covered lexical
lookup, invalid forms, set literals and bounded nesting. Mixed
headers matched [Python's behavior](../tests/contexts.py) through
entry, failure, chaining, suppression and reentry in bytecode and
extensions on CPython 3.12 through 3.14.

The [training report](../examples/training_report.goo) and all
executable guide snippets passed. The [CUDA warmup](../workloads/byte_lm/src/steps.goo)
matched eager weights, losses and sampling in ten graph cases each
for FP32 and BF16 on an RTX 3080 Ti. Both installed wheel types,
validation, adapter merging, generation and the rotary training
command passed their regression checks. Release and debug verification
each passed 4,770 checks. Comparing both builds produced 550 identical
artifacts and ran the examples on six hosts.
