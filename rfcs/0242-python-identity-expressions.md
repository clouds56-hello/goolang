# RFC 0242 · Compute the right side of Python identity checks

**Status** Proposed
**Opened** 2026-12-20
**Related work** [Python identity](0231-python-identity.md), [compound guards](0232-short-circuit-narrowing.md), [shared vocabulary weights](0237-rotary-weight-tying.md)

## Problem

Checking whether two modules share a parameter currently requires a
temporary variable for the right attribute. Evaluating that variable
first can even reverse the expected order of Python properties. A
right-hand expression should run at the point of comparison, including
inside a short-circuit condition.

## Guide

Parenthesize a computed right-hand reference.

```rust
use python::builtins as py;
use python::types::SimpleNamespace;

fn main() {
  let weight = py::list([1, 2]);
  let tokens = SimpleNamespace(weight: weight);
  let head = SimpleNamespace(weight: weight);
  let state = py::dict(tokens: weight);
  println(tokens.weight is (head.weight));
  println(head.weight is (state["tokens"]));
  println(tokens.weight is not (weight.copy()));
}
```

```text
true
true
true
```

With `item: PyObject`, `item is (1 + 2)` fails type checking.
Use equality for numeric values. `item is head.weight` still
selects a field on the Boolean result of `item is head`.

## Rules

- Keep the type and name grammar after `is` and `is not`.
  If a parenthesized target does not parse as a type, parse the
  contents as an ordinary expression. In particular, a bare name,
  tuple type, union type or function type retains its existing
  meaning. A postfix after the closing parenthesis still applies
  to the test result.
- Only a `PyObject` on the left accepts a computed reference.
  Type aliases follow their underlying types. A computed right
  side must produce `PyObject`, `bool` or `NoneType`, or exit.
  A union requires a member type until a guard has established a
  Python object. An identity comparison does not narrow a union.
- Evaluate the left side first, retaining its original object.
  Then evaluate the entire right expression once in the same
  lexical context. Respect short-circuiting, captures, macro
  hygiene, early exits and exception cleanup. Compare object
  identity without equality or truth hooks. Use Python singleton
  objects for Boolean and `None` results.
- Preserve existing parsing of generic types, shifts and other
  operators when distinguishing the two grammars. When a
  parenthesized form is also a valid type, a block expression
  such as `item is ({ a | b })` can force value interpretation.
- Use the existing identity operation on both CPython hosts.
  Wasm retains union tests and continues to reject Python imports.

## Alternatives and costs

Binding postfix operations to the right of every `is` would
reinterpret existing calls on a Boolean result. A named temporary
works but requires an extra statement and careful evaluation order.
Parentheses introduce a small parsing cost at these tests.

## Verification

Exercise property and item access, function calls, throwing and
mutating operands, arbitrary singleton results, narrowing, closures,
macro scope and postfix binding. Verify mixed generic and expression
syntax, the nesting limit and malformed targets. Run both hosts
on CPython 3.12–3.14, existing portable tests and training clients.

## Open questions

Should another RFC generalize comparison chains if real Python
migration examples require them?

## Decision and evidence

Proposed to remove temporary references from parameter identity
checks without changing existing type guards.
