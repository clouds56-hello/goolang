# RFC 0295 · Automatic i32 addition on CPython

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Targets](0003-targets.md), [Python arithmetic](0207-python-arithmetic.md)

## Problem

CPython represents Goo `i32` values as Python integers. Implementing a
signed wrapping addition with several Python arithmetic operations costs
more than the addition itself. Requiring a source import for every
optimized operation would tie portable code to one backend.

## Guide

```rust
pub fn increment(x: i32, step: i32) -> i32 {
  x + step
}

fn main() {
  println(increment(2147483647, 1));
}
```

This prints `-2147483648`. The same source works with or without the
optional PyO3 extension. To use arbitrary precision instead, give both
arguments and the result type `int`. Passing `True` from Python to
`increment` raises `TypeError`. Pass an integer such as `1`.

## Rules

Only a reachable wrapping integer addition requests the helper. Resolution
and overload selection precede the optimization. A dynamic Python `+`,
an `int` addition, concatenation and user-defined addition retain their
existing behavior. Wasm and native code still use word arithmetic.

The CPython module binds a private callable once at initialization. It
uses `_goo_runtime.add_i32` when available. If the runtime is absent, the
module supplies the operation in its own bytecode. A broken installation
must surface its error. No source binding or compiler-time import is needed.

The helper takes two exact Python integers, keeps the low 32 bits and
returns the signed 32-bit sum as an exact Python integer. It accepts
arbitrarily large positive and negative operands at a Python entry point.
Goo can pass both arguments directly through an exported function whose
entire body adds those two inputs. The wrapper retains Python parameter
names. Default arguments, additional work and other results use the
ordinary wrapper rules. Evaluation order and exceptions are preserved.

## Alternatives and costs

An ordinary Python import requires explicit result validation at the call
site. The compiler knows the return contract of this intrinsic. Making the
extension optional costs a module lookup and a small fallback, while
preserving standalone distribution.

## Compatibility

Existing source, wheels and callers need no changes. Installing the
accelerator is a host choice. The optional extension is a separate Rust
crate so the compiler, site and portable runtimes do not link Python.

## Verification

Exercise the same bytecode in isolated interpreters with and without the
extension. Check signed boundaries, wide inputs, invalid types, keyword
calls, nested addition, dead code and initialization errors. Compare
ordinary dynamic and arbitrary-precision addition across all supported
CPython versions. Check the example on portable targets.

## Open questions

Additional operations need their own evidence of a benefit.

## Decision and evidence

The implementation uses PyO3 and keeps `+` as the only operation required
in Goo source. Local measurements motivated combining argument handling
and arithmetic where an entire exported body can delegate to the helper.
The [emitter](../src/python/runtime.rs) selects the [optional helper](../python_runtime/src/lib.rs).
The [integration test](../tests/fixtures/python_runtime.py) checks both
paths on identical bytecode.
