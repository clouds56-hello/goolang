# RFC 0056 · Associated functions

**Status** Implemented, function references extended by [0105](0105-named-callbacks.md)
**Opened** 2026-12-17
**Related work** [Package compilation](0001-package-compilation.md), [generic aliases](0018-generic-aliases.md), [explicit calls](0019-explicit-type-arguments.md), [local dependencies](0020-local-dependencies.md), [named arguments](0043-named-arguments.md), [defaults](0044-default-parameters.md)

## Problem

A point, a label and a packet can each have a `new` function. A package-wide name needs a prefix or a set of overloads that can be distinguished by input type. Two parameterless constructors cannot be distinguished that way. We need a way to group functions with a type without giving their source file special status.

## Guide

```rust
fn main() {
  let pair = Pair::both(7);
  let label = Label::from_count(3, prefix: "part");
  println(pair.left, pair.right, label.text);
  let create = Label::from_count;
  println(create(4, "line").text);
  println(Mark::parse(true) == Mark::Ready);
}

impl Label {
  fn from_count(n: i32, prefix: str = "item") -> Self {
    Self { text: f"{prefix} {n}" }
  }
}

impl<T> Pair<T> {
  fn both(value: T) -> Self {
    Self { left: value, right: value }
  }
}

impl Mark {
  fn parse(ok: bool) -> Self {
    if ok { Self::Ready } else { Self::Missing }
  }
}

struct Label { text: str }
struct Pair<T> { left: T, right: T }
enum Mark { Ready, Missing }
```

```text
7 7 part 3
line 4
true
```

Write `Label::from_count(3)` to get `Label { text: "item 3" }`. The call `from_count(3)` requires a separate function in the current scope. The declaration in `impl Label` belongs to `Label`. A call to `Self::from_count` inside that block refers to the same function. When stored in `create` the function takes both arguments, following the existing rules for defaults.

For a generic owner and a generic function, put type arguments on the part that declares them. Given `impl<T> Boxed<T>` with `fn convert<U>(value: U, f: (U) => T) -> Self`, the call `Boxed::<str>::convert::<i32>(7, n => str(n))` fixes both groups. A direct call can infer either group when enough information is available. Supply the block arguments explicitly if neither the parameters nor the result reveal them. For example, a parameterless `Boxed::count() -> i32` on this type needs `Boxed::<str>::count()`.

## Rules

- An `impl` block contains function declarations for a struct or enum defined in the same package. Place it before or after the type or split its functions over multiple blocks and files. The checker collects all declarations first. An empty block is an error.
- Use `impl Name` for an ordinary type and `impl<A, B> Name<A, B>` for a type with two parameters. Bind all type parameters in order. The local spelling may differ from the type declaration. Repeated, missing, reordered and specialized target parameters are errors. An alias, imported type or built-in cannot be the target of a new implementation.
- The block parameters are in scope throughout each function. Function type parameters follow the block parameters and share the same uniqueness and shadowing rules. Within a block `Self` in a type, constructor, pattern or qualified path stands for the implementing type with its current arguments. Write the actual type name when different arguments are wanted. `impl` and `Self` remain available as ordinary names outside these contexts.
- Associated names are separate from the surrounding package and from functions on other types. Apply ordinary function uniqueness and `multi fn` overload rules within each type. For example, `enum Sign { Plus } impl Sign { fn Plus() {} }` is rejected because `Sign::Plus` already names a variant. A function named `main` inside an implementation is an ordinary associated function. Keep `#[test]` declarations at package scope.
- A private function is visible throughout the defining package. `pub fn` makes the function accessible through the type in other packages. Import the type, optionally renaming it. No separate function import is needed. Associated functions have no independent host export. A public package function can expose a chosen host signature.
- An expression path can use `Type::function` or `Type::<A>::function::<B>`. A path naming an enum variant retains the existing constructor behavior. Pass positional or named arguments with the existing left-to-right order. Default expressions run in declaration order after the written arguments.
- A type alias selects the underlying functions. Substitute its template into each signature before inferring arguments, preserving fixed, reordered, nested and repeated types. A function value needs a single signature with explicit type arguments for any remaining generic parameters. Its type contains all parameters, including the ones with defaults.
- This RFC covers type-qualified calls. All parameters are written with types. Dot calls keep their existing meaning. The receiver shorthand `fn f(self)` is a separate design step.

## Alternatives and costs

Ordinary names such as `make_label` are adequate for one factory. Qualifying the name addresses collisions across types and keeps constructors near the type in documentation. A separate source file or an implementation per file would constrain package layout. Allowing extensions to arbitrary external types requires rules about which package supplies a function at a particular call site. Collecting names in the defining package provides one namespace per nominal type.

## Compatibility

[RFC 0104](0104-public-overloads.md) allows groups of public associated functions. Write `pub multi fn` for every candidate on the type.

No new global keywords are needed. Existing variant paths, struct construction and package functions keep their meaning. The two bytecode emitters can use the existing direct calls and closures. The feature introduces no object layout, collector or host API changes.

## Verification

Run the guide. Exercise mutually recursive associated functions, split implementations, fields, constants, variants, interpolated expressions, defaults, named arguments and stored function values. Check generic owner and function arguments separately and in combination. Compare artifact bytes across member permutations and relocated packages. Check private access, duplicate functions, aliases, malformed targets, missing types, unused bodies and explicit argument errors. Verify host exports and both targets on all supported runtimes.

## Decision and evidence

Place the function in the type’s namespace and reuse the ordinary direct call and function value representations. This keeps declaration order independent of source layout and lets imports and aliases share implementations. The [invoice example](../examples/invoice/packages/model/src/constructors.goo) declares a public constructor separately from its struct. The [order producer](../examples/invoice/packages/orders/src/order.goo) imports the type and the [billing package](../examples/invoice/packages/billing/src/totals.goo) renames it.

The [checker](../src/check/calls/targets.rs) applies the owner’s arguments before inferring the function’s own parameters. The [conformance cases](../tests/conformance/associated.rs) exercise both groups, aliases, context from later calls, recursion and default evaluation. [Negative tests](../tests/check.rs) check malformed targets, conflicting names and `Self` patterns. [Package tests](../tests/packages.rs) check visibility and [order tests](../tests/order.rs) compare application and test artifacts across layouts. Both [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) verify the [public wrappers](../tests/fixtures/associated.goo) and a closure retained across collection.
