# RFC 0134 · Contextual callback parameters

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Default parameters](0044-default-parameters.md), [Receiver methods](0057-receiver-methods.md), [Uniform calls](0083-uniform-calls.md), [Named callbacks](0105-named-callbacks.md), [Prelude callbacks](0111-prelude-callbacks.md), [Loop sources](0131-loop-sources.md)

## Problem

A shopper might want the total cost of some lines or just the number of items. A generic function can handle both if it takes a function from one line to an integer. Passing `Line::cost` at every call feels repetitive when the type already has a `cost` method. Can the function declare the operation once and let each caller choose its implementation?

## Guide

```rust
struct Line { count: i32, price: i32 }

impl Line {
  fn cost(self) -> i32 { self.count * self.price }
}

fn total<T>(items: [T], using cost: (T) => i32) -> i32 {
  let mut due = 0;
  for item in items { due += item.cost(); }
  due
}

fn main() {
  let bill = [Line { count: 2, price: 5 }, Line { count: 3, price: 4 }];
  println(total(bill));
  println(bill.total(cost: line => line.count));
}
```

```text
22
5
```

The first call finds `Line::cost` and passes it to `total`. Inside `total`, `item.cost()` calls the parameter with a value of type `T`. The second call passes a lambda to count two items on one line and three on the other. It skips lookup entirely.

A simple integer price has no `cost` method. Without a `cost` function in scope, `total([8, 9])` fails at the call. Write `total([8, 9], cost: n => n)` or bring `fn cost(n: i32) -> i32 { n }` into scope. If that function lives in `rates.goo`, use `use rates::cost;` where you call `total`. Importing `total` alone leaves `cost` outside that scope.

## Rules

- In a declared function, method or associated function, `using name: Type` introduces a single named callback. Resolve aliases before requiring a function type. Reject a discard, destructuring, a receiver and a second default on this parameter. Ordinary defaults and `using` parameters may be interleaved after all required parameters. Reserve `using` as a marker only before a name here. A parameter named `using` still works.
- The body sees a normal immutable parameter. Check the body once against its declared types. A method known on a concrete input type retains its usual priority in that body. A generic `T` with no such known method can call the local callback with either uniform spelling. Another parameter, a lambda or a later initializer can use it as an ordinary function value.
- A direct call can supply the value by position or by label, with ordinary type checking and evaluation order. Treat an omission like a default for arity, labels and overload ranking. Infer the callback's full type from the signature, supplied arguments, explicit type arguments and normal result context. Diagnose any unresolved parameter just as for an omitted ordinary default. Select the enclosing overload before looking up callbacks. Failure to find a callback does not reopen overload selection.
- At an omission, look for a receiver method of that name on the first callback input type, if present. Take the method as an unbound function including its receiver. Respect access rules. An associated function without a receiver requires an explicit reference. A field would need a specific object and cannot supply this reference.
- Otherwise resolve the plain callback name at the call site. Apply lexical shadowing, file and block imports and then the prelude. A caller's `using` parameter can forward to another call this way. Other files contribute free functions only through imports. A qualified call such as `billing::total(lines)` looks up `cost` in the caller's scope. A call written inside a default expression uses that expression's declaration scope, including earlier parameters.
- Require an exact function reference, including all of its own optional parameters. Use the existing rules for overloads, type arguments and prelude adapters. A private or incompatible method, shadowing value or ambiguous overload causes an error. Never search a lower priority after selecting a name. To adapt a default or another signature, supply a lambda explicitly.
- Evaluate all written arguments once in source order, then fill omitted inputs in parameter order. Reading a callback, including a mutable local, happens at its slot. The body decides when and how often to invoke it. Earlier callbacks are available to later ordinary defaults. Closures capture the callback with the ordinary rules for values.
- A saved function value has every parameter in its function type. Call it with all arguments. Python bytecode and WebAssembly use the same ordinary function and closure formats. Host exports retain their full runtime arity.

## Alternatives and costs

An explicit callback gives the reader a visible choice at each call. It stays available. A default expression such as `cost = Line::cost` works for a single concrete type but cannot vary by the caller's type and imports. A general interface system could group several operations and define relationships between their types. This proposal keeps one independently typed function per operation and reuses existing overloads.

Adding an import or a same-named method can change a call that omits the argument. The marker in the declaration, the caller's lexical scope and the explicit override bound that choice. Reading and passing the function can allocate a closure. A private default initializer can also receive earlier inputs for potentially omitted callbacks.

## Compatibility

No existing Goo program needs to reserve a new word. A source declaration must opt in. The Rust syntax API changes `ItemKind::Function.defaults` and `Signature.defaults` to contain `ParameterDefault`. Match `Expression` to access an ordinary expression and `Using` to access the lookup name. Existing function values and emitted calling conventions stay the same.

## Verification

Compare each omitted callback with an explicit reference on Python and Wasm. Check aliases, generic and overloaded functions, method priority, imported and shadowed names, dependency access, forwarding, stored callbacks, mutable reads, defaults, errors and limits on expanded types. Shuffle files and declarations and compare application and test binaries.

## Open questions

Should a uniquely typed callback result be able to infer a type argument left unknown by the caller? That would help a generic loop whose item type appears only in its `iter` callback and result. [RFC 0135](0135-callback-result-inference.md) extends this rule when all callback inputs are known.

## Decision and evidence

The isolated prototype preserved the output fingerprints of 88,737 existing programs. The 15,936 successful callback comparisons matched the explicit forms. A separate package check varied imports, aliases, file order and declaration order in 2,304 builds.

Keep the lookup local to a direct call. The [workshop example](../examples/workshop.goo) forwards a time estimate to a second generic function. The [execution tests](../tests/conformance/using.rs) cover method priority, overrides and captures. The [package checks](../tests/cli/modules.rs) exercise import suggestions and dependency privacy. The [host fixture](../tests/fixtures/using.goo) keeps callbacks alive across garbage collection and checks the full argument count on both targets.
