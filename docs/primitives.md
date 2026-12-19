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
- Use [`<<=`, `>>=` and `**=`](language.md#operators) to update a local or indexed element once. For `let mut n = 2n; n **= 10;` the result is `1024`. An `i32` destination requires an `i32` shift count.
- Mixing real and imaginary values yields `complex`. Mixing an integer with a `float` in arithmetic yields `float`. Comparison keeps integers exact, so `9007199254740993n > 9007199254740992.0` is true. Complex numbers support equality and arithmetic. Order their magnitudes or a component explicitly. Mixed complex arithmetic promotes a real operand to a complex number with imaginary part `+0.0`. Matching treats positive and negative zero as equal. Use a [complex field](language.md#complex-fields) such as `f"{z:.2f}"` to show both components with a fixed number of decimal places.
- Use `int(x)` to truncate a finite float toward zero. `i32(x)` also checks the signed 32-bit range. Numeric constructors accept booleans and decimal text. Text accepts [Unicode decimal digits](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-4/) from Unicode 16.0, so `int("４_२")` yields `42` on both targets. Numeric literals in source use ASCII digits. `int` and `float` also accept ASCII bytes. `complex` can parse a string such as `"1-2j"`. Empty constructors yield zero. Invalid conversions and division by zero fail at runtime, or at compile time for a constant.
- A variable keeps its declared type. For an `int` counter, `n += 1` works and `n /= 2` fails because the quotient would be a `float`. Use `n = floor_div(n, 2)` for an integer quotient.

The [scalar expansion limit](targets.md#resource-behavior) is 16 MiB per arithmetic result, counted buffer or repetition. For example, `1n << 134217728` fails because it needs one more bit. The count itself can be large when the result is small.

### Rounding

Use `round(value)` for the nearest integer. With an integer precision, `round(value, digits)` keeps that many places after the decimal point. Negative precision rounds to tens, hundreds and larger units. At a halfway point, choose the even multiple.

```rust
fn main() {
  println(round(2.5), round(3.5), round(-1.5));
  println(round(2.5, 0), 2.675.round(2));
  println(1250.round(-2), 1350.round(-2));
}
```

```text
2 4 -2
2.0 2.67
1200 1400
```

The binary64 value written `2.675` is slightly less than the exact decimal midpoint, so the nearest hundredth is `2.67`. To keep a float, supply a precision, even zero. With no precision or an explicit `None`, the result is `int`. Integer inputs always yield `int`, including `round(2147483647, -1)`, which gives `2147483650n`.

A float result keeps the sign of zero. Rounding a nonfinite float to an integer fails. With an integer precision, a nonfinite float keeps its value. Rounding a finite float beyond the binary64 range fails. The [lap example](../examples/laps.goo) rounds total seconds before splitting minutes and seconds. See [RFC 0074](../rfcs/0074-round.md) for the precision rules.

For display, choose a [field precision](language.md#decimal-places-and-significant-digits) directly. For example, `f"{2.5:.2f}"` produces `2.50` while `round(2.5, 2)` is still the number `2.5`.

### Modular powers

Use `pow(base, exponent, modulus)` to compute a remainder without constructing the whole power. For example, the last three digits of `7 ** 1000000000` are `001`. A negative exponent uses the modular inverse. The inverse of 5 modulo 13 is 8 because `5 * 8 % 13 == 1`.

```rust
fn main() {
  println(pow(7, 1000000000, 1000));
  let inverse = 5.pow(-1, 13);
  println(inverse, 5 * inverse % 13);
  println(2.pow(4, -7));
}
```

```text
1
8 1
-5
```

All three inputs are integers and the result is `int`. The modulus must be nonzero. A nonzero result has the sign of the modulus. For negative exponents, the base and modulus must have no common factor greater than one. For example, `pow(2, -1, 6)` fails. With modulus `1` or `-1`, every result is zero. See the [turntable example](../examples/rotation.goo) for a use of inverses in cyclic schedules.

### Quotient and remainder

Use `divmod(a, b)` when you need both the floor quotient and the remainder. For example, one minute before midnight on day zero belongs to the previous day.

```rust
fn main() {
  let (day, minutes) = divmod(-1, 1440);
  let (hour, minute) = minutes.divmod(60);
  println(day, hour, minute);
  println(divmod(-7, 3), divmod(7, -3));
  println(divmod(9, 2.5));
}
```

```text
-1 23 59
(-3, 2) (-3, -2)
(3.0, 1.5)
```

Integer inputs yield `(int, int)`, even for two `i32` values. The pair `(q, r)` satisfies `q * b + r == a`. A nonzero remainder has the divisor's sign. This also handles `divmod(-2147483648, -1)`, whose quotient is too large for `i32`.

A `float` input gives `(float, float)`. The quotient and remainder round together, so `divmod(1.0, 0.1)` gives `(9.0, 0.09999999999999995)`. Dividing by zero fails. See [minute offsets](../examples/minutes.goo) for a complete example.

### Exact ratios and numeric fields

`is_integer()` answers whether a value is finite and whole. It works on `float`, `int` and `i32`. For the exact fraction stored in a finite value, destructure the pair from `as_integer_ratio()`.

```rust
fn main() {
  let (n, d) = 0.1.as_integer_ratio();
  println(n, d);
  println((0.1 * 10).is_integer(), n * 10 == d);
  println((-3.75).as_integer_ratio(), 7.numerator, 7.denominator);
}
```

```text
3602879701896397 36028797018963968
true false
(-15, 4) 7 1
```

Floating-point multiplication rounds `0.1 * 10` to `1.0`. The exact comparison uses two arbitrary-precision integers. The denominator is always positive. Both signs of zero give `(0n, 1n)`. Infinities and NaNs fail the whole-number test and raise a runtime error if you ask for a ratio. Integer values also expose the two `int` components as `numerator` and `denominator`.

On a real number, `.real` and `.conjugate()` preserve the original type and value, including the sign of zero. `.imag` gives zero in that type. The components of a `complex` value are both `float`. See [RFC 0061](../rfcs/0061-integer-ratios.md) and the [sampling example](../examples/sampling.goo).

### Saving a float exactly

Use `x.hex()` to write the exact binary64 value as a string. Read it back with `float::fromhex`. This preserves both signs of zero. The exponent after `p` counts powers of two, so `"0x1p-3"` represents one eighth.

```rust
fn main() {
  let saved = 0.1.hex();
  println(saved, float::fromhex(saved) == 0.1);
  println(float::fromhex("0x1p-3"), (-0.0).hex());
}
```

```text
0x1.999999999999ap-4 true
0.125 -0x0.0p+0
```

Input may omit `0x`, the point or the exponent. For example, `float::fromhex("10")` gives `16.0` and `float("10")` gives `10.0`. Uppercase and lowercase both work, as does surrounding ASCII whitespace. Invalid text and finite values that overflow fail. The special forms `inf`, `-inf` and `nan` are accepted. NaNs share one spelling. See [RFC 0062](../rfcs/0062-hex-floats.md).

### Integer bases

Write an integer with `bin`, `oct` or `hex`. Read those strings back with `int(text, 0)`. Use `i32(text, 0)` to check the signed 32-bit range.

```rust
fn main() {
  let mode = i32("755", 8);
  println(mode, mode.oct(), bin(mode));
  let n = int("-0x_ff", 0);
  println(n.hex(), int(n.bin(), 0), int("z", 36));
}
```

```text
493 0o755 0b111101101
-0xff -255 35
```

Choose a base from 2 through 36. The letters `a` through `z` stand for 10 through 35 and also work in uppercase. Bases 2, 8 and 16 allow matching prefixes. With base zero, `0b`, `0o` and `0x` select the base. An unprefixed number uses decimal, with a leading zero allowed only when every digit is zero. For instance, `int("010", 0)` fails, `int("010", 8)` yields `8` and `int("010")` yields `10`.

Text accepts surrounding whitespace, one sign and Unicode decimal digits. You can put one underscore after a prefix or between digits. Use ASCII for `bytes`, `bytearray` and `memoryview` inputs. Integer output uses lowercase digits and puts any minus sign before the prefix. For two's complement output choose a width with `to_bytes`. See [RFC 0063](../rfcs/0063-integer-bases.md), [conversion limits](targets.md#resource-behavior) and the [permissions example](../examples/modes.goo).

### Integer bits and bytes

For `i32` and `int`, `bit_length()` counts the bits needed for the absolute value and `bit_count()` counts the ones. Both return an `i32`. For instance, `(-12).bit_length()` is `4` and `(-12).bit_count()` is `2` because 12 in binary is `1100`. Both methods return zero for zero.

```rust
fn main() {
  let id = 513;
  let raw = id.to_bytes(2);
  println(raw.hex(" "), int::from_bytes(raw));
  let signed = true;
  let temperature = (-123).to_bytes(2, "little", signed);
  println(temperature.hex(" "), int::from_bytes(temperature, "little", signed));
  println(id.bit_length(), id.bit_count());
}
```

```text
02 01 513
85 ff -123
10 2
```

`n.to_bytes()` writes one unsigned byte. Supply the width in bytes as an `i32`, followed by the byte order and a signed flag. `"big"` puts the most significant byte first and `"little"` puts it last. The defaults are `"big"` and `false`. Set the flag to `true` to use two's complement. The value must fit exactly within the width. Only zero fits a width of zero. For a nonnegative value, `(n.bit_length() + 7) / 8` gives the minimum unsigned width.

`int::from_bytes(data)` returns an `int` and takes the same optional byte order and signed flag. Pass a buffer, a view or an [iterable of integers](#integer-inputs-for-bytes) in its usual order. All elements must be in `0..=255`. An empty input reads as zero. `int(b"42")` parses decimal text and gives `42`. `int::from_bytes(b"42")` reads two bytes and gives `13362`. See [RFC 0060](../rfcs/0060-integer-bytes.md) and the [sensor example](../examples/sensor.goo).

## Text and bytes

```rust
fn main() {
  let name = "海🦀";
  let data = name.encode();
  let packet = b"\x01" + data + bytes([0, 255]);
  println(name.len(), data.len(), data.decode());
  println(packet.hex(), packet[0], packet[9]);
  assert(ord(b"\xff") == 255 && chr(ord(name[1])) == "🦀");
  assert("Straße".upper() == "STRASSE" && b"GoO\xff".lower() == b"goo\xff");
  assert("４２".isdecimal() && b"42".isdigit());
  assert("茶".isalpha() && !"茶".encode().isalpha());
  assert(memoryview(b"ID:42")[3..].isdigit());
  assert("ǆUNGLE WALK".capitalize() == "ǅungle walk");
  assert("ǆUNGLE WALK".title().istitle());
  assert(b"Id-42".swapcase() == b"iD-42");
  assert("Straße".casefold() == "STRASSE".casefold());
}
```

This prints `2 7 海🦀` followed by `01e6b5b7f09fa68000ff 1 255`. `str` counts Unicode scalar values. `bytes` counts octets. Both start at index zero, reject negative indexes and support `get`, iteration, concatenation, repetition and lexicographic comparison. Byte elements are `i32` in `0..=255`. A byte literal accepts ASCII text and escapes such as `\xFF`. Use `encode()` and `decode()` for strict UTF-8. Invalid UTF-8 fails on decoding.

Call `data.is_utf8()` on `bytes`, `bytearray` or `memoryview` before
decoding untrusted input. It returns `false` for malformed or incomplete
sequences and `true` for empty input. [`std::fs::read_text`](standard_library.md#files)
uses this check to return a recoverable error.

Use `ord` to obtain an `i32` code point from exactly one Unicode scalar. `chr` converts a valid scalar value in `i32` or `int` back to a string. For example, `ord("é")` yields `233` and `chr(233)` yields `"é"`. The values `0xd800` through `0xdfff` and integers outside `0..=0x10ffff` fail. Combining marks count separately.

On `bytes`, `bytearray` or `memoryview`, `ord` reads exactly one raw byte. `ord(b"\xe9")` yields `233`. The UTF-8 encoding of `"é"` has two bytes, so use `ord(b"\xc3\xa9".decode())` to get its code point. See [RFC 0031](../rfcs/0031-scalar-conversion.md).

`bytes()` constructs an empty sequence. `bytes(n)` produces `n` zeroes and `bytes(xs)` copies a list of `i32` or `int` values, checking each octet. `bytes.hex()` yields lowercase hexadecimal text. A byte sequence prints with a `b` prefix and escaped non-printing bytes.

`b"goo"` defaults to `bytes`. For an editable buffer, use `let mut data: bytearray = b"goo";` and write `data[0] = 71;`. The annotation selects the buffer type and `mut` allows reassignment. A single matching union member can also supply the context, as in `let message: Option<bytearray> | None = Option::Some(b"goo");`. Use `bytearray(raw)` to copy an existing byte string. [Slice assignment](language.md#slice-assignment) can change the length. For example, `data[1..] = b"old";` turns `b"goo"` into `b"gold"`. An earlier `memoryview(data)` keeps the original bytes alive. The [sequence guide](language.md#ranges-slices-and-buffers) covers ranges, slices and views. The [collection guide](language.md#dictionaries-and-sets) covers `dict`, `set` and `frozenset`.

A shared parameter type also works across packages. In the [radio example](../examples/radio/src/main.goo), both public `frame` methods accept a `bytearray` prefix. Write `channel.frame(b"GO", "海")` for text or `channel.frame(b"GO", b"\x00\xff")` for raw bytes. The [two methods](../examples/radio/packages/wire/src/packets.goo) each construct a new frame, so a caller can reuse a saved prefix.

### Transforming an editable literal

A `bytearray` result type can reach a byte literal through a chain of operations. Here `strip` and `upper` both preserve the buffer type.

```rust
fn main() {
  let mut tag: bytearray = b"  goo  ".strip().upper();
  let saved = tag.memoryview();
  tag[0] = ord(b"Z");
  println(saved.decode(), tag.decode());

  let words: [bytearray] = split(b"sun,sea", b",");
  let first: bytearray = b"id=42".partition(b"=").0;
  println(words[1].decode(), first.decode());
}
```

```text
GOO ZOO
sea id
```

The view still reads `GOO` after the edit. The list type gives `split` an array input. All three fields from `partition` have the same type, so the annotation on `first` is enough to select that type. The same works for a direct index on a split, as in `let item: bytearray = b"tea milk".split()[1];`, or a slice such as `let item: bytearray = b"[tea]"[1..4];`.

With `let raw = b"goo";`, `raw.upper()` returns `bytes`. Write `bytearray(raw).upper()` to edit a copy. If a result type allows either kind, as in `bytes | bytearray`, a fresh literal still defaults to `bytes`. Try the [kiosk example](../examples/kiosk.goo) or see [RFC 0101](../rfcs/0101-binary-result-context.md) for the complete list of operations.

### Adding one byte

The prelude calls `append`, `insert`, `remove` and `with_byte` can supply the `bytearray` type for a literal. This lets you build an editable buffer directly from `b"goo"`.

```rust
fn main() {
  let mut word = b"goo".append(ord(b"d"));
  let saved = word.memoryview();
  word[0] = ord(b"G");
  let food = with_byte(b"good", 0, ord(b"f"));
  println(saved.decode(), word.decode(), food.decode());
}
```

```text
good Good food
```

`append(x)` adds a byte at the end. [`insert(i, x)`](language.md#inserting-an-item) adds a byte before position `i`. [`remove(x)`](language.md#removing-one-item) skips the first equal byte if present. `with_byte(i, x)` replaces an existing byte. Each call returns a new array. For example, `b"go".insert(-1, 111n)` gives `bytearray(b'goo')`, and `b"goo".remove(111)` gives `bytearray(b'go')`.

The byte argument can be an `i32` or `int` in `0..=255`. The same rule applies to `word[i] = value;`. The index must be an `i32`. The view still reads `good` after the index update. If you already have `let raw = b"goo";`, write `raw + b"d"` for `bytes` or `bytearray(raw).append(100)` for an array.

Like other [uniform calls](language.md#uniform-calls), these use the selected function’s signature. A local `append` can give its argument a different type. See [RFC 0096](../rfcs/0096-append-context.md) and the [packet tests](../examples/sequences.goo).

### Integer inputs for bytes

Use `bytes(values)` for an immutable byte string or `bytearray(values)` for an editable buffer. `int::from_bytes(values)` interprets the same bytes as an integer. All three read an iterable of `i32` or `int` in order. For example, `bytes((65, 66))` reads a [pair](language.md#tuples-as-sequences) and produces `b"AB"`. A dictionary yields its keys. Use `.values()` to select the other column.

```rust
fn main() {
  let table = {65n: 79n, 66: 75};
  println(table.bytes().decode(), table.values().bytearray().decode());
  println(int::from_bytes(table), int::from_bytes(table.values()));
  let ramp = range(2147483647).take(4).reversed().bytes();
  println(ramp.hex(), bytes([255n]).hex());
}
```

```text
AB OK
16706 20299
03020100 ff
```

The first two keys are the character codes for `A` and `B`. Their values spell `OK`. The range produces just four selected bytes in reverse order. A value below zero or above 255 fails when read. An empty input produces an empty buffer or the integer zero.

With a single integer, `bytes(3)` creates three zero bytes and `bytes([3])` creates one byte with value 3. Use `n.to_bytes(width)` for a wider number or `text.encode()` for UTF-8. Try the [subnet example](../examples/subnet/src/address.goo) and see [RFC 0098](../rfcs/0098-checked-octets.md).

### Building a buffer from parts

A `bytes` prefix keeps the result immutable. For an editable result, give the literal that starts the expression a `bytearray` context. The suffix can be `bytes`, `bytearray` or a `memoryview`. Only the visible bytes of a view are appended.

```rust
fn main() {
  let row = b"[goo]";
  let name = row.memoryview()[1..4];
  let mut tag: bytearray = b"[" + name;
  tag += b"]";
  let old = tag.memoryview();
  tag[1] = 71;
  println(old.decode(), tag.decode());
  let mut rule: bytearray = tag.len() * b"-";
  rule[0] = 43;
  println(rule.decode(), (b"Name " + name).decode());
}
```

```text
[goo] [Goo]
+---- Name goo
```

The annotation makes the opening bracket a byte array. Both `+` and `+=` build a new value. A view of an earlier value keeps reading that version. To put a view first, choose `name.tobytes() + b"!"` or `bytearray(name) + b"!"`.

A count can go on either side of `*`. An array annotation can reach a literal in `3 * b"-"` or `b"-" * 3`. Repeating a view gives `bytes`. A stored `bytes` value keeps its type, even where an array is expected. Convert it with `bytearray(value)`.

Each append copies the growing prefix. To add many individual bytes, use [`extend`](language.md#extending-a-sequence) once. For example, `b"go".extend([111, 100])` gives a byte array containing `good`. To assemble many chunks, [join the iterable](#joining-an-iterable) with `b"".join(chunks)`. See [RFC 0094](../rfcs/0094-binary-operators.md) and the [frame example](../examples/frames.goo).

### Hexadecimal bytes

Use `bytes::fromhex` for immutable data or `bytearray::fromhex` to edit the result. Both accept `str`, `bytes`, `bytearray` and `memoryview`. Each pair of ASCII hex digits gives one byte. You can mix cases and put ASCII whitespace around pairs. `"6 7"`, `"0x67"` and `"67-6f"` are invalid.

```rust
fn main() {
  let raw = bytes::fromhex("00 01 02 03 ff");
  println(raw.hex("-", 2), raw.hex(b"-", -2));
  let mut name = bytearray::fromhex("67 6F 6f");
  name[0] = ord("G");
  println(name.decode(), name.hex(" "));
  assert(bytes::fromhex(name.hex(" ")) == b"Goo");
}
```

```text
00-0102-03ff 0001-0203-ff
Goo 47 6f 6f
```

A separator must be a single ASCII character supplied as `str` or `bytes`. It goes between bytes by default. Give a positive `i32` to group from the right or a negative one to group from the left. Zero disables grouping. A view supports the same calls, including `raw.hex(" ", -2)`. Use spaces for a readable round trip. See [RFC 0059](../rfcs/0059-hexadecimal.md) and the [color palette example](../examples/palette.goo).

### ASCII representations

Use `ascii(value)` or `value.ascii()` to display a value in an ASCII log. It starts with `repr(value)`, keeps existing quotes and escapes, then escapes each remaining non-ASCII character. Use [`isascii()`](#character-tests) to check the original text.

| Expression | Printed result |
| --- | --- |
| `repr("café")` | `"café"` |
| `ascii("café")` | `"caf\xe9"` |
| `"月🌙".ascii()` | `"\u6708\U0001f319"` |
| `ascii(["é", "\n"])` | `["\xe9", "\n"]` |
| `ascii("\\xe9")` | `"\\xe9"` |

The escape has two hexadecimal digits through U+00FF, four through U+FFFF and eight for larger scalars. Strings within collections keep one pair of quotes. The [field log](../examples/field_log.goo) uses `f"{note!a}"` to keep each note on one line. Like `!r`, `!a` uses the built-in representation even if a method or local binding supplies a different `ascii`.

[Field formats](language.md#field-formats) apply to the converted text. For `name = "café"`, `f"{name!a:>12}"` puts three spaces before the nine characters of `"caf\xe9"`. A precision may cut through an escape. The complete result must fit within 16 MiB before truncation. See [RFC 0108](../rfcs/0108-ascii-display.md).

### Character tests

Use these methods to validate a whole sequence. Text tests use Unicode 16.0. Tests on `bytes`, `bytearray` and `memoryview` use ASCII and read the selected bytes directly. Each method returns `bool`. An empty sequence passes `isascii` and `isprintable` and fails every other test below.

| Test | On text | On binary data |
| --- | --- | --- |
| `isascii()` | U+0000 through U+007F, including control characters | 0 through 127 |
| `isspace()` | The whitespace recognized by `strip()` | 9 through 13 and 32 |
| `isidentifier()` | Valid [identifier spelling](#identifier-spelling) | Unavailable |
| `isalpha()` | Letters such as `"茶"` | `A` through `Z` and `a` through `z` |
| `isalnum()` | Letters and numeric characters | ASCII letters and digits |
| `isdecimal()` | Decimal digits such as `"४"` | Unavailable |
| `isdigit()` | Decimal digits and other digits such as `"²"` | `0` through `9` |
| `isnumeric()` | Digits and other numeric characters such as `"⅓"` | Unavailable |
| `isprintable()` | Letters, marks, numbers, punctuation, symbols and ASCII space | Unavailable |

For a nonempty run of digits suitable for `int`, use `s.isdecimal()` on text and `raw.isdigit()` on bytes. Neither test permits signs or underscores. A string may contain several scalars per displayed character. For instance `"e\u{301}"` is printable, but its combining mark fails `isalpha`. See [RFC 0054](../rfcs/0054-character-tests.md) and the [spreadsheet example](../examples/columns.goo).

### Identifier spelling

Use `s.isidentifier()` or `isidentifier(s)` to check whether a string can spell a Python identifier. Decode binary input first.

```rust
fn main() {
  let labels = ["tower_2", "2nd", "茶", "e\u{301}", "\u{301}e", "class"];
  println([s for s in labels if s.isidentifier()]);
  println(b"part_3".decode().isidentifier());
}
```

The result includes `"tower_2"`, `"茶"`, `"e\u{301}"` and `"class"`. The first character must be `_` or a Unicode 16.0 `XID_Start` character. Later characters must have the `XID_Continue` property, which allows digits and combining marks. Empty strings fail.

The check leaves the spelling unchanged. A keyword can pass, so check reserved words separately when generating code. Goolang's source lexer follows its own Unicode tables. See the [header example](../examples/headers.goo) and [RFC 0075](../rfcs/0075-identifier-tests.md).

### Changing case

Use `s.upper()` and `s.lower()` on text. Goolang uses [Unicode 16.0 default case conversion](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-3/) on both targets. The result can change length. For example, `"Straße".upper()` gives `"STRASSE"`, and `"İ".lower()` contains `i` and a combining dot. `"ΟΣ".lower()` ends in `ς`, while `"ΟΣΑ".lower()` uses `σ`. Conversion is independent of the host locale.

On `bytes`, `bytearray` and `memoryview`, only ASCII letters change. For example, `b"gOo\xff".upper()` gives `b"GOO\xff"`. A byte array produces a new array and a view produces `bytes`. To change the case of UTF-8 text inside a packet, use `raw.decode().upper().encode()`. The [spreadsheet example](../examples/columns.goo) uses ASCII for column names and Unicode for headings. See [RFC 0032](../rfcs/0032-case-conversion.md).

Use these additional methods on text or binary data. Converted byte arrays are independent copies. Converting a view gives `bytes`. The three tests return `false` when no element has case, including on an empty string.

| Method | Rule | Example |
| --- | --- | --- |
| `islower()` | Every cased element is lowercase | `"a42".islower()` is true |
| `isupper()` | Every cased element is uppercase | `b"ID-1".isupper()` is true |
| `istitle()` | Each cased run begins with uppercase or titlecase, followed by lowercase | `"Goo 42".istitle()` is true |
| `capitalize()` | Titlecase the first element, lowercase the rest | `"tea CUP".capitalize()` gives `"Tea cup"` |
| `title()` | Titlecase the start of each cased run, lowercase the rest | `"tea CUP".title()` gives `"Tea Cup"` |
| `swapcase()` | Exchange uppercase and lowercase, keeping titlecase and uncased elements | `"aΣ".swapcase()` gives `"Aς"` |

Punctuation and digits break a cased run. `"it's".title()` gives `"It'S"`. A case conversion can change the number of scalars. For example, `"ß".swapcase()` gives `"SS"` and applying it again gives `"ss"`.

Use `casefold()` on text to compare names without regard to case. Both `"Straße"` and `"STRASSE"` fold to `"strasse"`. Keep the original for display. Folding uses Unicode 16.0 full default mappings and leaves normalization to the caller. Decode UTF-8 before folding. See [RFC 0055](../rfcs/0055-case-methods.md) and the [headings example](../examples/headings.goo).

### Padding fields

Use [`format(value, spec)`](language.md#reusing-a-format) to combine a width with a presentation. For example, `format(31, "#06x")` yields `"0x001f"`. The specification is a literal or a string constant. For a width calculated at runtime, use a padding method.

`ljust` appends padding and `rjust` prepends it. `center` uses both sides. These methods default to an ASCII space. `zfill` inserts zeroes after a leading ASCII `+` or `-` and at the start otherwise.

```rust
fn main() {
  println("Tea".ljust(6, "."), "5".rjust(3, "0"), "-9".zfill(4));
  println("茶".center(4, "-"), "ab".center(5, "-"));
  let field = memoryview(b"size:7")[5..].rjust(3, b"0");
  println(field, b"A".ljust(4, b"\x00").hex());
}
```

```text
Tea... 005 -009
-茶-- --ab-
b'007' 41000000
```

The `i32` width sets a minimum length. Negative or smaller widths keep the whole input. Text counts Unicode scalar values, so a combining mark occupies its own position. Supply one scalar as fill. Binary data counts bytes and accepts one byte from `bytes`, `bytearray` or `memoryview`. The fill must have that length even if no padding is necessary. For an odd amount of padding, `center` puts the extra unit on the left for odd widths and on the right for even widths.

Padding preserves the input type, except that views give `bytes`. A `bytearray` always gives an independent array. The [limit](targets.md#resource-behavior) counts UTF-8 bytes for text. See the [receipt](../examples/receipt.goo) for prices in whole cents and [minutes](../examples/minutes.goo) for a clock.

### Tab stops

`expandtabs()` advances to the next multiple of eight columns at each tab. Pass an `i32` to change the spacing. A size of zero or less removes every tab.

```rust
fn main() {
  let row = "A\tQty\tItem";
  println(row.expandtabs(4));
  println("12\t3\tTea".expandtabs(4));
  println("x\ty".expandtabs(0));
  let mut data: bytearray = b"x\t\xff";
  let wide = data.expandtabs(3);
  data[0] = 90;
  println(wide.hex(), data.hex());
}
```

```text
A   Qty Item
12  3   Tea
xy
782020ff 5a09ff
```

Each Unicode scalar counts as one column for text, even a combining mark. Each byte counts as one column for binary data. A carriage return or newline resets the column to zero. At a tab stop a tab inserts a full group of spaces.

The receiver determines the result type. Byte arrays give independent arrays. Views give `bytes` from their visible slice. The [size limit](targets.md#resource-behavior) applies to the expanded result, including every UTF-8 byte. The [caret example](../examples/caret.goo) uses tab stops to underline a word in a line of source.

### Translation tables

Use `translate` to change several characters at once. Each original character is read once, so swapping `a` and `b` works in either order. A replacement can contain several characters. An empty string deletes the character.

```rust
fn main() {
  let mut table = str::maketrans("ab", "ba", "!");
  table[ord("ß")] = "ss";
  println("baß!".translate(table));

  let strip = str::maketrans({"🌙": "moon", "·": ""});
  println(translate("🌙·light", strip));

  let shift = bytes::maketrans(b"ab", b"bc");
  let line: bytearray = b"a-b";
  println(line.translate(shift, b"-").decode(), line.decode());
}
```

```text
abss
moonlight
bc a-b
```

`str::maketrans(from, to, remove)` pairs the characters in two strings of equal length, then deletes any character listed in the optional third string. Repeated keys take their last value and keep their first position. You can also pass a dictionary with single-character keys and string replacements.

Both forms produce a `dict<i32, str>`. Read or update it with `ord("ß")`. To write a replacement by code point, use `chr(code)`. You can skip the constructor and supply a dictionary such as `{97: "A"}` to `translate`. A combining mark counts as a separate character.

For binary data, `bytes::maketrans` and `bytearray::maketrans` both return a `bytes` table with all 256 entries. Unlisted bytes keep their values. The optional second argument to `data.translate` deletes matching **input** bytes before lookup. Use `data.translate(None, b"\r")` to remove carriage returns and keep everything else. Any binary argument may be `bytes`, `bytearray` or a visible slice of a `memoryview`. A byte array produces a fresh byte array. Bytes and views produce bytes.

The [route label printer](../examples/labels.goo) converts separators in a binary record before decoding it and expanding letters such as `ü` into `ue`. The [result limit](targets.md#resource-behavior) counts encoded bytes after deletion and expansion. See [RFC 0087](../rfcs/0087-translation-tables.md) for the complete rules.

### Search, split and join

```rust
fn main() {
  let row = " 茶, pear, ,plum ".strip();
  let fields = row.split(",").map(field => field.strip());
  println(row.find("pear"), fields.len(), "|".join(fields));
  let (key, marker, data) = b"name=\x00\xff".partition(b"=");
  assert(marker == b"=");
  println(key.decode(), data.hex());
  assert(data.find(255) == 1 && data.count(data[0]) == 1);
  assert(key.startswith((b"id", b"name")));
  let lines = "id=one\r\nid=two\n".splitlines();
  assert(lines[0].rpartition("=") == ("id", "=", "one"));
  assert("a.b.c".rsplit(".", 1) == ["a.b", "c"]);
  let s = "茶=pear;茶=plum";
  let cut = s.index(";");
  assert(s.find("茶", cut) == 7 && s.rfind("=", None, cut) == 1);
  assert(s.replace("=", ": ", 1) == "茶: pear;茶=plum");
}
```

The first line is `3 4 茶|pear||plum`. The empty field stays in the list. The second line is `name 00ff`. Splitting with a byte separator lets you decode just the part that contains text.

| Method | Meaning |
| --- | --- |
| `s.find(p)`, `s.rfind(p)` | First or last start index, or `-1` when the pattern is absent |
| `s.index(p)`, `s.rindex(p)` | First or last start index, failing when the pattern is absent |
| `s.startswith(p)`, `s.endswith(p)` | Test a prefix or suffix, or any of a tuple of alternatives |
| `s.count(p)` | Count non-overlapping matches from left to right |
| `s.replace(p, value, n)` | Replace up to `n` matches from the left. Omit the count or use a negative count to replace all |
| `s.strip()`, `s.lstrip()`, `s.rstrip()` | Remove whitespace at both ends, the left or the right |
| `s.strip(chars)` | Remove any run of those elements from both ends. `lstrip` and `rstrip` also take a set of characters |
| `s.removeprefix(p)`, `s.removesuffix(p)` | Remove exactly one matching prefix or suffix |
| `s.split()` | Skip whitespace runs and omit empty fields |
| `s.split(sep)` | Split on a nonempty separator and preserve empty fields |
| `s.split(sep, n)` | Make at most `n` cuts. `None` selects whitespace splitting. Negative limits allow all cuts |
| `s.rsplit(sep, n)` | Choose cuts from the right. Both arguments are optional, as for `split` |
| `s.splitlines()`, `s.splitlines(true)` | Read lines, optionally keeping each line ending |
| `s.partition(sep)`, `s.rpartition(sep)` | Return `(before, separator, after)` for the first or last occurrence |
| `sep.join(parts)` | [Place `sep` between successive items](#joining-an-iterable) of a text or binary iterable |

Use [`count` and `index` on a list, tuple or range](language.md#counting-and-locating-equal-items) to search for one whole item. For example, `["pear", "pear"].count("pear")` gives 2 and `["pear"].count("ea")` gives 0.

Use string patterns for text and binary patterns for binary sequences. `bytes`, `bytearray` and `memoryview` can be mixed as receiver and pattern. Results preserve the receiver type, including each field of a split. Methods on views yield `bytes` for sequence results. The original values remain unchanged.

#### Joining an iterable

Use `sep.join(parts)` or `join(sep, parts)`. The built-in visits the same items as a `for` loop. A string yields one Unicode scalar at a time. A dictionary yields keys in insertion order. Use `values()` for its values and `map` for any formatting.

```rust
fn main() {
  let times = {"Quay": 0, "Museum": 4, "Hill": 9};
  println(" → ".join(times));
  println(join(" / ", times.values().map(n => str(n))));
  println("·".join("R2"));

  let state: bytearray = b"open";
  let side = b"[East]".memoryview()[1..5];
  let mut message: bytearray = b"|".join([b"R2", state, side]);
  message[1] = 51;
  println(message.decode());
}
```

```text
Quay → Museum → Hill
0 / 4 / 9
R·2
R3|open|East
```

Text joins require `str` items. For example, `",".join(times.values())` fails because the times are integers. Binary joins accept `bytes`, `bytearray`, `memoryview` and unions of those types. To store a mixture for later use, write `let parts: [bytes | bytearray | memoryview] = [b"R2", state, side];`. A direct list in the call can infer the mixture. Only visible bytes of a view enter the result.

The separator determines the result type. A `bytearray` separator produces a fresh `bytearray`. The annotation on `message` gives `b"|"` this type. A stored `bytes` separator or a view produces `bytes`. To assemble integer octets instead of chunks, use [`bytes(items)` or `bytearray(items)`](#integer-inputs-for-bytes).

An empty input yields an empty result and a single item needs no separator. Empty items count, so `"-".join(["", "a", ""])` gives `"-a-"`. The 16 MiB result limit includes every separator and counts UTF-8 bytes for text. See [RFC 0100](../rfcs/0100-iterable-join.md) and the [line map example](../examples/line_map/src/main.goo).

#### Search within part of the input

Pass an optional start and exclusive end after the pattern in `find`, `rfind`, `index`, `rindex`, `count`, `startswith` or `endswith`. Use `i32` positions. Negative values count from the end. Use `None` for the default at either end. `"tea,tea".find("tea", 1)` yields `4`, the position in the original text. Text positions count Unicode scalars and binary positions count octets.

When looking for one byte, pass its `i32` or `int` value to `find`, `rfind`, `index`, `rindex` or `count`. For example, `b"\0\xff".find(255)` yields `1`. Values outside `0..=255` fail even on an empty input. A single zero byte and an empty pattern have different meanings. `b"".count(0)` yields `0` and `b"".count(b"")` yields `1`.

To check several prefixes or suffixes, pass a tuple to `startswith` or `endswith`. For example, `"pear.goo".endswith((".goo", ".txt"))` yields `true`. Each candidate must be a sequence of the right kind. Binary candidates may mix `bytes`, `bytearray` and `memoryview`. These two methods accept unit `()` to mean no choices and always return `false` in that case. To combine groups of alternatives, [add two nonempty tuples](language.md#concatenating-tuples), as in `"pear.goo".endswith((".md",) + (".goo",))`. The singleton `("",)` offers one empty string. See [RFC 0053](../rfcs/0053-search-patterns.md) and the [packet example](../examples/sequences.goo).

An empty pattern matches every boundary in a valid interval. `"海".find("", 1)` yields `1`, while `"海".find("", 2)` yields `-1`. An empty replacement pattern inserts between elements and at both ends. For example, `"海".replace("", "-")` yields `"-海-"` and `"海".replace("", "-", 1)` yields `"-海"`. See [RFC 0052](../rfcs/0052-search-bounds.md).

#### Splitting and partitioning

Binary whitespace consists of ASCII space, tab, line feed, vertical tab, form feed and carriage return. Whitespace splitting keeps the remainder intact after the limit. For instance, `"  a   b  c ".split(None, 1)` yields `["a", "b  c "]`. From the right, `"  a   b  c ".rsplit(None, 1)` yields `["  a   b", "c"]`.

Use `partition` to distinguish `"key="` from `"key"`. The triples are `("key", "=", "")` and `("key", "", "")`. An empty middle field means the delimiter was missing. On a miss `rpartition` places the whole input in the last field. Explicit split and partition separators must be nonempty.

`splitlines` treats CRLF as one ending. Empty input has no lines and a final ending adds no extra line. Binary data recognizes CR, LF and CRLF. Text recognizes additional [Unicode line boundaries](../rfcs/0051-splitting.md#rules). See [RFC 0021](../rfcs/0021-text-methods.md), [RFC 0051](../rfcs/0051-splitting.md) and [the record example](../examples/records.goo).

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

Conditions require `bool`. `true` and `false` also accept the spellings `True` and `False`. `bool(x)` returns false for zero, empty sequences or collections, and `None`. A [tuple](language.md#tuple-truth) always has at least one field, so `bool((0, 0))` is `true`. The built-in conversion still requires an explicit call in a condition. Unit `()` has no truth conversion. The ordinary text form of booleans stays lowercase.

## Sharing data

Goolang uses garbage collection. Passing a value, assigning it to another binding or capturing it in a closure leaves it usable. `let mut` changes which value a binding refers to. A closure keeps its original capture. For a mutable local, [indexed updates](language.md#indexed-updates) replace the binding with an updated list, dictionary or byte array. A [slice assignment](language.md#slice-assignment) can insert or delete list elements or bytes. Other bindings and saved views keep their previous contents. There are no ownership, borrowing or lifetime annotations. [RFC 0008](../rfcs/0008-managed-values.md) describes the collector. [RFC 0009](../rfcs/0009-python-primitives.md) records the scalar rules and their compatibility with existing programs.
