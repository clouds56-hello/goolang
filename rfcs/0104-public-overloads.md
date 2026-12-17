# RFC 0104 · Public overload groups

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Overload selection](0007-union-dispatch.md), [Local dependencies](0020-local-dependencies.md), [Associated functions](0056-associated-functions.md), [Receiver methods](0057-receiver-methods.md), [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md), [Shared parameter types](0102-shared-parameter-types.md), [Public re-exports](0103-named-reexports.md)

## Problem

A library can give a type several private methods with the same name. Making them public currently fails with a message about exporting a single host signature. This also rules out an overloaded function intended only for Goolang callers. Splitting a familiar name into several wrappers forces the caller to make choices the compiler already makes from the arguments.

## Guide

Create a package with a local dependency. Use this `Goo.toml` for the application.

```toml
[package]
name = "power"
[dependencies]
energy = { path = "energy" }
```

In `src/main.goo`, import the meter type, the free functions called `sum` and a qualifier for the billing module.

```rust
use energy::api::{Meter, sum};
use mod energy::api as bill;

fn main() {
  let m = Meter { readings: [2, 3, 5] };
  println(sum(m), m.sum(), m.sum([4]));
  println(bill::sum(m), sum(m.readings), m.readings.sum());
}
```

In `energy/Goo.toml` declare the library.

```toml
[package]
name = "energy"
```

In `energy/src/readings.goo`, give the meter two methods. Each returns the energy used, in the same units as the readings.

```rust
pub struct Meter { readings: [int] }

impl Meter {
  pub multi fn sum(self) -> int { self.readings.sum() }
  pub multi fn sum(self, extra: [int]) -> int { self.sum() + extra.sum() }
}
```

In `energy/src/api.goo`, publish the meter and the calculations for the bill. At one credit per unit, the amount due is usage plus the base charge.

```rust
pub use readings::Meter;

pub multi fn sum(meter: Meter) -> int { meter.sum() + BASE }
pub multi fn sum(items: [int]) -> int {
  items.fold(BASE, (total, x) => total + x)
}

const BASE: int = 2n;
```

Run `goo run .` or `goo run . -t python` from the application directory. Both print

```text
10 10 14
12 12 12
```

Both spellings on the first line use meter methods. The readings file has no lexical import of the billing function, so its list sum is the ordinary one. In the application, `bill::sum(m)` selects the free function explicitly. Both list calls in the application use the imported billing group.

Removing `pub` from just one declaration of either group is an error. Removing the `sum` import in the application leaves the meter methods and qualified call available. The two list calls then use the built-in sum and return 10.

## Rules

- Allow `pub multi fn` for a free function, associated function or receiver method. Every member of a group must agree on visibility and must have `multi`. All associated candidates of one name on one owner must agree on whether they have a receiver. Reject mixed groups regardless of declaration or file order. Keep duplicate signature checks and existing restrictions on `main` and `#[test]`.
- A free group belongs to its defining file. Use its module path, a lexical import or an explicit public re-export to name the entire group. Rename it with `as`. A short dependency import still needs one distinct public declaration or group. Two modules can publish groups with the same name. Importing both under that name is a collision. Do not combine their signatures.
- An associated group belongs to the defining type. It may be declared in separate `impl` blocks within the defining package. Importing the type or using a value of that type gives access to its public members. Keep privacy checks and restrictions on foreign implementations through aliases and re-exports.
- Apply [uniform call resolution](0083-uniform-calls.md) before choosing a candidate. The receiver group takes priority for both `sum(m, ...)` and `m.sum(...)`. A private group or a group without an applicable signature still fails at that name. A module-qualified path explicitly selects the free group. Other files and dependencies add no implicit free functions to lexical lookup.
- Use the existing rules for type parameters, named arguments, defaults, shared context, static specificity and ambiguity. Keep the defining scope of defaults. A function or bound method value still needs a single determined signature. No new runtime dispatch or storage is needed.
- A `pub multi fn` declaration is a source interface, including when the group currently has one candidate. Like an associated function, it receives no independent Wasm export or Python module entry. Keep checking every body, link reachable candidates, and allow ordinary helper names that are reserved only for host exports. A single-signature `pub fn` or `pub const` in another file keeps its host name when a public group of the same spelling is added. Publish an ordinary wrapper to offer a chosen signature to a host.

## Alternatives and costs

Requiring a wrapper for each signature gives every host call a unique name but also makes that naming scheme part of the Goolang API. Encoding parameter types into host names would create a new calling convention and make generic arguments observable to hosts. Exporting a group with just one candidate would silently remove a host entry when the author added a second candidate. Treating `multi` consistently avoids this change.

Mixed public and private candidates would allow a call to resolve to different overloads on opposite sides of a package boundary. Requiring a single visibility for the group also makes the exported name independent of which candidate the compiler encounters first. Use a distinct name for a private helper.

## Compatibility

This admits previously rejected programs. Programs using private overloads, ordinary public host functions or public methods retain their meaning. Adding another candidate to a published group can change overload selection, shared context or the validity of a function value. Libraries should check these changes with callers.

## Verification

Run the guide and its import variation on each target. Exercise grouped and renamed re-exports, distinct modules, block scope, named arguments and defaults, generic owners, callbacks, private methods, mixed visibility, duplicate signatures and ambiguous calls. Compare application and test binaries with local equivalents across file permutations. Inspect Wasm and CPython host interfaces, including single-candidate groups and collisions with wrappers.

## Open questions

Should an explicit function type be able to select one overload for use as a callback? This proposal keeps the current requirement to select a single function or write a lambda.

## Decision and evidence

Proposed after reproducing a host export diagnostic for the billing group. A local version using two private groups in separate files prints the expected amounts on both targets.

The [binder](../src/package/imports.rs) validates visibility before importing a free group. The [resolver](../src/resolve.rs) applies the same check to all groups, including methods on a type declared across several files. Each candidate is available for static calls and needs no separate host entry. An ordinary public wrapper in a sibling file keeps its export spelling.

The [CLI tests](../tests/cli/public_overloads.rs) execute the guide with and without the free import, check a generic owner and re-exported callbacks, inspect the host interfaces and call a 1,031-parameter overload. The [package tests](../tests/packages/public_overloads.rs) cover mixed visibility, private and ambiguous methods, collisions and invalid declarations. The [artifact tests](../tests/order.rs) compare signatures, host names and generated code before and after publication.

Independent checks matched 46,592 application and test binaries across 5,824 variants. The [radio example](../examples/radio/src/main.goo) calls public methods on a [channel](../examples/radio/packages/wire/src/packets.goo) with a byte literal as an editable prefix. It also imports two formatting functions under a [shared name](../examples/radio/packages/wire/src/api.goo).
