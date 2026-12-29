# Markdown Reader for COSMIC Desktop

Open a Markdown file from the command line or use **File → Open** in the reader.
The contents sidebar navigates headings; use the arrows to expand or collapse
sections. Open **View → View settings** or use the header’s view options button
to adjust text size, choose a font and a monospace font for code, justify
paragraphs, switch between scrolling and pages, and select single, dual or
automatic page layouts. Local
Markdown links open in the reader; web links open in the system browser.
Local and remote images are displayed in the document.

The interface follows the system language and supports English, French and Dutch.

## Local installation

```sh
cargo build --locked --release -p cosmic-markdown-reader
sh cosmic-markdown-reader/install-local.sh
```

The installer places the binary in `$XDG_BIN_HOME` or `~/.local/bin`, and the
desktop entry and icon in `$XDG_DATA_HOME` or `~/.local/share`.

## Local tree-sitter grammars

Fences in languages outside the built-in set can use tree-sitter grammars
installed on this computer. Nothing is loaded until you enable a directory.
Enable directories with the `grammar_directories` key of the app's configuration,
at `$XDG_CONFIG_HOME/cosmic/io.github.read_flow.CosmicMarkdownReader/v1/grammar_directories`
(or `~/.config/cosmic/…` when unset). The file holds a list of absolute paths, in
priority order:

```ron
["/home/you/.config/emacs/tree-sitter", "/home/you/grammars"]
```

Each enabled directory is scanned for grammars in two forms:

- `libtree-sitter-<id>.so` on Linux or `libtree-sitter-<id>.dylib` on macOS, with
  its highlights query in `<id>.highlights.scm` beside it.
- A descriptor, `<name>.grammar.toml`, when the file names do not carry the
  association:

  ```toml
  id = "json"
  library = "libtree-sitter-json.dylib"
  query = "json.highlights.scm"
  entry = "tree_sitter_json"
  ```

  `entry` is optional and defaults to `tree_sitter_<id>`. The library and query
  must be files inside the directory.

IDs are lowercase letters, digits, `-` and `_`, starting with a letter, up to 32
characters. A fence is matched by its language tag, case-insensitively. Built-in
languages and their aliases always take precedence. When two enabled directories
provide the same ID, the earlier one is used.

A library is opened only when a document has a fence with its ID. A grammar
without a matching query, with an incompatible parser version, or on an unsupported
platform leaves its fences as plain code, and the reason is written to the log.
Once opened, a grammar stays loaded until the app exits.

Enabled directories are trusted: their libraries run inside the app. The Flatpak
package reads them only where its filesystem permissions allow.
