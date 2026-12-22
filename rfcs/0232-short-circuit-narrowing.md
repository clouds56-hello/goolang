# RFC 0232 · Union narrowing in short-circuit expressions

**Status** Implemented
**Opened** 2026-12-20
**Related work** [condition chains](0070-condition-chains.md), [match guards](0071-match-guard-bindings.md), [negated type tests](0231-python-identity.md)

## Problem

A check for a missing value should let the programmer use that
value immediately. Today `if name is not None { name.len() }` can
read the length, but `name is not None && name.len() > 0` rejects
the same operation. Adding a conditional pattern to an `if` chain
can make this program compile by changing its intermediate scopes.

## Guide

```rust
fn label(name: str | None) -> str {
  if name is None || name.len() == 0 { return "anonymous"; }
  name.upper()
}

fn present(name: str | None) -> bool {
  name is not None && name.len() > 0
}

fn main() {
  println(label(None), label(""), label("Ada"));
  println(present(None), present(""), present("Ada"));
}
```

```text
anonymous anonymous ADA
false false true
```

Reject `name is None && name.len() > 0`. Only a missing name
can reach the length check. Likewise, a false result from
`present` alone does not prove that its argument was missing.

## Rules

- Keep the grammar, precedence, associativity and left-to-right
  short circuiting. Evaluate each reached operand once. A direct
  `is` or `is not` test of an immutable local union can refine
  its type for both outcomes. Use lexical identity, including
  macro hygiene. Mutable locals, field reads, arbitrary calls
  and Python identity comparisons yield no such evidence.
- Negation `!` swaps the outcomes. For `a && b`, check `b` with
  the successful refinements of `a`. Success combines the two
  successful paths. Failure conveys no new information. For
  `a || b`, check `b` with the failed refinements of `a`.
  Failure combines both failures. Success conveys no new
  information. Keep any refinements already in force on entry.
  This rule deliberately avoids reasoning about all possible
  ways to arrive at the same result.
- Intersect successive restrictions on one name. Within one
  Boolean expression, a repeated direct test of an original union
  member remains a tag test, even if an earlier operand left
  a single alternative. This keeps `x is A || x is B` valid for
  `A | B`. Check unreachable operands as usual without creating
  an empty type. A new binding or a new statement can test the
  extracted Python object for identity.
- These rules apply within any Boolean expression. A saved
  Boolean carries no information about other variables. Do not
  export facts from a call, an equality, or an arbitrary block
  returning a Boolean.
- At an `if`, use the facts guaranteed for each branch. When
  only one branch reaches the continuation, keep its refinements
  for the rest of the enclosing block. Branch-local declarations
  never escape. In a chain containing conditional bindings, use
  each success in the remaining tests and successful body. Keep
  the outer scope on failure and after the chain.
- Use successful conditions in comprehension filters and the
  existing binding chains of `while` and `match`. Preserve
  [RFC 0071](0071-match-guard-bindings.md) for an ordinary
  Boolean `while` or match guard. Its later operands see
  refinements, and the loop or arm body keeps the declared types.

## Compatibility and costs

A call in a refined scope can now select a more specific overload.
An inferred list can have a narrower element type. Give a local
or a list an explicit union type to retain the previous choice.
Each compiler target can use its existing tag tests, payload
access and tag remapping. Narrowing on a conditional path must
never read a projection that was only initialized on another path.
Keep the type preview bounded and consistent with ordinary checking.

## Alternatives

Splitting conditions at `&&` in the parser would miss disjunction,
negation, parentheses and uses outside control statements. A full
flow graph could additionally join facts common to several paths.
The conservative rules above cover optional values with no new
syntax or changes to mutable bindings.

## Verification

Exercise the guide on all three targets. Test nesting, overlapping
tests, multiple names, captures, shadowing, early returns, loop
transfers and overload selection. Check failure paths, side effects
and skipped calls. Preserve Python identity and the existing plain
guard behavior. Rebuild the training workload and installed clients.

## Open questions

Would joining common facts across alternatives justify a more
complex inference rule?

## Decision and evidence

Implemented. The [condition checker](../src/check/conditions.rs)
tracks the guaranteed projections for each outcome. Only a path
known to have run a projection may reuse it. The
[type preview](../src/check/related/scopes.rs) applies the same
rules while inferring element and callback types. Preserve the
existing plain guard and `while` body scope and support repeated
member tests to avoid breaking two-member disjunctions.

[Portable checks](../tests/conformance/short_circuit.rs) cover the
guide, tag remapping, closures, shadowing, overload selection, loop
transfers, multiple surviving bindings and 19 rejected cases.
[Python clients](../tests/fixtures/python_identity.py) check that
Python `None` selects the missing arm even through `PyObject`. An additional
local comparison evaluated 120 generated expressions on 32 inputs
each. All 3,840 results matched the independent Boolean evaluator
on bytecode, Wasm and native Linux.

Debug and release verification each passed 4,830 checks across
CPython 3.12 through 3.14. The additional release native run
passed 1,070 checks. The 550 reproduced binaries matched and
the tensor tests, all three rotary suites and both training
wheel formats passed.
