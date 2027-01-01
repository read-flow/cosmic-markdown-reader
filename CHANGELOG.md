# Changelog

All notable changes to this repository are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Changed

- PlantUML diagrams render with an updated `plantuml-rs` revision. Graph diagrams (class, object, state, component, C4, usecase) lay out with the `graphviz-pure` dot engine; sequence and activity diagrams keep the built-in engine.
- Paragraphs, lists, images, code blocks, and quotes are separated by the theme's small spacing instead of a fixed 8 pixels, so the gap follows the desktop density setting. Reader kit pin moves to `v0.5.0`.

## [0.3.0] - 2026-12-30

### Added

- View settings can justify paragraphs, choose the font used for document text, and choose the monospace font used for code blocks.
- View settings are remembered across restarts.

### Changed

- Tables size their columns to their content, honour the width hints their markup carries, and shrink oversized tables to fit. Reader kit pin moves to `v0.4.0`.
- Dependencies updated to their latest versions.

## [0.2.0] - 2026-12-20

### Added

- Offline syntax highlighting for Rust, JavaScript, Java, Kotlin, TypeScript, Bash, Python, and Go code fences.
- Opt-in highlighting for other fence languages with tree-sitter grammars from user-enabled directories.

### Changed

- Dependencies updated to their latest versions.
- Code blocks honour their font-size style. Reader kit pin moves to `v0.1.4`.
- The start page explains what the reader does and how to open and navigate documents. It shows why a document could not be opened.
- A command-line path that is not a `.md` or `.markdown` file shows the start page with a reason instead of opening.

### Fixed

- Center the reading column in scrolling view on wide windows.

## [0.1.2] - 2026-12-19

### Added

- Release packages: a portable Linux tarball, a `.deb`, a Flatpak (x86_64 and aarch64) and an unsigned macOS arm64 app bundle.

### Changed

- Pin the reader kit to `v0.1.3`. Take `cosmic-text` 0.19.0 from crates.io instead of the pop-os git tag. The source is identical.

## [0.1.1] - 2026-12-19

### Changed

- Carry clippy autofixes, rustfmt and mermaid/PlantUML golden fixes from read-flow. Pin `plantuml-rs` to `2532c17` and the reader kit to `v0.1.1`.

## [0.1.0] - 2026-12-19

### Added

- `cosmic-markdown` and `cosmic-markdown-reader`, split out of the Read Flow repository.

[Unreleased]: https://github.com/read-flow/cosmic-markdown-reader/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/read-flow/cosmic-markdown-reader/releases/tag/v0.3.0
[0.2.0]: https://github.com/read-flow/cosmic-markdown-reader/releases/tag/v0.2.0
[0.1.2]: https://github.com/read-flow/cosmic-markdown-reader/releases/tag/v0.1.2
[0.1.1]: https://github.com/read-flow/cosmic-markdown-reader/releases/tag/v0.1.1
[0.1.0]: https://github.com/read-flow/cosmic-markdown-reader/releases/tag/v0.1.0
