# RFC 0019 · Explicit type arguments in expressions

**Status** Implemented, function references extended by [0105](0105-named-callbacks.md) and placeholders by [0137](0137-type-argument-placeholders.md), defaults by [0139](0139-type-parameter-defaults.md)
**Opened** 2026-12-16
**Related work** [Generic data](0004-generic-data.md), [contextual literals](0014-contextual-byte-literals.md), [generic aliases](0018-generic-aliases.md)

## Problem

A generic function that creates an empty result may have no value arguments from which to infer its type. A reference to a generic function has a similar problem. A constructor or empty collection often needs a temporary binding with a type annotation.

## Guide

```rust
fn main() {
  let empty = missing::<int>();
  let ids = [1n, 2n, 3n].map(identity::<int>);
  let change = identity::<bytearray>;
  let mut data = change(b"goo");
  data[0] = 71;
  let box = Boxed::<int> { value: 1 << 80 };
  let totals = dict::<str, int>().insert("visits", 3);
  if let Option::None = empty { println("empty"); }
  println(ids, data.decode(), box.value);
  println(totals["visits"], 4.identity::<int>());
}

fn missing<T>() -> Option<T> { Option::<T>::None }
fn identity<T>(value: T) -> T { value }
struct Boxed<T> { value: T }
```

This prints

```text
empty
[1, 2, 3] Goo 1208925819614629174706176
3 4
```

`identity::<int>("hello")` is rejected. Select `identity::<str>` or omit the type argument to infer it. In a type position continue to write `Option<int>`.

## Rules

- Use `name::<A, B>` in expressions to supply all type arguments in declaration order. The `::` marker separates specialization from comparisons and shifts. Type arguments may contain nested applications, functions, tuples, unions and in-scope type parameters. Reject empty argument lists, incomplete applications, unexpected parameters and unknown types.
- Specialize a named function in a direct call, as a value or in a dot call. Pass each argument once in the ordinary evaluation order, with the specialized parameter type as context whenever the signature is unique. A reference such as `identity::<int>` is an ordinary function value. A local value shadows the package function as usual. A local function value already has a fixed type.
- With overloads, explicit type arity filters the candidates before ordinary argument matching. A specialized reference requires a single candidate after that filter. A call still needs a unique most specific applicable signature. Multiple candidates do not supply competing literal or lambda hints.
- Write `Boxed::<int> { value: 1 }` or `Result::<int, str>::Ok(1)` for nominal constructors. Alias names take their own parameters. Patterns continue to infer from the matched subject. Resolve each explicit argument in the caller's type environment. A caller's generic parameter stays fixed throughout the application.
- Explicit `list`, `dict`, `set` and `frozenset` constructors accept the same type arguments as in type positions. This includes empty constructors. Check both the input and the constructed type. [RFC 0112](0112-qualified-callbacks.md) also permits these constructors as typed callbacks. The remaining built-ins have no declared type parameter list.
- In an inferred direct call with a unique arity, a lambda can use known input types from previous arguments even when its result remains unknown. Infer the remaining result from its body. For example, `apply(3, n => str(n))` can infer `A = i32` and `B = str` for `fn apply<A, B>(x: A, f: (A) => B) -> B`.
- All applications use the existing shared function body, GC, calling convention and data layout. Type arguments are erased before emission. No runtime type objects, added arguments or duplicate function bodies are needed.

## Alternatives and costs

Writing `f<T>(x)` would conflict with chained comparisons. The marker adds two characters but leaves the expression parser independent of package declarations. Supplying only a result annotation cannot resolve every parameter. Placeholder arguments and partial specialization would need further inference rules.

## Compatibility

Existing inferred calls retain their dispatch and evaluation order. Previously ambiguous generic callbacks can be written explicitly. The extra lambda context applies when an input signature is already determined and no complete hint was available.

## Verification

Run the guide and check generic function references, caller parameters, aliases, overloaded calls, empty collections, nested angle brackets, side effects, direct and dot forms, forward declarations, callback inference and erased output on both targets. Reject changes of type through a supposedly fixed parameter and ambiguous references.

## Decision and evidence

Choose `::<...>` in expressions to keep ordinary comparisons independent of declarations. The [type checks](../tests/specialization.rs) exercise diagnostics and compare explicit and inferred code byte for byte. The [execution suite](../tests/conformance/specialization.rs) covers aliases, higher-order calls, nested types, callback inference, effect order, typed constructors and recursive calls. The [closure example](../examples/closures.goo) stores a specialized generic function.
