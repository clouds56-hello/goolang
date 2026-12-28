# RFC 0154 · Operator protocols and computed properties

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Value equality](0024-value-equality.md), [Protocol methods](0151-protocol-methods.md)

## Problem

A vector library can give a vector a size and expose its entries to a
loop. Users still have to learn library-specific names to add vectors
or read a single coordinate. When a record carries metadata such as a
display name, comparing every field may also be the wrong equality for
that library.

## Guide

```rust
struct Point { x: i32, y: i32, label: str }

impl Point {
  #[protocol(add)]
  fn translate(self, delta: (i32, i32)) -> Self {
    Self { x: self.x + delta.0, y: self.y + delta.1, ..self }
  }

  #[protocol(getitem)]
  fn coordinate(self, axis: str) -> i32 {
    assert(axis == "x" || axis == "y");
    if axis == "x" { self.x } else { self.y }
  }

  #[protocol(eq)]
  fn same_location(self, other: Self) -> bool {
    self.x == other.x && self.y == other.y
  }
}

fn main() {
  let mut point = Point { x: 2, y: 4, label: "start" };
  point += (3, 1);
  println(point["x"], point["y"]);
  let goal = Point { x: 5, y: 5, label: "goal" };
  println(point == goal, point != goal, [point] == [goal]);
}
```

```text
5 5
true false true
```

`point[0]` fails because `coordinate` takes a `str`. Write `point["x"]`.
To support integer positions instead, give the key parameter type `i32`
and implement the indexing policy in the method.

## Rules

- Extend [RFC 0151](0151-protocol-methods.md) with `add`, `getitem`
  and `eq`. Each requires `self` and exactly one more parameter, with
  no defaults or `using` parameters. The rules for visibility, generic
  `impl` blocks, duplicate roles, ordinary names and uniform calls apply.
  Only an explicit role opts in to operator syntax.
- Use the static struct or enum type of the left operand. Evaluate
  the receiver once, then the argument once. Use the method's second
  parameter as the expected type of that argument, including a literal
  or lambda. Substitute the receiver's type arguments in the parameter
  and result. Dispatch statically on all three targets.
- `a + b` calls the `add` implementation. The method determines the
  right operand and result types. `a += b` uses the same method and
  requires its result to fit the assignment target. Preserve the old
  receiver before evaluating the right side. There is no automatic
  right-hand dispatch.
- `a[k]` calls `getitem`. The method defines its own key, bounds and
  result type. Slices retain the collection rules. The presence of
  `getitem` alone does not make a value iterable.
- `eq` takes a second value of the receiver type and returns `bool`.
  `a != b` negates one equality call. Use the same operation when
  comparing list elements, fields, enum and union payloads, dictionary
  values and in equality-based sequence searches. Keep ordinary tag,
  length and short-circuit checks. Check method visibility even when
  a generated comparison for a container is reused across packages.
  A custom equality leaves the accepted dictionary key types unchanged.
- Keep the existing structural comparison for unannotated data. A
  method named `eq` alone has no effect on `==`. Implementations should
  compare their fields directly. Writing `self == other` inside the
  `eq` method calls that same method again.

### Computed properties and other operations

- An ordinary receiver method marked `#[property]` takes only `self`.
  Reading `a.shape` calls `shape` once. The ordinary call `a.shape()`
  also works. A stored field with the same name is an error. A type
  may declare several properties. Unannotated method reads still bind
  the receiver without invoking the method.
- `float`, `int` and `i32` each take only `self` and return the named
  numeric type. They implement explicit single-argument conversions,
  including `.as::<float>()`. There are no new implicit conversions or
  changes to the handling of multiple arguments such as an integer base.
- `sub`, `mul` and `div` follow the same receiver rules as `add`.
  `lt`, `le`, `gt` and `ge` may return a value such as a filter
  expression. An `if` condition still needs a boolean. These roles
  govern explicit operators only. Ordering built into sorting or
  collections keeps its own contract. Method lookup on an operator
  result uses the declared return type. For example, in
  `(x * y).sum(axis: 1)` a result method takes precedence over a
  lexical function or prelude entry, just as for a named receiver.
- `#[protocol(setitem)]` takes `self`, a key and a value, with no
  defaults, and returns unit. `a[k] = v` calls the method once. Read
  the receiver, key and value once in that order. A side effect can
  modify an external object through an immutable binding. This never
  rebinds the receiver. Reject compound indexed assignment for this
  protocol. Ordinary Goo containers retain their existing update rules.
- A protocol read or write using several comma-separated keys receives
  one tuple, as in `a[row, col]`. Slice bounds in that tuple still
  require a Python receiver. There is no automatic slicing protocol.

## Alternatives and costs

Special operator declarations would duplicate ordinary receiver
signatures. Requiring the right operand of `add` to be `Self` would
prevent adding a displacement to a point. Supporting distinct argument
and result types means previews and compound assignments must consult
the protocol signature. Equality inside containers also needs the
access rights of the original comparison.

## Compatibility

Programs that declare no new roles keep their operator meanings,
including Python object access and built-in sequence operations.
Adding `eq` to a published type can change equality-based searches.
Library authors should document the fields that determine equality.

## Verification

Run the guide across Wasm, CPython and native. Check generic enums and
records, aliases, imported types, method chains, side effects, updates,
typed literals, lambdas and nested equality. Reject malformed signatures,
private access, invalid keys and incompatible assignments. Compare
artifacts across source orders and preserve the existing operator tests.

## Open questions

Further arithmetic operators, slices, compound indexed writes and hashing
require their own type and collection rules.

## Decision and evidence

Use the role names from the protocol discussion. Keep one checked
implementation per type and role, with ordinary typed function calls
in the shared intermediate representation.

Array views and deferred frame comparisons motivated properties,
indexed writes and additional operators. The same method declarations
work in Goo-only structs on every target. [Native objects](0311-native-objects.md)
can also retain shared state between calls.

The [operator checker](../src/check/operators.rs) specializes the
receiver signature for inference and lowering. Generated equality
helpers respect the original caller's package when a private hook is
present. The [conformance tests](../tests/conformance/protocols.rs)
exercise the guide, nested comparisons, receiver snapshots and
overloaded calls where a list or tuple is an operator argument.
[CLI tests](../tests/cli/protocols.rs) cover diagnostics and visibility.
[Order tests](../tests/order.rs) compare application and test artifacts
for operators and ordinary calls to the same methods.
