# Unicode 16.0 source data

The [build script](../build.rs) reads local files and version-pinned Rust dependencies. It does no network access. The compiler embeds derived tables for constant evaluation and target code generation.

| Local file | Original | SHA-256 |
| --- | --- | --- |
| [DerivedNumericType-16.0.0.txt](DerivedNumericType-16.0.0.txt) | [Unicode Character Database, Numeric_Type](https://www.unicode.org/Public/16.0.0/ucd/extracted/DerivedNumericType.txt) | `786833e0a3f5ec0c0cd0940e4c15f730f3a92163f354ecd7dede28a70c0fa892` |
| [Unicode-License-v3.txt](Unicode-License-v3.txt) | [Unicode License v3](https://www.unicode.org/license.txt) | `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96` |

Both files are unchanged copies. Keep the copyright and permission notice with the Unicode data. For a version update, check the general categories and case data in [Cargo.toml](../Cargo.toml) against the same Unicode release. Regenerate the expected character test digests from an independent implementation of that release. The [reference bit order](../../tests/fixtures/character_tests.goo) is shared across the [constant evaluator](../src/character.rs), [Wasm](../../tests/wasm.rs) and [CPython](../../tests/python.rs).
