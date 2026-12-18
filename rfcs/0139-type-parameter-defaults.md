# RFC 0139 · Default type parameters

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Generic data](0004-generic-data.md), [Generic aliases](0018-generic-aliases.md), [Explicit type arguments](0019-explicit-type-arguments.md), [Associated functions](0056-associated-functions.md), [Placeholders](0137-type-argument-placeholders.md)

## Problem

Most operations in a package may use the same error type. An alias like `type Reply<T> = Result<T, str>;` gives that convention a name. An operation with a numeric error code must then switch to `Result` or use a second alias. We want a single name that expresses the usual choice and still accepts other error types.

## Guide

```rust
type Reply<T, E = str> = Result<T, E>;

fn divide(n: i32, by: i32) -> Reply<i32> {
  if by == 0 { Reply::Err("zero") } else { Reply::Ok(n / by) }
}

fn scaled(n: i32, by: i32) -> Reply<i32> {
  Reply::Ok(10 * divide(n, by)?)
}

fn main() {
  let coded = Reply::<i32, i32>::Err(7);
  println(scaled(8, 2), scaled(8, 0), coded);
}
```

```text
Result::Ok(40) Result::Err("zero") Result::Err(7)
```

In the two functions, `Reply<i32>` expands to `Result<i32, str>`. The `?` operator can pass the text error straight through. The third call sets the error type to `i32`. You can also write `Reply::<_>::Ok(42)` to infer the success type while choosing the usual error type.

A default can refer to earlier parameters. For `struct Entry<K, V = K> { key: K, value: V }`, the annotation `Entry<str>` gives both fields type `str`. A value with a string key and an integer count needs `Entry<str, i32>`. Writing `Entry<K = V, V>` would depend on a later choice. Put the required parameters first.

## Rules

- Declare defaults using `= Type` on a trailing sequence of parameters of a `struct`, `enum` or `type`. Keep the existing rules for unique names and shadowing. Check the declaration even if every use spells out every argument. All alias parameters must still occur in the expanded alias body.
- Resolve each default in the declaring file. Earlier parameters, file imports and qualified names are in scope, independently of declaration order. Reject references to the parameter itself and to later parameters. A caller's local declarations cannot change the meaning of a default.
- In type positions, supply at least the required prefix and at most the full number of parameters. Use just the type name when every parameter has a default. Apply defaults from left to right. Given `Row<A, B = [A], C = Option<B>>`, `Row<str>` uses `[str]` and `Option<[str]>`. With `Row<str, bool>` the last argument becomes `Option<bool>`.
- In expressions a written `::<...>` on the type name makes the same choice. A supplied `_` requests inference for that position. Each reference to it in a later default denotes the same unknown. Thus `Entry::<_> { key: 2, value: "two" }` is inconsistent. Use `Entry::<_, _>` for independent inference. Apply this rule to constructors, updates, associated calls and references, including paths through aliases.
- A constructor with no argument list after the type name keeps ordinary inference from its context and fields. For instance, `let p: Reply<i32, bool> = Reply::Err(false);` works. Without any context, `Reply::Ok(42)` leaves the error type unknown. Give the binding a type or use `Reply::<_>::Ok(42)`. Patterns still match the actual type of their subject.
- A function's own generic parameters follow the existing inference and overload rules. `impl<K, V> Entry<K, V>` covers every instantiation, including those using defaults. Keep every owner parameter in the `impl`. Built-in declarations retain their current arity.
- Follow only dependencies that expansion needs. For `struct Node<T = Node<str>> { item: T }`, `Node` expands to `Node<Node<str>>`. The inner application supplies its own argument. `struct Node<T = Node> { item: T }` is a cycle. Reject cycles through aliases and omitted arguments, with the same depth and size limits as other type applications.
- Defaults are types. They run no code, introduce no extra type identity and require no extra parameters in Python or WebAssembly. Check dictionary keys, unions, overload signatures and implementation visibility after substitution as for fully written arguments.

## Alternatives and costs

Separate aliases are useful when the two cases mean different things. A shared name with an optional argument better describes a single convention. Treating every omitted argument as an inference request would leave `Reply::<i32>::Ok(42)` without an error type. Using defaults before inference in a bare constructor could override a field type or a result annotation. The distinction between `Entry::<_>` and `Entry::<_, _>` makes both choices explicit.

Tracking defaults independently adds work during resolution. Treating the entire declaration as a single dependency would reject some terminating expansions. A chain of dependencies for each optional suffix keeps the number of edges per type use bounded.

## Compatibility

The syntax is additive. Existing declarations retain their argument counts. Adding a default to a declaration permits shorter applications. Changing or removing a default can change or invalidate those applications in dependent packages. Spell out an argument to keep its meaning across such a change.

Rust clients inspecting the syntax tree will see `TypeParameters` in the first field of `ItemKind::Struct`, `ItemKind::Enum` and `ItemKind::Alias`. Use `names` for all parameters and `defaults` for the optional suffix. `Environment::type_arity` still reports the full number of parameters.

## Verification

Compare shortened paths with equivalent aliases and full applications. Test successive defaults, repeated and reordered parameters, contextual placeholders, calls, function values, dictionary constructors, updates and propagation. Check import boundaries and reorder dependent files. Cover invalid positions, cycles, duplicate overloads, excessive expansion and uninferred placeholders. Compare function signatures, runtime output and emitted bytes on both targets.

## Open questions

A bare constructor might eventually use a default when a parameter remains unknown after inference. That would require deciding how much evidence to collect from surrounding literals and callbacks. Function parameter defaults at the type level would also need rules for overloads.

## Decision and evidence

Accepted. A written type or owner path can omit a defaulted suffix. Representing that path as a shorter template gives repeated and dependent parameters the same behavior as an explicit alias. See the [resolution checks](../tests/aliases.rs), [module order checks](../tests/order.rs) and [execution tests](../tests/conformance/type_defaults.rs).

The prototype compared 51,840 pairs of programs. All 41,472 accepted pairs agreed on signatures and bytes. Both forms rejected the remaining pairs for missing inference evidence. A case where `A<K = B, V = i32>` and `B<X = A<i32>>` refer to each other showed why a supplied prefix must skip the corresponding defaults. The revised resolver accepts that pair and rejects a genuine cycle through an omitted argument.
