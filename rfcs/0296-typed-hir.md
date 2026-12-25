# RFC 0296 · Typed high-level intermediate representation

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Inferred type requirements](0294-type-requirements.md), [CPython addition](0295-python-i32-addition.md)

## Problem

The linked IR explains registers and control flow. It has already erased
some source distinctions and dropped unused declarations. To understand
overloads, implicit conversions and the meaning of a particular `+`, we
also need the structure that the type checker sees.

## Guide

```rust
pub fn add(a, b) { a + b }

pub fn add_integers(a: int, b: int) -> int { a + b }

pub fn add_words(a: i32, b: i32) -> i32 { a + b }
```

Run `goo hir` on this file or choose **HIR** in the playground. The three
additions resolve to Python dispatch, arbitrary-precision arithmetic and
wrapping word arithmetic. A call to `add` still produces a Python object.
To use it as an `int`, check it with `add(1, 2)$int`. Invalid programs
receive the same diagnostics as `goo check`.

## Rules

HIR is a source-oriented view of a checked package. It retains expression
structure, source byte spans, function signatures and types before target
lowering. It distinguishes omitted Python annotations, records implicit
conversions and identifies selected operations and call targets. Generic
requirements use source type parameter names and distinguish declared
and inferred constraints.

For a [standard operation](0297-standard-namespace.md), a call label such
as `std::iter::sum` gives the selected built-in name. The callee node retains
the spelling in the source, including aliases and selectors such as
`.::total`. Calls to Goo functions still identify their declarations.

For [multiple dispatch](0307-multiple-dispatch.md), `dispatch: "multi"`
and `alternatives` record the possible declarations and type arguments.
The node's type joins their results. A call that resolves to one direct
invocation keeps the existing `target` field.

For a Goo [context manager](0301-context-outcomes.md), the `With` node
shows the manager expression, the resolved `Enter` call, the body and
the resolved `Exit` call. The exit label gives the status type when
one is required. Its result type shows which errors can leave the scope.

The inspector observes the checker that produces IR. If solving a
requirement changes the lowering, only the final pass supplies the view.
Source functions remain visible even when the linker removes their
bodies. A live declaration identifies its linked function for cross-view
navigation. Synthetic lowering helpers belong to the IR.

## Alternatives and costs

Reconstructing syntax from registers loses information. A separate type
checker would duplicate overload and inference rules. Retaining syntax
and recording checker decisions on demand keeps inspection costs out of
normal builds.

## Compatibility

This adds an inspection command and a playground view. Existing IR,
target behavior and Goo syntax retain their definitions. The inspection
format may evolve during early development.

## Verification

Compare CLI and browser output. Cover Python, `int` and `i32` operations,
nested expressions, implicit conversions, overloads, generic calls,
inferred requirements, private declarations and diagnostics. Check that
inspection and normal compilation produce the same linked program.

## Open questions

Future optimization passes might consume HIR directly.

## Decision and evidence

The first version keeps the existing combined checker and lowering pass.
Backend-specific choices such as the CPython extension belong in the
bytecode view.

The [inspector](../src/check/inspect.rs) combines the final checker
decisions with expanded syntax. [CLI tests](../tests/cli/hir.rs) compare
the linked result with ordinary checking and cover repeated macro
arguments with different inferred types. The [playground checks](../site/tests/cli.ts)
compare both listings with the CLI for every example.
