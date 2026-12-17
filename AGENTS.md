# Goolang project principles

- Use two spaces per indentation level in every language, including Python, example programs, and documentation snippets.
- Prefer `snake_case` for functions, variables, parameters, fields, modules and filenames. Use `PascalCase` for types and enum variants. Keep established constant names, standard filenames such as `Goo.toml` and `README.md`, and identifiers defined by external APIs.
- Reserve Python source for tests and samples. Implement the compiler, both bytecode emitters, and any runtime support without Python source. Use Bun for maintenance scripts.
- Use garbage collection for language values. Keep ownership, borrowing and lifetime rules out of Goolang syntax and semantics.
- Keep the package as the compilation unit. Resolve top-level names independently of file and declaration order.
- Follow [the RFC process](rfcs/README.md) for language and package design changes.
- Track progress with Gantodo and use Conventional Commits.
