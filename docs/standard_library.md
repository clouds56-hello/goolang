# The Goo standard library

The compiler bundles the [Goo sources](../std/src) for `std`. Programs can
import a function or macro into one file or block, or give a module a short name.
No manifest entry or library installation is needed.

```rust
use std::iter::{chunks, flat_map};
use mod std::stats as stats;

fn main() {
  let words = ["goo", "lang"];
  let ids = words.flat_map(word => [b for b in word.encode()]);
  println(ids.chunks(4));
  println(stats::mean([1.0, 2.0, 3.0]));
}
```

```text
[[103, 111, 111, 108], [97, 110, 103]]
Option::Some(2.0)
```

Both `ids.chunks(4)` and `chunks(ids, 4)` use the imported function.
A receiver method still has priority. A module import gives access to its
members through the alias, as in `stats::mean`. Always include the module
name in a standard library import. A local file tree or direct dependency
called `std` takes precedence in that package.

## Preparing sequences

[std::iter](../std/src/iter.goo) collects lists eagerly. Use a loop to
consume one group at a time when storing all the resulting lists would
cost too much memory.

| Operation | Result |
| --- | --- |
| `flat_map(items, f)` | Call `f` once per item, joining its returned lists in input order |
| `chunks(items, size)` | Consecutive groups, including a possibly shorter final group |
| `windows(items, size)` | All overlapping groups of exactly `size` items, advancing by one |
| `window_blocks(items, width, size)` | A pair of packed blocks and the suffix for the next read |

Group sizes and widths must be positive `i32` values. Empty inputs yield no
groups. The [token batches example](../examples/token_batches.goo) turns
UTF-8 bytes into pairs of input and target sequences.

When reading in chunks, prepend the previous suffix to each chunk before
calling `window_blocks`. Each returned block stores `size` consecutive
windows in `size + width - 1` items. At end of input, `suffix.windows(width)`
gives the final partial batch. See the [worked example](../rfcs/0155-streaming-training.md#guide)
and [streaming training loop](../workloads/byte_lm/src/stream.goo).

## Statistics

[std::stats](../std/src/stats.goo) takes lists of `float` values and
returns `Option<float>`. The mean and variance of an empty list are both
`Option::None`.

| Operation | Result |
| --- | --- |
| `mean(values)` | Arithmetic mean, using the sum divided by the count |
| `variance(values)` | Population variance using a running mean, dividing by the total count |

## Logging

Write `use std::logging::{trace, debug};` to import the
[two logging macros](../std/src/logging.goo).

- Apply `#[trace]` to a function or method. Each entry prints `call` and
  its written name, including on recursive calls.
- Use `@debug(expr)` inside a calculation. It evaluates the expression
  once, prints `debug` and the value, then returns that value. The
  expression must work as a `let` initializer without a type annotation
  and support `println`. For an empty list, give a local its type first.

In the [gradient update](../examples/trace_training.goo), a nonempty
batch prints `debug 2.0`. An empty batch exits through `?` before the
print. Both paths log `call close` as the context ends. See the
[macro guide](macros.md) to write your own instrumentation.

## Testing the library

Run `goo test std` from the repository root to test the sources as an
ordinary package. Rebuild the compiler after changing the bundled library.
Run `cargo test --locked standard` to exercise imports and runtime behavior.
See [RFC 0140](../rfcs/0140-standard-library.md) for the package rules.
