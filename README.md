# Markdown Reader for COSMIC

![Markdown Reader icon](cosmic-markdown-reader/resources/io.github.read_flow.CosmicMarkdownReader.svg)

[![CI](https://img.shields.io/github/actions/workflow/status/read-flow/cosmic-markdown-reader/ci.yml?branch=main&logo=githubactions&logoColor=white&label=CI)](https://github.com/read-flow/cosmic-markdown-reader/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/actions/workflow/status/read-flow/cosmic-markdown-reader/release.yml?logo=githubactions&logoColor=white&label=release)](https://github.com/read-flow/cosmic-markdown-reader/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/read-flow/cosmic-markdown-reader?logo=github&logoColor=white&label=latest)](https://github.com/read-flow/cosmic-markdown-reader/releases)
[![License](https://img.shields.io/github/license/read-flow/cosmic-markdown-reader?logo=opensourceinitiative&logoColor=white&label=license)](LICENSE-MIT)
[![Stars](https://img.shields.io/github/stars/read-flow/cosmic-markdown-reader?logo=github&logoColor=white&label=stars)](https://github.com/read-flow/cosmic-markdown-reader/stargazers)
[![Issues](https://img.shields.io/github/issues/read-flow/cosmic-markdown-reader?logo=github&logoColor=white&label=issues)](https://github.com/read-flow/cosmic-markdown-reader/issues)

![COSMIC desktop](https://img.shields.io/badge/desktop-COSMIC-3584e4)
![Linux packages](https://img.shields.io/badge/Linux-tarball%20%7C%20deb%20%7C%20Flatpak-2f855a?logo=linux&logoColor=white)
![macOS bundle](https://img.shields.io/badge/macOS-arm64%20app%20bundle-555555?logo=apple&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-libcosmic-orange?logo=rust&logoColor=white)

A native **COSMIC desktop Markdown reader** for local documents. It renders
Markdown as a typeset reading view, with Mermaid and PlantUML diagrams,
offline syntax highlighting, inline images, a contents sidebar, and both
scrolling and page-based layouts.

Built in Rust with [`libcosmic`](https://github.com/pop-os/libcosmic) and the
shared [`cosmic-reader-kit`](https://github.com/read-flow/cosmic-reader-kit).

## Highlights

| Area | What it gives you |
|---|---|
| **Markdown reading** | Headings, paragraphs, lists, tables, block quotes, links, code fences, and inline formatting rendered as document content. |
| **Diagrams** | Mermaid and PlantUML diagrams render inline; diagrams that cannot be rendered stay visible as code. |
| **Code blocks** | Offline syntax highlighting for Rust, JavaScript, TypeScript, Java, Kotlin, Python, Go, and Bash, plus optional tree-sitter grammars from directories you enable. Copy code with one click. |
| **Images** | Local and remote images display inline; click an image to view it full-size and press `Esc` to return. |
| **Navigation** | A collapsible contents sidebar follows the document headings. Local Markdown links stay in the reader; web links open in your browser. |
| **Reading modes** | Read in scrolling view or paginated pages, with single, automatic, or dual-page layouts. Reading position is restored per document. |
| **View settings** | Justify paragraphs, pick the document and monospace fonts, and adjust text size. View settings are remembered across restarts through `cosmic-config`. |
| **COSMIC integration** | Native COSMIC interface that follows the system language (English, French, and Dutch) and theme. A start page explains the reader when no document is open. |

## How it fits together

```mermaid
C4Container
    title Container diagram for Markdown Reader

    Person(reader_user, "Reader", "Reads local Markdown documents")

    System_Boundary(workspace, "COSMIC Markdown Reader workspace") {
        Container(app, "cosmic-markdown-reader", "Rust / libcosmic", "COSMIC app shell, contents sidebar, view settings, and localisation")
        Container(markdown, "cosmic-markdown", "Rust library", "Parses Markdown into content blocks and renders diagrams and images")
        ContainerDb(storage, "cosmic-config storage", "cosmic-config", "Stores view preferences, grammar directories, and reading positions")
    }

    System_Ext(kit, "cosmic-reader-kit", "Shared layout, pagination, font picker, and navigation widgets")
    System_Ext(libcosmic, "libcosmic / iced", "Native COSMIC UI toolkit, renderer, and theme integration")

    Rel(reader_user, app, "Opens documents and changes view settings")
    Rel(app, markdown, "Parses and renders document content")
    Rel(app, kit, "Uses layout and widgets")
    Rel(app, storage, "Reads and writes settings and reading positions")
    Rel(markdown, libcosmic, "Builds content blocks")
    Rel(kit, libcosmic, "Builds COSMIC widgets and pages")
    Rel(app, libcosmic, "Runs the native COSMIC window")
```

## Project layout

| Crate / component | Role |
|---|---|
| [`cosmic-markdown`](cosmic-markdown/) | Turns Markdown source into content blocks, renders Mermaid and PlantUML diagrams, handles inline images, and migrates saved reading positions. |
| [`cosmic-markdown-reader`](cosmic-markdown-reader/) | The COSMIC application: window, menus, contents sidebar, view settings, localisation, desktop resources, and installers. |
| [`cosmic-reader-kit`](https://github.com/read-flow/cosmic-reader-kit) | Shared page layout, pagination, font picker, and navigation widgets, pinned as a dependency. |

## Install

Release packages are published on the
[GitHub releases page](https://github.com/read-flow/cosmic-markdown-reader/releases).

| Target | Package | Notes |
|---|---|---|
| Linux x86_64 / arm64 | Portable `.tar.gz`, `.deb`, Flatpak | The portable archive includes `install-local.sh`; Flatpak bundles are built for both architectures. |
| macOS arm64 | `.zip` app bundle | The app is not code-signed; open it from the Finder context menu with **Open** the first time. |

Build and install locally from source:

```sh
cargo build --locked --release -p cosmic-markdown-reader
sh cosmic-markdown-reader/install-local.sh
```

The installer places the binary in `$XDG_BIN_HOME` or `~/.local/bin`, and the
desktop entry and icon in `$XDG_DATA_HOME` or `~/.local/share`. See
[cosmic-markdown-reader/README.md](cosmic-markdown-reader/README.md) for usage,
configuration, and local tree-sitter grammar setup.

## Development

| Command | Purpose |
|---|---|
| `just build` | Build the workspace with `cargo build --workspace`. |
| `just test` | Run all tests with `cargo nextest run --workspace`. |
| `just fmt` | Format the workspace with nightly `rustfmt`. |
| `just fmt-check` | Check formatting without changing files. |
| `just check` | Run `cargo clippy --workspace --all-targets`. |

The workspace uses nightly `rustfmt` with grouped, one-per-line imports. Tests
include golden UI snapshots, reader layout checks, config round-trips, and
Markdown parsing/diagram coverage.

## Configuration

View settings are stored with `cosmic-config` under the app configuration
directory, `$XDG_CONFIG_HOME/cosmic/io.github.read_flow.CosmicMarkdownReader/v1/`.
The same configuration tree holds the optional `grammar_directories` list for
loading tree-sitter grammars from user-enabled directories.

## License

MIT. See [LICENSE-MIT](LICENSE-MIT).
