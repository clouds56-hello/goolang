# Python primitives in Goolang

Run `goo run examples/primitives.goo` or add `-t python`. Both targets support the same scalar types. A Python host sees native objects when it imports the generated `.pyc`. See the [host layouts](targets.md#value-representation) for the Wasm equivalents.

## Choosing a number

```rust
fn main() {
  let total: int = 2_000_000_000 + 2_000_000_000;
  let huge = 1n << 100;
  println(total, huge);
  println(-7 / 3, -7n / 2, floor_div(-7n, 3), -7n % 3);
  let signal = 3.0 + 4j;
  println(signal.real, signal.imag, signal.conjugate(), abs(signal));
}
```

```text
4000000000 1267650600228229401496703205376
-2 -3.5 -3 2
3.0 4.0 (3-4j) 5.0
```

| Choose | When | Examples |
| --- | --- | --- |
| `i32` | You want fixed-width wrapping arithmetic or sequence indexes | `42`, `0xff`, `0b1010` |
| `int` | A result can grow beyond 32 bits | `42n`, `int("1024")`, `2 ** 100` |
| `float` | You need fractions or scientific notation | `.75`, `1.25e-6`, `1.e2`, `float(3n)` |
| `complex` | You need real and imaginary components | `2j`, `3 + 4j`, `complex(1, -2)` |

An ordinary integer literal defaults to `i32` when it fits. Larger literals infer `int`. A declared `int` type supplies context to integer literals in arithmetic, function arguments, return values and lists. Use the `n` suffix to select `int` explicitly, including when choosing between overloads. The fixed minimum `-2147483648` remains an `i32`.

- Two `i32` operands use [fixed-width arithmetic](language.md#operators). With an `int` operand, integer addition, subtraction, multiplication, shifts and bitwise operations have arbitrary precision. `/` returns a float. `floor_div(a, b)` returns the floor of the quotient. Remainder follows the divisor. `//` still starts a comment.
- `**` and `pow(a, b)` take integers and return `int`. Exponents must be nonnegative. `2 ** 3 ** 2` means `2 ** (3 ** 2)`. Negative shifts fail for `int`.
- Mixing real and imaginary values yields `complex`. Mixing an integer with a `float` in arithmetic yields `float`. Comparison keeps integers exact, so `9007199254740993n > 9007199254740992.0` is true. Complex numbers support equality and arithmetic. Order their magnitudes or a component explicitly. Mixed complex arithmetic promotes a real operand to a complex number with imaginary part `+0.0`. Matching treats positive and negative zero as equal.
- Use `int(x)` to truncate a finite float toward zero. `i32(x)` also checks the signed 32-bit range. Numeric constructors accept booleans and decimal text. Text accepts [Unicode decimal digits](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-4/) from Unicode 16.0, so `int("４_२")` yields `42` on both targets. Numeric literals in source use ASCII digits. `int` and `float` also accept ASCII bytes. `complex` can parse a string such as `"1-2j"`. Empty constructors yield zero. Invalid conversions and division by zero fail at runtime, or at compile time for a constant.
- A variable keeps its declared type. For an `int` counter, `n += 1` works and `n /= 2` fails because the quotient would be a `float`. Use `n = floor_div(n, 2)` for an integer quotient.

The [scalar expansion limit](targets.md#resource-behavior) is 16 MiB per arithmetic result, counted buffer or repetition. For example, `1n << 134217728` fails because it needs one more bit. The count itself can be large when the result is small.

## Text and bytes

```rust
fn main() {
  let name = "海🦀";
  let data = name.encode();
  let packet = b"\x01" + data + bytes([0, 255]);
  println(name.len(), data.len(), data.decode());
  println(packet.hex(), packet[0], packet[9]);
}
```

This prints `2 7 海🦀` followed by `01e6b5b7f09fa68000ff 1 255`. `str` counts Unicode scalar values. `bytes` counts octets. Both start at index zero, reject negative indexes and support `get`, iteration, concatenation, repetition and lexicographic comparison. Byte elements are `i32` in `0..=255`. A byte literal accepts ASCII text and escapes such as `\xFF`. Use `encode()` and `decode()` for strict UTF-8. Invalid UTF-8 fails on decoding.

`bytes()` constructs an empty sequence. `bytes(n)` produces `n` zeroes and `bytes(xs)` copies a list of `i32` or `int` values, checking each octet. `bytes.hex()` yields lowercase hexadecimal text. A byte sequence prints with a `b` prefix and escaped non-printing bytes.

`b"goo"` defaults to `bytes`. For an editable buffer, use `let mut data: bytearray = b"goo";` and write `data[0] = 71;`. The annotation selects the buffer type and `mut` allows reassignment. Use `bytearray(raw)` to copy an existing byte string. An earlier `memoryview(data)` keeps the original bytes alive. The [sequence guide](language.md#ranges-slices-and-buffers) covers ranges, slices and views. The [collection guide](language.md#dictionaries-and-sets) covers `dict`, `set` and `frozenset`.

## Missing values and truth

```rust
fn main() {
  println(label(None), label(0), label(9));
  println(bool(0n), bool("0"), bool(b""), bool(None));
}

fn label(x: int | None) -> str {
  if x is None { return "missing"; }
  str(x)
}
```

The output is `missing 0 9` followed by `false true false false`. `None` has exactly one value. Its type can also be written `NoneType`. Unit `()` remains the default result for a function. `Option::None` remains a tagged enum variant. Match a union with `match x { None => 0, n: int => n }` or narrow an immutable local with `is`. An early return, break or continue can leave only one possible branch.

Conditions require `bool`. `true` and `false` also accept the spellings `True` and `False`. `bool(x)` returns false for zero, empty sequences or collections, and `None`. The ordinary text form stays lowercase.

## Sharing data

Goolang uses garbage collection. Passing a value, assigning it to another binding or capturing it in a closure leaves it usable. `let mut` changes which value a binding refers to. A closure keeps its original capture. There are no ownership, borrowing or lifetime annotations. [RFC 0008](../rfcs/0008-managed-values.md) describes the collector. [RFC 0009](../rfcs/0009-python-primitives.md) records the scalar rules and their compatibility with existing programs.
