# RFC 0112 · Qualified built-ins as callbacks

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Explicit type arguments](0019-explicit-type-arguments.md), [Binary hex](0059-hexadecimal.md), [Integer bytes](0060-integer-bytes.md), [Hexadecimal floats](0062-hex-floats.md), [Translation tables](0087-translation-tables.md), [From keys](0090-dict-fromkeys.md), [Named callbacks](0105-named-callbacks.md), [Prelude callbacks](0111-prelude-callbacks.md)

## Problem

A device sends pairs of bytes as hexadecimal text. A reader would like to decode a batch with `fields.map(bytes::fromhex).map(int::from_bytes)`. The input types and the operations are clear, but each conversion currently needs its own lambda. The same problem arises with `list::<i32>` when unpacking the bytes for inspection.

## Guide

```rust
fn main() {
  let fields = ["00 2a", "01 00", "ff fe"];
  let words = fields.map(bytes::fromhex);
  println(words.map(int::from_bytes));

  let signed: (bytes, str, bool) => int = int::from_bytes;
  println(signed(words[2], "big", true));
  println(words.map(list::<i32>));
}
```

```text
[42, 256, 65534]
-2
[[0, 42], [1, 0], [255, 254]]
```

The first `map` passes each string to the binary decoder. The second passes one buffer at a time to `int::from_bytes`, which reads unsigned big-endian integers by default. The `signed` annotation selects the three-argument form. The last `map` builds a fresh list of byte values for each word.

`let parse = bytes::fromhex;` leaves the input type unknown. Write `let parse: (str) => bytes = bytes::fromhex;` to read text. Type arguments on a constructor select the collection type. They still leave the choice between zero arguments and one iterable open. Write `let fresh: () => [int] = list::<int>;` to select the empty constructor.

## Rules

- Use [RFC 0111](0111-prelude-callbacks.md) when a function value has known parameter types. Resolve the expression with ordinary lexical scope and use the same type, alias and module paths as a direct call. Keep receiver priority for calls and keep the meaning of bound and unbound methods.
- Allow `bytes::fromhex`, `bytearray::fromhex`, `float::fromhex`, `int::from_bytes`, `str::maketrans`, `bytes::maketrans`, `bytearray::maketrans` and `dict::fromkeys`. The path identifies the operation. A bare name such as `fromhex` still requires a visible declaration.
- Accept `list::<T>`, `set::<T>`, `frozenset::<T>` and `dict::<K, V>` where the prelude constructor is visible. Preserve key restrictions and check the type arguments even if the reference lacks a callback type. Keep the rules for other functions with the same spelling.
- Put explicit arguments for `fromkeys` on the dictionary or its alias, as in `dict::<str, int>::fromkeys`. A generic alias can reorder, repeat or fix types. Check the supplied arguments and the expected result against its expansion. The one-argument form must accept `None` as the value.
- Check the operation with the selected input types and arity. Require the exact resulting function type when a result is specified. Otherwise use the call result, including when it helps infer an earlier argument. Apply the same limits as for bare prelude references. A function value takes positional arguments.
- Selecting a reference performs no conversion. At invocation evaluate the arguments once in order. Keep ordinary defaults, runtime errors and allocation behavior. Use the existing managed function representation on Wasm and CPython. References with the same operation and concrete signature can share a private function across aliases and files.

## Alternatives and costs

A typed lambda works today and remains useful when reordering arguments or choosing a byte order. Deducing the input from the path alone would require arbitrary choices among strings, buffers and integer sequences. Requiring a complete input signature uses existing inference rules. Distinct signatures can increase code size, as they do for other prelude references.

## Compatibility

This admits previously rejected references and improves diagnostics for invalid type arguments. Direct calls, explicit paths, exported interfaces and the bytecode formats keep their current behavior. There is no new syntax or global name. Existing wrappers can stay in place.

## Verification

Run the guide and a device checklist on both targets. Compare typed lambdas with references for valid and invalid signatures and with an earlier argument that needs a result type. Check generic and imported aliases, lexical shadowing, defaults, overloads, effects, failures, collection after retaining references, and sharing across repeated paths. Compare diagnostics and binaries across file and declaration orders and exercise the inference limits.

## Open questions

Inferring a signature without a consumer or annotation is outside this proposal.

## Decision and evidence

Keep the input signature explicit in the surrounding code and use a single [operation checker](../src/check/calls/prelude.rs) for calls and saved references. The [preview](../src/check/related/callbacks.rs) can infer the result without emitting code. A prototype comparison against typed lambdas covered 51 paths and 350 input signatures per path. The same cases agreed when a preceding `Option::None` needed the result type. Testing incomplete references also exposed two misleading diagnostics. The checker now validates explicit type arguments even without a signature and points out missing associated functions on built-in types.

The [serial number example](../examples/serials.goo) uses a decoder and a dictionary initializer through aliases. [Execution tests](../tests/conformance/qualified_callbacks.rs) exercise the guide, data types, effects and failures. [Specialization tests](../tests/specialization.rs) cover diagnostic spans, size limits and shared private functions. [Package tests](../tests/cli/modules.rs) keep lexical names separate from receiver methods and [order tests](../tests/order.rs) compare applications and test suites across aliases. The [callback fixture](../tests/fixtures/callbacks.goo) retains 12,000 decoders through collection on both targets.
