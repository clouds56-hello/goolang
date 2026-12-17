# Unicode 16.0 source data

The [build script](../build.rs) reads local files and version-pinned Rust dependencies. It does no network access. The compiler embeds derived tables for constant evaluation and target code generation.

| Local file | Original | SHA-256 |
| --- | --- | --- |
| [derived_numeric_type_16_0_0.txt](derived_numeric_type_16_0_0.txt) | [Unicode Character Database, Numeric_Type](https://www.unicode.org/Public/16.0.0/ucd/extracted/DerivedNumericType.txt) | `786833e0a3f5ec0c0cd0940e4c15f730f3a92163f354ecd7dede28a70c0fa892` |
| [case_folding_16_0_0.txt](case_folding_16_0_0.txt) | [Unicode Character Database, case folding](https://www.unicode.org/Public/16.0.0/ucd/CaseFolding.txt) | `6f1f9c588eb4a5c718d9e8f93b782685e5c7fec872cf05e8e6878053599e09bb` |
| [unicode_license_v3.txt](unicode_license_v3.txt) | [Unicode License v3](https://www.unicode.org/license.txt) | `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96` |

These files are unchanged copies. For full default case folding the compiler reads entries marked `C` and `F`. Keep the copyright and permission notice with the Unicode data. For a version update, check the general categories and case data in [Cargo.toml](../Cargo.toml) against the same Unicode release. Regenerate the expected character test digests from an independent implementation of that release. The [character tests](../../tests/fixtures/character_tests.goo) and [case tests](../../tests/fixtures/case_methods.goo) specify the bit order shared across the [constant evaluator](../src/character.rs), [Wasm](../../tests/wasm.rs) and [CPython](../../tests/python.rs).
