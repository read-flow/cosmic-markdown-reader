# cosmic-markdown-reader

A standalone COSMIC desktop reader for Markdown documents, with Mermaid and PlantUML
diagrams and inline images. MIT licensed.

| Crate | What it is |
|---|---|
| [`cosmic-markdown`](cosmic-markdown/) | Markdown parsing into content blocks, diagram rendering (Mermaid, PlantUML) and inline images. |
| [`cosmic-markdown-reader`](cosmic-markdown-reader/) | The reader application: window, contents sidebar, settings and localisation. |

The page layout and the shared widgets come from
[`cosmic-reader-kit`](https://github.com/read-flow/cosmic-reader-kit).

## Development

```bash
just build        # cargo build --workspace
just test         # cargo nextest run --workspace
just fmt-check    # cargo +nightly fmt --check
just check        # cargo clippy --workspace --all-targets
```

## Install

See [cosmic-markdown-reader/README.md](cosmic-markdown-reader/README.md).

## License

MIT. See [LICENSE-MIT](LICENSE-MIT).
