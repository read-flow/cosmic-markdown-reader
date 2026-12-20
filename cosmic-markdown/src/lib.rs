//! Markdown content rendered with the shared COSMIC reading widgets.

pub mod diagram;
mod highlight;
pub mod migration;
mod plantuml;
pub mod reader;

use cosmic_reader_layout::ContentBlock;
use diagram::DiagramPalette;
use highlight::CodeHighlighter;
pub use highlight::CodePalette;
pub use highlight::is_bundled_language;
pub use highlight::register_native_grammar;

/// Theme snapshot for all rendering performed while parsing one document.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderOptions {
    pub diagrams: DiagramPalette,
    pub code: CodePalette,
}

impl RenderOptions {
    /// Capture the current COSMIC colors for diagrams and preformatted code.
    pub fn from_cosmic(theme: &cosmic::theme::Theme) -> Self {
        Self {
            diagrams: DiagramPalette::from_cosmic(theme.cosmic()),
            code: CodePalette::from_cosmic(theme),
        }
    }
}

/// Parse CommonMark and GitHub-flavored Markdown into the EPUB renderer's blocks.
/// The host resolves image paths and supplies their bytes and media type.
/// Diagrams use [`DiagramPalette::default`]; see [`parse_with_palette`].
pub fn parse(
    source: &str,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<Vec<ContentBlock>, markdown::message::Message> {
    parse_with_palette(source, DiagramPalette::default(), resolve_image)
}

/// Like [`parse`], with Mermaid and PlantUML diagrams drawn in the given palette.
pub fn parse_with_palette(
    source: &str,
    diagrams: DiagramPalette,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<Vec<ContentBlock>, markdown::message::Message> {
    parse_with_options(
        source,
        RenderOptions {
            diagrams,
            ..Default::default()
        },
        resolve_image,
    )
}

/// Parse Markdown and render diagrams and fenced code using one theme snapshot.
pub fn parse_with_options(
    source: &str,
    rendering: RenderOptions,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<Vec<ContentBlock>, markdown::message::Message> {
    let mut options = markdown::Options::gfm();
    options.compile.allow_dangerous_html = true;
    let html = markdown::to_html_with_options(source, &options)?;
    let blocks = cosmic_reader_layout::content::parse_html_with_image_resolver(
        html.as_bytes(),
        resolve_image,
    );
    Ok(render_blocks(
        blocks,
        &rendering.diagrams,
        &mut CodeHighlighter::new(rendering.code),
    ))
}

/// Parse both representations from one HTML compilation for position migration.
pub fn parse_with_legacy(
    source: &str,
    diagrams: DiagramPalette,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<
    (
        Vec<ContentBlock>,
        migration::ImageOrigins,
        Vec<ContentBlock>,
        migration::ImageOrigins,
    ),
    markdown::message::Message,
> {
    parse_with_legacy_options(
        source,
        RenderOptions {
            diagrams,
            ..Default::default()
        },
        resolve_image,
    )
}

/// Parse both representations and render them using the same options.
pub fn parse_with_legacy_options(
    source: &str,
    rendering: RenderOptions,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<
    (
        Vec<ContentBlock>,
        migration::ImageOrigins,
        Vec<ContentBlock>,
        migration::ImageOrigins,
    ),
    markdown::message::Message,
> {
    let mut options = markdown::Options::gfm();
    options.compile.allow_dangerous_html = true;
    let html = markdown::to_html_with_options(source, &options)?;
    let mut cache = std::collections::HashMap::new();
    let mut cached_resolver = |location: &str| {
        cache
            .entry(location.to_owned())
            .or_insert_with(|| resolve_image(location))
            .clone()
    };
    let (legacy, legacy_images) =
        cosmic_reader_layout::content::parse_legacy_markdown_html_with_image_origins(
            html.as_bytes(),
            &mut cached_resolver,
        );
    let (current, current_images) = cosmic_reader_layout::content::parse_markdown_html_with_origins(
        html.as_bytes(),
        &mut cached_resolver,
    );
    let mut highlighter = CodeHighlighter::new(rendering.code);
    Ok((
        render_blocks(legacy, &rendering.diagrams, &mut highlighter),
        legacy_images,
        render_blocks(current, &rendering.diagrams, &mut highlighter),
        current_images,
    ))
}

/// Reconstruct the block structure used by saved positions before inline images.
pub fn parse_legacy(
    source: &str,
    resolve_image: &mut impl FnMut(&str) -> Option<(Vec<u8>, String)>,
) -> Result<Vec<ContentBlock>, markdown::message::Message> {
    let mut options = markdown::Options::gfm();
    options.compile.allow_dangerous_html = true;
    let html = markdown::to_html_with_options(source, &options)?;
    let blocks =
        cosmic_reader_layout::content::parse_legacy_markdown_html(html.as_bytes(), resolve_image);
    let rendering = RenderOptions::default();
    Ok(render_blocks(
        blocks,
        &rendering.diagrams,
        &mut CodeHighlighter::new(rendering.code),
    ))
}

/// Render supported diagrams and highlight surviving preformatted blocks.
///
/// @feature: reading.markdown_mermaid
/// @feature: reading.markdown_plantuml
fn render_blocks(
    blocks: Vec<ContentBlock>,
    diagrams: &DiagramPalette,
    highlighter: &mut CodeHighlighter,
) -> Vec<ContentBlock> {
    blocks
        .into_iter()
        .flat_map(|block| render_block(block, diagrams, highlighter))
        .collect()
}

fn render_block(
    mut block: ContentBlock,
    diagrams: &DiagramPalette,
    highlighter: &mut CodeHighlighter,
) -> Vec<ContentBlock> {
    if let ContentBlock::Preformatted {
        text,
        spans,
        language: Some(language),
        ..
    } = &mut block
    {
        if let Some(rendered) = render_source(language, text, diagrams) {
            return rendered;
        }
        highlighter.highlight(language, text, spans);
    }
    vec![match block {
        ContentBlock::BlockQuote { children } => ContentBlock::BlockQuote {
            children: render_blocks(children, diagrams, highlighter),
        },
        ContentBlock::Figure {
            blocks,
            caption,
            caption_text,
        } => ContentBlock::Figure {
            blocks: render_blocks(blocks, diagrams, highlighter),
            caption,
            caption_text,
        },
        ContentBlock::Footnote { id, blocks } => ContentBlock::Footnote {
            id,
            blocks: render_blocks(blocks, diagrams, highlighter),
        },
        other => other,
    }]
}

/// SVG blocks for one diagram source, or `None` when it is not a diagram language
/// or does not render.
fn render_source(
    language: &str,
    text: &str,
    diagrams: &DiagramPalette,
) -> Option<Vec<ContentBlock>> {
    if language.eq_ignore_ascii_case("mermaid") {
        let options = mermaid_rs_renderer::RenderOptions {
            theme: diagrams.mermaid_theme(),
            ..mermaid_rs_renderer::RenderOptions::default()
        };
        let content = mermaid_rs_renderer::render_with_options(text, options).ok()?;
        return Some(vec![svg_block("Mermaid diagram", content)]);
    }
    if plantuml::is_language(language) {
        let svgs = plantuml::render(text, diagrams).ok()?;
        return (!svgs.is_empty()).then(|| {
            svgs.into_iter()
                .map(|svg| svg_block("PlantUML diagram", svg))
                .collect()
        });
    }
    None
}

fn svg_block(alt: &str, content: String) -> ContentBlock {
    ContentBlock::Svg {
        alt: alt.into(),
        aspect_ratio: cosmic_reader_layout::content::parse_viewbox_aspect_ratio(&content),
        content,
        style: cosmic_reader_layout::BlockStyle::default(),
    }
}

#[cfg(test)]
mod tests {
    use cosmic_reader_layout::ContentBlock;
    use rstest::rstest;

    #[rstest]
    #[case("rust", &["rs"], "let greeting = \"é中😀\";", "let")]
    #[case("javascript", &["js"], "const value = 42;", "const")]
    #[case("java", &[], "class Value {}", "class")]
    #[case("kotlin", &["kt", "kts"], "val value = 42", "val")]
    #[case("typescript", &["ts"], "const value: number = 42;", "const")]
    #[case("bash", &["sh", "shell"], "if true; then echo ok; fi", "if")]
    #[case("python", &["py"], "def value(): return 42", "def")]
    #[case("go", &["golang"], "package main", "package")]
    fn highlight_bundled_fence(
        #[case] language: &str,
        #[case] aliases: &[&str],
        #[case] code: &str,
        #[case] token: &str,
    ) {
        let canonical = colored_fence(language, code);
        assert!(
            canonical
                .iter()
                .any(|(text, color)| text == token && color.is_some()),
            "{canonical:?}"
        );
        for alias in aliases.iter().copied().chain([language]) {
            assert_eq!(colored_fence(alias, code), canonical);
            assert_eq!(colored_fence(&alias.to_ascii_uppercase(), code), canonical);
        }
    }

    fn colored_fence(language: &str, code: &str) -> Vec<(String, Option<[u8; 3]>)> {
        let source = format!("```{language}\n{code}\n```");
        let blocks = super::parse(&source, &mut |_| None).unwrap();
        let [
            ContentBlock::Preformatted {
                text,
                spans,
                language: actual,
                ..
            },
        ] = blocks.as_slice()
        else {
            panic!("{blocks:?}");
        };
        assert_eq!(
            actual.as_deref(),
            (!language.is_empty()).then_some(language)
        );
        assert_eq!(text, &format!("{code}\n"));
        assert_eq!(
            spans
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>(),
            *text
        );
        spans
            .iter()
            .map(|span| (span.text.clone(), span.color))
            .collect()
    }

    #[rstest]
    #[case("")]
    #[case("unknown")]
    #[case("jsx")]
    #[case("tsx")]

    fn highlight_plain_fallback(#[case] language: &str) {
        assert!(
            colored_fence(language, "let value = 42;")
                .iter()
                .all(|(_, color)| color.is_none())
        );
    }

    #[test]
    fn highlight_skips_inline_code() {
        let blocks = super::parse("Use `let x = 1;`.", &mut |_| None).unwrap();
        assert!(matches!(&blocks[0], ContentBlock::Paragraph { spans, .. }
            if spans.iter().all(|span| span.color.is_none())));
    }

    #[rstest]
    #[case("> ```rust\n> let value = 42;\n> ```", 0)]
    #[case("- A fence:\n\n  ```rust\n  let value = 42;\n  ```", 1)]
    fn highlight_nested_fence(#[case] source: &str, #[case] index: usize) {
        let blocks = super::parse(source, &mut |_| None).unwrap();
        let ContentBlock::BlockQuote { children } = &blocks[index] else {
            panic!("{blocks:?}");
        };
        assert!(children.iter().any(
            |block| matches!(block, ContentBlock::Preformatted { spans, .. }
            if spans.iter().any(|span| span.text == "let" && span.color.is_some()))
        ));
    }

    #[test]
    fn highlight_legacy_and_current_parses_use_the_same_palette() {
        let source = "```rust\nlet greeting = \"é中😀\";\n```";
        let rendering = super::RenderOptions::from_cosmic(&cosmic::theme::Theme::dark());
        let rendered = super::parse_with_options(source, rendering, &mut |_| None).unwrap();
        let (legacy, _, current, _) =
            super::parse_with_legacy_options(source, rendering, &mut |_| None).unwrap();
        let get_colors = |blocks: &[ContentBlock]| {
            let [ContentBlock::Preformatted { spans, .. }] = blocks else {
                panic!("{blocks:?}");
            };
            spans
                .iter()
                .map(|span| (span.text.clone(), span.color))
                .collect::<Vec<_>>()
        };
        let expected = get_colors(&rendered);
        assert!(
            expected
                .iter()
                .any(|(text, color)| text == "let" && color.is_some())
        );
        assert_eq!(get_colors(&legacy), expected);
        assert_eq!(get_colors(&current), expected);
    }

    #[test]
    fn legacy_parser_reconstructs_split_image_blocks() {
        let blocks = super::parse_legacy("before ![image](image.png) after", &mut |_| {
            Some((vec![1], "image/png".into()))
        })
        .unwrap();
        assert_eq!(blocks.len(), 3, "{blocks:?}");
        assert!(matches!(&blocks[0], ContentBlock::Paragraph { text, .. } if text == "before"));
        assert!(matches!(&blocks[1], ContentBlock::Image { .. }));
        assert!(matches!(&blocks[2], ContentBlock::Paragraph { text, .. } if text == "after"));
    }

    #[test]
    fn legacy_and_inline_text_keep_source_identities() {
        let html = b"<p>before <img src='image.png' alt='image'> after</p>";
        let mut resolve = |_: &str| Some((vec![1], "image/png".to_owned()));
        let (old, _) = cosmic_reader_layout::content::parse_legacy_markdown_html_with_image_origins(
            html,
            &mut resolve,
        );
        let (new, _) =
            cosmic_reader_layout::content::parse_markdown_html_with_origins(html, &mut resolve);
        let ContentBlock::Paragraph {
            spans: old_spans, ..
        } = &old[2]
        else {
            panic!("{old:?}")
        };
        let ContentBlock::Paragraph {
            spans: new_spans, ..
        } = &new[0]
        else {
            panic!("{new:?}")
        };
        let old_origin = &old_spans[0].origins[2];
        let new_origin = new_spans
            .iter()
            .flat_map(|span| span.origins.iter())
            .find(|origin| *origin == old_origin);
        assert_eq!(new_origin, Some(old_origin));
    }

    #[test]
    fn legacy_image_origins_survive_equal_alt_fallbacks() {
        let html = b"<p>a<img src='one' alt='same'>b<img src='two' alt='same'>c</p>";
        let (blocks, origins) =
            cosmic_reader_layout::content::parse_legacy_markdown_html_with_image_origins(
                html,
                &mut |_| None,
            );
        assert_eq!(origins, vec![(vec![1], 0), (vec![3], 1)]);
        assert!(matches!(&blocks[1], ContentBlock::Paragraph { text, .. } if text == "[same]"));
        assert!(matches!(&blocks[3], ContentBlock::Paragraph { text, .. } if text == "[same]"));
    }

    #[test]
    fn legacy_parser_preserves_list_image_split() {
        let blocks = super::parse_legacy("> - before ![image](image.png) after", &mut |_| {
            Some((vec![1], "image/png".into()))
        })
        .unwrap();
        let [ContentBlock::BlockQuote { children }] = blocks.as_slice() else {
            panic!("{blocks:?}")
        };
        let [
            ContentBlock::UnorderedList { items },
            ContentBlock::BlockQuote { .. },
        ] = children.as_slice()
        else {
            panic!("{children:?}")
        };
        assert_eq!(items[0].text, "after\nbefore");
    }

    #[test]
    fn inline_object_shaping_reserves_space_and_wraps() {
        use cosmic_text::Attrs;
        use cosmic_text::Buffer;
        use cosmic_text::FontSystem;
        use cosmic_text::Metrics;
        use cosmic_text::Shaping;
        let mut fonts = FontSystem::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(16.0, 20.0));
        buffer.set_size(Some(100.0), None);
        let base = Attrs::new();
        buffer.set_rich_text(
            [
                ("hello ", base.clone()),
                (
                    "\u{fffc}",
                    base.clone()
                        .letter_spacing(4.0)
                        .metrics(Metrics::new(16.0, 70.0))
                        .metadata(1),
                ),
                (" world", base.clone()),
            ],
            &base,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut fonts, false);
        let runs: Vec<_> = buffer.layout_runs().collect();
        let run = runs
            .iter()
            .find(|r| r.glyphs.iter().any(|g| g.metadata == 1))
            .unwrap();
        let glyph = run.glyphs.iter().find(|g| g.metadata == 1).unwrap();
        assert!(glyph.w >= 64.0, "object width: {}", glyph.w);
        assert!(run.line_height >= 70.0, "line height: {}", run.line_height);
        assert!(runs.len() >= 2, "object should wrap: {runs:?}");
    }

    #[test]
    fn adjacent_inline_objects_break_at_object_boundaries() {
        use cosmic_text::Attrs;
        use cosmic_text::Buffer;
        use cosmic_text::FontSystem;
        use cosmic_text::Metrics;
        use cosmic_text::Shaping;
        let mut fonts = FontSystem::new();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(16.0, 20.0));
        buffer.set_size(Some(100.0), None);
        let base = Attrs::new();
        let object = base.clone().letter_spacing(4.0).metadata(1);
        buffer.set_rich_text(
            [("\u{fffc}", object.clone()), ("\u{fffc}", object)],
            &base,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut fonts, false);
        let runs: Vec<_> = buffer.layout_runs().collect();
        assert_eq!(runs.len(), 2, "adjacent images should wrap: {runs:?}");
        assert!(runs.iter().all(|run| run.line_w <= 100.0));
    }

    #[test]
    fn inline_object_advance_can_be_calibrated_to_natural_width() {
        use cosmic_text::Attrs;
        use cosmic_text::Buffer;
        use cosmic_text::FontSystem;
        use cosmic_text::Metrics;
        use cosmic_text::Shaping;
        let mut fonts = FontSystem::new();
        let metrics = Metrics::new(16.0, 20.0);
        let mut buffer = Buffer::new(&mut fonts, metrics);
        buffer.set_size(Some(200.0), None);
        let base = Attrs::new();
        buffer.set_rich_text([("\u{fffc}", base.clone())], &base, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut fonts, false);
        let initial_width = buffer.layout_runs().next().unwrap().glyphs[0].w;
        let desired_width = 42.0;
        let spacing = (desired_width - initial_width) / metrics.font_size;
        buffer.set_rich_text(
            [("\u{fffc}", base.clone().letter_spacing(spacing))],
            &base,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut fonts, false);
        let actual_width = buffer.layout_runs().next().unwrap().glyphs[0].w;
        assert!(
            (actual_width - desired_width).abs() < 0.01,
            "{actual_width}"
        );
    }

    #[test]
    fn mermaid_fences_render_as_svg_and_other_code_stays_code() {
        let blocks = super::parse(
            "```mermaid\nflowchart LR\n  A[Start] --> B[End]\n```\n\n```rust\nlet x = 1;\n```",
            &mut |_| None,
        )
        .unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::Svg { content, aspect_ratio: Some(ratio), .. } if content.contains("<svg") && content.contains("Start") && *ratio > 0.0)
        );
        assert!(
            matches!(&blocks[1], ContentBlock::Preformatted { text, .. } if text.contains("let x"))
        );
    }

    #[test]
    fn diagrams_are_drawn_in_the_given_palette() {
        use cosmic::cosmic_theme::palette::Srgba;

        use super::diagram::DiagramPalette;

        let source = "```mermaid\nflowchart LR\n  A --> B\n```";
        let night = DiagramPalette {
            background: Srgba::new(0.1, 0.1, 0.1, 1.0),
            surface: Srgba::new(0.2, 0.2, 0.2, 1.0),
            foreground: Srgba::new(0.9, 0.9, 0.9, 1.0),
            accent: Srgba::new(0.0, 0.5, 1.0, 1.0),
        };
        let blocks = super::parse_with_palette(source, night, &mut |_| None).unwrap();
        let svg = match &blocks[0] {
            ContentBlock::Svg { content, .. } => content.clone(),
            _ => panic!("expected a rendered diagram"),
        };
        // Background rect, node text and node border all use the palette.
        assert!(svg.contains("fill=\"#1a1a1a\""), "{svg}");
        assert!(svg.contains("#e6e6e6"), "{svg}");
        assert!(svg.contains("#0080ff"), "{svg}");
        // The default light background is gone.
        assert!(!svg.contains("fill=\"#FFFFFF\""), "{svg}");
    }

    #[test]
    fn plantuml_fences_render_as_svg() {
        let blocks = super::parse("```plantuml\nAlice -> Bob: hello\n```", &mut |_| None).unwrap();
        assert!(matches!(
            &blocks[0],
            ContentBlock::Svg { content, alt, .. } if content.contains("<svg") && alt == "PlantUML diagram"
        ));
    }

    #[test]
    fn puml_fences_and_several_diagrams_render_each_diagram() {
        let source = "```puml\n@startuml\nA -> B\n@enduml\n@startuml\nC -> D\n@enduml\n```";
        let blocks = super::parse(source, &mut |_| None).unwrap();
        let svgs = blocks
            .iter()
            .filter(|block| matches!(block, ContentBlock::Svg { .. }))
            .count();
        assert_eq!(svgs, 2);
    }

    #[test]
    fn plantuml_that_does_not_render_stays_a_code_block() {
        let source = "```plantuml\n@startgantt\n[Task] lasts 3 days\n@endgantt\n```";
        let blocks = super::parse(source, &mut |_| None).unwrap();
        assert!(matches!(
            &blocks[0],
            ContentBlock::Preformatted { text, language: Some(language), spans, .. }
                if language == "plantuml" && text.contains("@startgantt")
                    && spans.iter().all(|span| span.color.is_none())
        ));
    }

    #[test]
    fn concepts_fixture_renders_its_plantuml_block() {
        let source = include_str!("../../cosmic-markdown-reader/fixtures/concepts.md");
        let blocks = super::parse(source, &mut |_| None).unwrap();
        assert!(blocks.iter().any(|block| matches!(
            block,
            ContentBlock::Svg { alt, .. } if alt == "PlantUML diagram"
        )));
    }

    #[test]
    fn plantuml_uses_the_palette_background() {
        let palette = super::diagram::DiagramPalette {
            background: cosmic::cosmic_theme::palette::Srgba::new(0.0, 0.0, 0.0, 1.0),
            ..super::diagram::DiagramPalette::default()
        };
        let blocks =
            super::parse_with_palette("```plantuml\nAlice -> Bob\n```", palette, &mut |_| None)
                .unwrap();
        assert!(matches!(
            &blocks[0],
            ContentBlock::Svg { content, .. } if content.contains("#000000")
        ));
    }

    #[test]
    fn invalid_mermaid_remains_visible_as_source() {
        let blocks = super::parse("```mermaid\nnot a diagram\n```", &mut |_| None).unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::Preformatted { text, spans, .. } if text.contains("not a diagram")
                && spans.iter().all(|span| span.color.is_none()))
        );
    }

    #[test]
    fn mermaid_inside_a_blockquote_is_rendered() {
        let blocks =
            super::parse("> ```mermaid\n> graph TD\n> A --> B\n> ```", &mut |_| None).unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::BlockQuote { children } if children.iter().any(|b| matches!(b, ContentBlock::Svg { .. })))
        );
    }

    #[test]
    fn sequence_diagram_is_rendered() {
        let blocks = super::parse(
            "```mermaid\nsequenceDiagram\nAlice->>Bob: Hello\n```",
            &mut |_| None,
        )
        .unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::Svg { content, .. } if content.contains("Alice") && content.contains("Bob"))
        );
    }

    #[test]
    fn mermaid_inside_a_list_is_rendered() {
        let blocks = super::parse(
            "- A diagram:\n\n  ```mermaid\n  flowchart LR\n  A --> B\n  ```",
            &mut |_| None,
        )
        .unwrap();
        assert!(blocks.iter().any(|block| matches!(block, ContentBlock::BlockQuote { children } if children.iter().any(|child| matches!(child, ContentBlock::Svg { .. })))));
    }

    #[test]
    fn renders_gfm_and_embedded_html_using_epub_blocks() {
        let blocks = super::parse(
            "# Title\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n<strong>Bold</strong>",
            &mut |_| None,
        )
        .unwrap();
        assert!(
            blocks.iter().any(
                |block| matches!(block, ContentBlock::Heading { text, .. } if text == "Title")
            )
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block, ContentBlock::Table { .. }))
        );
        assert!(blocks.iter().any(|block| matches!(block, ContentBlock::Paragraph { spans, .. } if spans.iter().any(|span| span.text == "Bold" && span.style.bold))));
    }

    #[test]
    fn resolves_markdown_images_through_host_callback() {
        let mut requested = Vec::new();
        let _ = super::parse("![diagram](images/a.png)", &mut |path| {
            requested.push(path.to_owned());
            None
        })
        .unwrap();
        assert_eq!(requested, ["images/a.png"]);
    }

    #[test]
    fn image_resolver_receives_original_urls_and_parent_paths() {
        let mut requested = Vec::new();
        super::parse(
            "![remote](https://example.com/image.png)\n\n![local](../image.png)",
            &mut |path| {
                requested.push(path.to_owned());
                None
            },
        )
        .unwrap();
        assert_eq!(requested, ["https://example.com/image.png", "../image.png"]);
    }

    #[test]
    fn task_items_keep_their_checked_state() {
        let blocks = super::parse("- [x] Done\n- [ ] Todo", &mut |_| None).unwrap();
        let ContentBlock::UnorderedList { items } = &blocks[0] else {
            panic!("expected a list");
        };
        assert!(items[0].text.contains('☑'));
        assert!(items[1].text.contains('☐'));
    }

    #[test]
    fn nested_list_content_is_not_lost() {
        let blocks = super::parse("- Parent\n  - Child", &mut |_| None).unwrap();
        assert!(blocks.iter().any(|block| matches!(block, ContentBlock::BlockQuote { children } if children.iter().any(|child| matches!(child, ContentBlock::UnorderedList { items } if items.iter().any(|item| item.text == "Child"))))));
    }

    #[test]
    fn nested_blocks_preserve_order_and_ordered_list_numbers() {
        let blocks = super::parse(
            "3. First\n4. Second\n   ![picture](x.png)\n5. Third",
            &mut |_| Some((vec![1, 2, 3], "image/png".into())),
        )
        .unwrap();
        let ContentBlock::OrderedList { start, items } = &blocks[0] else {
            panic!("expected an ordered list");
        };
        assert_eq!((*start, items.len()), (3, 3));
        assert!(items[1].spans.iter().any(|span| {
            span.image.as_ref().and_then(|image| image.data.as_deref())
                == Some([1, 2, 3].as_slice())
        }));
        assert_eq!(items[2].text, "Third");
    }

    #[test]
    fn images_with_identical_alt_text_resolve_independently() {
        let mut requested = Vec::new();
        super::parse("![same](first.png)\n\n![same](second.png)", &mut |path| {
            requested.push(path.to_owned());
            None
        })
        .unwrap();
        assert_eq!(requested, ["first.png", "second.png"]);
    }

    #[test]
    fn ordinary_fragment_links_keep_their_label() {
        let blocks = super::parse("Read [section](#details).", &mut |_| None).unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::Paragraph { text, .. } if text == "Read section.")
        );
    }

    #[test]
    fn inline_images_keep_their_order_and_link() {
        let resolver = &mut |_: &str| Some((vec![1, 2, 3], "image/png".into()));
        let blocks = super::parse("before ![image](a.png) after", resolver).unwrap();
        assert_eq!(blocks.len(), 1);
        let ContentBlock::Paragraph { text, spans, .. } = &blocks[0] else {
            panic!("expected one mixed-content paragraph");
        };
        assert_eq!(text, "before \u{fffc} after");
        assert!(spans.iter().any(
            |span| span.image.as_ref().and_then(|image| image.data.as_deref())
                == Some([1, 2, 3].as_slice())
        ));
        let blocks = super::parse("[![image](a.png)](https://example.com)", resolver).unwrap();
        assert!(
            matches!(&blocks[0], ContentBlock::LinkedImage { href, image } if href == "https://example.com" && matches!(image.as_ref(), ContentBlock::Image { data, .. } if data == &[1, 2, 3]))
        );
    }
}
