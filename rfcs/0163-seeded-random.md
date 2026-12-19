# RFC 0163 · Reproducible random sampling

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Stable sorting](0034-stable-sorting.md), [lazy iteration](0156-lazy-iteration.md), [training from JSON Lines](0162-jsonl-training.md)

## Problem

A dataset split must stay the same when preprocessing moves from a
notebook to an ahead-of-time executable. A global random stream would
make the split sensitive to unrelated model initialization and logging.
Goo needs an explicit, portable way to replay individual draws and
permutations without a Python dependency.

## Guide

Use `Random::new` with an integer seed. Every draw gives back the value
and a new generator. Keep that generator to continue or use the original
to replay the same draw.

```rust
use std::random::Random;

fn main() {
  let rng = Random::new(42);
  let shards = ["north", "east", "south", "west", "island"];
  let (order, after) = rng.shuffled(shards);
  println(order);
  let Option::Some((sample, rest)) = after.choice(shards) else { return; };
  println(sample);
  println(rest == rng.advance(6));
  println(rng.shuffled(shards).0 == order);
}
```

```text
["island", "east", "south", "west", "north"]
south
true
true
```

A call such as `rng.randbelow(0)` returns `Option::None` because the
range is empty. For a list use `rng.choice(items)` and handle an empty
input in the same way. Calling `rng.random()` twice gives the same
pair. Bind the second field of the first draw and call its `random()`
method to move forward.

## Rules

- Add the Goo module `std::random`. Its `Random` value holds an `int`
  field `state`. `Random::new(seed: int)` reduces the seed modulo
  2⁶⁴, so negative and very large seeds are valid. Every operation
  uses the low 64 bits of the incoming state. States returned by the
  library are always in `0..2⁶⁴`.
- `advance(offset: int) -> Random` jumps by a signed count of raw
  words. Add `offset * 0x9e3779b97f4a7c15` to the state modulo 2⁶⁴.
  No intermediate draws are needed. Saving the returned `state`
  and passing it to `new` resumes the stream.
- `next_u64() -> (int, Random)` advances one word and applies the
  SplitMix64 mixing function to the new state. For this calculation
  `x` is an unsigned 64-bit number and each product wraps at 64 bits.

```text
x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9
x = (x ^ (x >> 27)) * 0x94d049bb133111eb
word = x ^ (x >> 31)
```

- `random() -> (float, Random)` uses the high 53 bits of one word
  divided by 2⁵³. The result is in `[0, 1)` and can equal zero.
- `randbelow(upper: i32) -> Option<(i32, Random)>` accepts a positive
  exclusive bound. Return `None` for zero or a negative bound.
  From each word take the high 31 bits as `v`. Reject and retry when
  `v >= 2³¹ - (2³¹ % upper)`. Return `v % upper` and the state after
  the accepted draw. Each possible result then has the same number of
  accepted representatives. A bound of one still consumes a word.
- `choice<T>(items: [T]) -> Option<(T, Random)>` indexes the input
  with `randbelow(items.len())`. An empty input gives `None`.
- `shuffled<T>(items: [T]) -> ([T], Random)` assigns successive raw
  words to input positions, then visits those positions in increasing
  unsigned word order. Exactly one word per input position is used,
  including a singleton. The odd increment visits distinct states and
  each mixing step is invertible over 64-bit words, so keys are distinct
  for any representable list. Repeated items keep their multiplicity,
  arbitrary element types are supported and the input stays unchanged.
- The algorithm, seed normalization, bit selection, draw counts and
  ordering are part of the public replay contract on every target.
  This generator is intended for simulations and dataset sampling.
  No entropy source, Python generator or device RNG is involved.

## Alternatives and costs

Global state makes short programs convenient, but reproducibility then
depends on every caller's evaluation order. A state value fits Goo's
ordinary binding and update rules. A Fisher–Yates shuffle works well
with an in-place array. Indexed assignment copies a Goo list, which
would make a straightforward implementation quadratic. Sorting random
keys takes O(n log n) comparisons and O(n) auxiliary storage. It lets
parallel producers derive the key for a particular position directly.
A 64-bit seed provides at most 2⁶⁴ distinct orders, so large datasets
cannot reach every possible permutation. Use bounded groups for data
that does not fit in memory.

## Compatibility

This adds one optional standard module with ordinary imports and
methods. It changes no prelude names, syntax, runtime interfaces or
training defaults. No sequence compatibility with Python's `random`
or PyTorch is implied.

## Verification

Run the guide and a dataset split on all hosts. Compare unsigned words,
state jumps, exact floating-point values, rejection sampling, choice and
permutations with an independent fixed-width reference. Include seeds
around zero and 2⁶⁴, the zero word, negative offsets, the largest bound,
a draw that rejects several candidates, repeated items, empty inputs
and managed values. Check resource use as the shuffled list grows.
Verify existing examples retain their behavior.

## Open questions

[RFC 0164](0164-shuffled-training.md) applies this generator to incoming
batches. Weighted draws, sampling a small subset and other distributions
can be specified separately.

## Decision and evidence

Implemented in [Goo](../std/src/random.goo). Sorting distinct keys keeps
the input unchanged and allows a consumer to derive the word at a
particular position. The [shard example](../examples/split_shards.goo)
sorts filenames before shuffling to make the split independent of shell
argument order.

The [host checks](../tests/cli/random.rs) compare 512 generated cases
against a Rust reference using wrapping `u64` operations. They cover
raw words, exact 53-bit fractions, accepted indices, state transitions
and complete permutations on CPython 3.12 through 3.14, native Linux
and Wasm under Node and Bun. A maximum-width offset originally overflowed
during multiplication. The final implementation masks the offset and
incoming state first. The regression exercises both signs and a state
at the integer limit.

A local run shuffled 262,144 positions in 1.04 s on CPython 3.14 and
5.42 s on native Linux, with 57.0 and 81.7 MiB peak resident memory
respectively. These figures include process startup, list construction
and a checksum. The cost of wide integer arithmetic is relevant for
large shuffles. Use bounded groups when working with large inputs.
