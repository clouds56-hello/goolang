# RFC 0135 · Inferring results from contextual callbacks

**Status** Implemented, extended by [RFC 0136](0136-contextual-lambda-inputs.md)
**Opened** 2026-12-18
**Related work** [Result context](0049-result-context.md), [Uniform calls](0083-uniform-calls.md), [Argument context](0099-argument-context.md), [Named callbacks](0105-named-callbacks.md), [Loop sources](0131-loop-sources.md), [Contextual callbacks](0134-contextual-callbacks.md)

## Problem

A function can require an `iter` callback from a source type `S` to a list of elements `T`. A caller knows `S` and its method returns `[i32]`. Today `collect(batch, Batch::<i32>::iter)` determines the element type. Omitting that very same callback requires repeating its result in a type annotation. A generic algorithm should be able to use the method's declared result.

## Guide

```rust
struct Batch<T> { rows: [T] }

impl<T> Batch<T> {
  fn iter(self) -> [T] { self.rows }
}

fn collect<S, T>(source: S, using iter: (S) => [T]) -> [T] {
  [row for row in source]
}

fn main() {
  let batch = Batch { rows: [3, 5, 8] };
  let values = collect(batch);
  println(values, values.sum());
  let words = Batch { rows: ["tea", "mint"] };
  println(words.collect());
}
```

```text
[3, 5, 8] 16
["tea", "mint"]
```

In the first call, `batch` fixes `S` as `Batch<i32>`. Its `iter` takes that receiver and returns `[i32]`. Matching `[T]` to `[i32]` fills `T` with `i32`. The second call uses the same code for strings. An imported function or a local callback can provide the same information.

A missing input needs a different remedy. In `fn format_with<T>(using label: (T) => str) -> (T) => str { label }`, the call `let f = format_with();` still lacks an input type. Goo needs that type before it can decide whether to use a receiver method. Given a function `label` on integers, write `format_with::<i32>()` or `format_with(label)`. Passing the argument explicitly gives the call the whole callback type.

## Rules

- Extend [RFC 0134](0134-contextual-callbacks.md) at direct calls where arity, labels and explicit type arguments leave one possible parameter layout. Keep existing type evidence from the expected result and every written argument. A callback lookup cannot select the enclosing overload. With several layouts, callers can supply a callback or pin the signature explicitly.
- For an omitted `using` parameter, require every callback input type to be known. Zero inputs satisfy this condition. Treat a type parameter of the caller as a fixed type in this comparison. Leave ordinary expression defaults out of inference.
- Use the usual unbound method or lexical function reference with those inputs. Preserve method priority, accessibility, imports and shadowing. Require the exact callback inputs. A function with its own optional arguments still exposes all of them. An overloaded or generic reference uses the existing selection rules. If its result also needs more information, an explicit type or argument can supply it.
- When [RFC 0307](0307-multiple-dispatch.md) selects several implementations for the same callback, infer its result from their joined result types. Planning the call performs no runtime instance checks.
- Match the declared callback result against the reference's result using ordinary generic inference. This can infer several parameters inside a tuple, list, named type or another function type. A failed match contributes no bindings. Never replace a known argument. The full callback must ultimately match every position after substitution.
- A new binding can establish an input for a second callback. Consider that callback again even if it appears earlier in the parameter list. For example, `using render: (U) => R, using parse: (T) => U` can establish `U` before `R` from a known `T`. A cycle with no known starting point requires explicit information. Keep the existing bounds on inference work and expanded types.
- When considering neighboring arguments, leave an overloaded callback's result open for stronger type information. For example, `first(get(3), "tea")` can still use the string to constrain `get` when `first` needs matching arguments. A uniform call checks for a possible method on the independently inferred receiver before applying a free function's parameter types.
- These steps inspect types only. Keep execution in source order. Written arguments run once, followed by omitted slots in declaration order. A callback can read a local at that point. Its body runs only when invoked, and captured values keep their normal lifetime.

## Alternatives and costs

Explicit type arguments and result annotations already settle many cases. They stay useful for ambiguous callbacks. Inferring a missing input from an arbitrary function with the desired name could make the selected receiver depend on an import that a method would have shadowed. Starting with known inputs keeps lookup predictable.

A single pass over the callbacks would be simpler but would make a chain depend on the order of optional parameters. Waiting on each unresolved input takes extra compiler storage. It avoids repeatedly checking every callback when one type becomes available.

## Compatibility

The syntax and host signatures stay the same. Some previously rejected calls now compile. A newly known receiver can change dispatch. Suppose `get(3)` independently returns `Row` and both `Row::score` and a free `score` are in scope. Previously the free function could supply the missing type for `get`. Now both `get(3).score()` and `score(get(3))` choose the method. Write `metrics::score(get(3))` to pin the free function or give `get` an explicit result context. Private or incompatible methods keep their ordinary diagnostics.

The generated Python bytecode and WebAssembly still pass ordinary function values. No change to the public Rust syntax tree, object representation or calling convention is required.

## Verification

Compare omitted callbacks with fully specified calls. Exercise nested results, aliases, file and block imports, private methods, re-exports, overloads, result hints, argument ordering, cycles, captures and failure propagation. Compare shuffled builds and check both targets at the type size and nesting boundaries. Exercise long dependency chains in both parameter orders.

## Open questions

Should inference eventually handle calls with several layouts when written argument types alone rule out all but one? This proposal keeps the existing overload decision independent of callback lookup.

## Decision and evidence

The initial prototype matched all 24,576 fully specified controls. A separate argument check exposed an overloaded callback that selected an integer before a later argument could supply a string. Deferring the choice during that preview retained all 16,200 earlier successes in 29,160 mixed cases. Test method collisions separately because newly available receiver types can change the selected operation.

Adopt result inference with known inputs. The [readings example](../examples/readings.goo) infers the loop item first and then the measurement. The [execution tests](../tests/conformance/using_result.rs) cover generic results, dependency order, method collisions and evaluation order. The [package checks](../tests/cli/modules.rs) cover private methods and suggested imports. The [host fixture](../tests/fixtures/using_result.goo) checks that returned functions keep their captured values. A reverse chain of 1,024 callbacks ran on all five hosts.
