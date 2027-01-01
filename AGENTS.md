# AGENTS.md

## Build commands

```bash
cargo build --workspace
cargo nextest run --workspace
cargo nextest run -p cosmic-markdown diagram           # one crate, name filter
cargo +nightly fmt                                      # required before committing
cargo clippy --workspace --all-targets
```

## Layout

- **`cosmic-markdown`** (MIT) — Markdown source to `ContentBlock`s (`reader.rs`, `lib.rs`), diagram rendering (`diagram.rs` for Mermaid, `plantuml.rs` for PlantUML), and `migration.rs`, which maps between legacy and inline-image trees. Uses the `markdown` crate, `mermaid-rs-renderer` and `plantuml-rs`.
- **`cosmic-markdown-reader`** (MIT) — the desktop application (`src/main.rs`, `src/i18n.rs`). Ships `i18n/` (en, fr, nl), `resources/` (desktop entry and icon), `install-local.sh`, and `fixtures/` (sample documents used by the tests).
- **`cosmic-reader-layout`** and **`cosmic-reader-widgets`** are not in this repository. They come from [`cosmic-reader-kit`](https://github.com/read-flow/cosmic-reader-kit), pinned by tag in root `Cargo.toml` `[workspace.dependencies]`. To change them: change and release them in that repository, then bump the pin here.

## Feature catalogue

`FEATURES.toml` lists the Markdown reader's features. Implementations carry `/// @feature: <id>` annotations. The consistency check and the BDD scenarios are not set up in this repository yet.

## Scope

- **Licence**: MIT. Every dependency must be permissively licensed, except `graphviz-pure` (EPL-2.0), which is linked unmodified through `plantuml-rs`'s `dot-engine` feature — see the exception documented in `deny.toml`. Check with `cargo tree -i <crate>` and `cargo deny check licenses` before adding one.
- **Docs reflect current state only**: committed docs describe the repository as it is now. No version numbers, dates, "as of", "recently added", or migration narratives in docs. Put that history in commit messages.

## Style

- **Style: functional**: pure functions and transformation pipelines; keep I/O at the edges. Every non-trivial pure function gets a unit test.
- **Rust formatting**: nightly rustfmt, vertical imports, one per line, grouped std/external/crate (`group_imports = "StdExternalCrate"`).
- **Testing**: `rstest` (parameterized), `assert4rs`. Inline `#[cfg(test)]` modules, co-located with the code they cover.
- **TDD**: write tests before or alongside the implementation. New behaviour = new test first. Bug fix = failing regression test first, then the fix.

## Commits and changelog

- **Commit messages**: Conventional Commits (`feat(scope):`, `fix(scope):`, `refactor(scope):`, `docs(scope):`), concise, no co-author line.
- **Before committing**: run `cargo +nightly fmt`. Never commit unformatted code.
- **CHANGELOG.md**: user-facing change (new feature, behavior change, bug fix) = entry under `[Unreleased]` (`Added`/`Changed`/`Fixed`) in the same commit.
