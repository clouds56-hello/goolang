# RFC 0044 · Default parameter values

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Functions and dispatch](0002-language-core.md), [generic functions](0019-explicit-type-arguments.md), [local imports](0020-local-dependencies.md), [named calls](0043-named-arguments.md)

## Problem

A function that usually reads the first page of a sequence currently requires the caller to specify a starting offset. If the caller wants the rest of the sequence, it must supply a size too. Overloads can hide some of those arguments, but each combination needs an extra declaration. A default on the parameter can express the common case directly.

## Guide

```rust
fn main() {
  let titles = ["Draft", "Sketch", "Notes", "Review"];
  println(page(titles, count: 2));
  println(titles.page(skip: 2));
  println(titles |> page(1, count: 1));
  println(code(last: mark("L", 9)));
  println(code(1, 2, 3));
}

fn page<T>(items: [T], skip: i32 = 0, count: i32 = items.len() - skip) -> [T] {
  items.drop(skip).take(count)
}

fn code(first: i32 = mark("F", 3), middle: i32 = first + 1, last: i32 = mark("L", 5)) -> i32 {
  first * 100 + middle * 10 + last
}

fn mark(label: str, n: i32) -> i32 {
  print(label);
  n
}
```

This prints

```text
["Draft", "Sketch"]
["Notes", "Review"]
["Sketch"]
LF349
123
```

The written `last` argument prints `L`. Next the missing `first` prints `F`, and `middle` uses the resulting `3`. The final call supplies all three values and prints no labels.

`page(count: 2)` omits the required `items` argument. Supply it by name, as a positional argument, or as the receiver of a method or pipe.

## Rules

- A parameter of a declared function can take a default with `name: Type = expression`. Once a parameter has a default, every following parameter also needs one. Defaults do not change the restrictions on `main` and `#[test]`. Lambda parameters, function types, record fields and enum payloads keep their existing syntax.
- Type-check every default against its parameter's declared type, including defaults in unused functions and default expressions that no call evaluates. Check the expression once with the function's generic parameters and declaration package in scope. It can use constants and private helpers declared anywhere in that package.
- Earlier parameters are immutable local bindings in the initializer. The current parameter and later parameters are outside its scope. As with `let`, a same-named outer declaration remains visible until the new binding comes into scope. A discarded `_` introduces no name.
- Evaluate the receiver or pipe input and all written arguments exactly once in written order. Next evaluate each omitted default once, in declaration order, with earlier parameter values already available. Skip every supplied parameter's initializer. A default is evaluated anew on each call. An initializer may construct a closure capturing earlier parameters.
- A default acts like a separate expression-bodied function returning its parameter type. Within it, `return` finishes that initializer. The propagation operator `?` also uses that type. An initializer has no access to the caller's loops or local bindings. A trap stops the call before later defaults or the body can run.
- A direct call can omit any defaulted parameter. Positional arguments still bind a prefix. Use names to skip a parameter in the middle. Reject extra arguments and duplicate assignments. Reject missing required parameters before supplying contextual argument types.
- An omitted default provides no inference evidence. Use written inputs, including any receiver. [RFC 0049](0049-result-context.md) also allows a known result type. Every omitted parameter must have a determined type after inference. For example, a function `fn empty<T>(xs: [T] = []) -> [T] { xs }` can be called as `empty::<str>()`. In `let xs = empty();` the type of `T` is unknown. In `let xs: [str] = empty();` the annotation supplies it.
- For overloads, consider the accepted arity interval, explicit type arguments and labels. Compare specificity on the supplied parameter types in call order as in [RFC 0043](0043-named-arguments.md). When two candidates accept the same supplied types equally well, prefer the one with fewer omissions. Incomparable signatures or equal candidates tied on omissions remain ambiguous. Defaults and parameter names never distinguish otherwise duplicate declarations.
- A function value has its full positional type. The host also sees the full arity in declaration order. Only calls to declared functions in Goolang can request defaults. Both targets use positional calls after the compiler fills missing slots.

## Alternatives and costs

Restricting defaults to constants would rule out the size calculation in `page` and the capture of an earlier input. Computing one shared value at package initialization would introduce startup effects and dependencies among packages. Per-call initialization preserves explicit evaluation order and lets the compiler discard unused initializers. It adds work to calls that omit arguments.

## Compatibility

Without defaults every existing signature and call retains its meaning. Adding defaults can make a new overload applicable and can therefore change the selected implementation or cause an ambiguity. Callers can write all arguments or use labels to narrow the set. Removing a default requires an update at any call that relied on it. Changing a default has no effect on fully supplied calls.

## Verification

Run the guide on both targets. Trace argument and default effects, skips, errors and propagation. Test generic and overloaded calls, callbacks and closure captures, lexical lookup through imported aliases, tail recursion, wide signatures and nested defaults. Exercise rejected declarations even when unused. Compare fresh and optimized artifacts, shuffled and relocated packages, ordinary function values and public host interfaces.

## Decision and evidence

Use declaration-scoped initializers with static dispatch. Reserving their identities ahead of checking lets two declarations refer to each other's defaults without making compilation recursive. A call passes only the earlier parameters mentioned by an initializer. When the checked initializer is a single integer or boolean word, unit or an existing parameter, the caller can supply that value directly. Allocations and effects stay at the point of use.

The [execution suite](../tests/conformance/defaults.rs) exercises the guide, typed closures, declaration order, failures, local returns, `?` and mutually recursive calls. The [checker tests](../tests/defaults.rs) cover diagnostics, omission of unused helpers and wide signatures. [Package tests](../tests/order.rs) compare all eight artifacts with and without explicit constant arguments. [Dependency tests](../tests/cli/dependencies.rs) use a private helper in another package through a renamed import. The [host fixture](../tests/fixtures/defaults.goo) supplies fresh byte arrays and 20,000 rows with captured values to [CPython](../tests/python.rs) and [Wasm](../tests/wasm.rs).
