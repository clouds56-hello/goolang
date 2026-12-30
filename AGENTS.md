# Goolang project principles

- Use two spaces per indentation level in every language, including Python, example programs, and documentation snippets.
- Prefer `snake_case` for functions, variables, parameters, fields, modules and source filenames. Use `PascalCase` for types and enum variants. TypeScript may use `camelCase`. Keep established constants and identifiers defined by external APIs.
- Keep conventional filenames such as `Goo.toml` and `README.md`. Use `NNNN-short-name.md` for RFCs and preserve upstream filenames for data and licenses.
- Reserve Python source for tests and samples. Implement the compiler, both bytecode emitters, and any runtime support without Python source. Use Bun for maintenance scripts.
- Use garbage collection for language values. Keep ownership, borrowing and lifetime rules out of Goolang syntax and semantics.
- Keep the package as the compilation unit. Resolve top-level names independently of file and declaration order.
- Follow [the RFC process](rfcs/README.md) for language and package design changes. During early language development, revise implemented RFCs in place and remove superseded syntax when migrating the repository.
- Check free disk space during long builds and test runs. Periodically remove task-owned temporary files and stale Cargo artifacts. Scope cleanup to the affected package and profile so training data and installed environments under `target/` stay intact.
- Track progress with Gantodo and use Conventional Commits.
- Review your own work against the Gantodo acceptance criteria, run the relevant checks, and record the results. Mark the task done when the review passes. Keep unresolved work visible and identify self-reviews accurately.
