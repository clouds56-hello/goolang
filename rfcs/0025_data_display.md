# RFC 0025 · Displaying records and enum values

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Generic data](0004_generic_data.md), [collection display](0013_collection_display.md), [interpolation](0022_interpolation.md) and [structural equality](0024_value_equality.md).

## Problem

Printing a list of search results fails when each element is an `Option`, even if the list is empty. Users also need a quick way to inspect the values behind variant and record patterns while developing a program.

## Guide

```rust
struct Place { label: str, floor: i32 }
type Destination = Option<Place>;

fn main() {
  let room = Place { floor: 3, label: "梨" };
  let choices: [Destination] = [Option::Some(room), Option::None];
  let failure: Result<i32, str> = Result::Err("empty");
  println(room);
  println(choices);
  println(f"lookup returned {failure}");
}
```

```text
Place { label: "梨", floor: 3 }
[Option::Some(Place { label: "梨", floor: 3 }), Option::None]
lookup returned Result::Err("empty")
```

A field with function type has no display form. If `Job` includes a callback, print `job.name` or display the result of calling it.

## Rules

- Apply the existing display operation for `str`, `repr`, `print`, `println` and interpolated fields. Records and variants have the same representation in top-level and nested contexts. Every contained value uses nested display, including the ordinary quotation and escaping rules for text.
- Render a record with its declared name and fields in declaration order. Use `Name { first: value, second: value }`, or `Name {}` for a record without fields.
- Render a variant as `Name::Case`. For a nonempty payload append parentheses with the fields in order, separated by comma and space. A single payload has no trailing comma. A tuple payload retains its own parentheses.
- Use the declaration's local name. Type arguments, transparent aliases, import renames and package paths are omitted. Distinct types can have identical display names. This output is intended for inspection and carries no parsing or serialization guarantee.
- Check all fields of a record and all variants of an enum for display support. Reject function values and fields whose types depend on an unconstrained type parameter. Reject unbounded generic expansion under the same size checks used for equality. At runtime read only the active payload. An invalid tag fails the invocation.
- A record or variant rendering has a 16 MiB UTF-8 limit including punctuation and field names. Each nested rendering is checked before it contributes to a containing value. Repeated references display at each occurrence. Recursive values follow the ordinary call-depth limits of each target. Cyclic host data remains outside the value contract.

## Alternatives and costs

A custom formatter per type could select fewer fields, at the cost of requiring users to write formatters before printing their own data. A fixed structural format works for simple debugging and tests. It exposes all fields of a value passed to display. Select the intended fields explicitly for user-facing messages or sensitive data. Repeated formatting of deep recursive values can copy nested strings at each level.

## Compatibility

The change extends the set of values accepted by existing functions and interpolation. Existing displayable values keep their spelling and all record, enum and host layouts stay unchanged.

## Verification

Run the guide, exercise unit variants, empty records, nested strings, generics, option and result values, transparent aliases, imports, recursion, inactive fields, closures, collection elements, interpolation and overflow on both targets. Test generated helper sharing and verify that reordered packages produce identical output.

## Open questions

Custom formatting and alternate names for diagnostics can be explored independently.

## Decision and evidence

Implemented with [shared type-directed helpers](../src/check/generated.rs) and [checked record and variant rendering](../src/check/display/data.rs). [Display tests](../tests/conformance/display.rs) exercise the guide, nested values and exact UTF-8 limits. [Package imports](../tests/cli/dependencies.rs) retain the original labels through local renaming. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) host checks verify payload selection, stable layouts and invalid tags.
