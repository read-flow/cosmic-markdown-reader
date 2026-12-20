use std::sync::Arc;
use std::sync::LazyLock;

use arborium::GrammarStore;
use arborium::Highlighter;
use arborium_highlight::FlatToken;
use arborium_highlight::Span;
use arborium_highlight::spans_to_flat_tokens;
use cosmic_reader_layout::TextSpan;

type Rgb = [u8; 3];

/// Syntax foreground colors for the reader's code surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodePalette {
    comment: Rgb,
    string: Rgb,
    literal: Rgb,
    keyword: Rgb,
    type_name: Rgb,
    function: Rgb,
}

impl Default for CodePalette {
    fn default() -> Self {
        Self::from_cosmic(&cosmic::theme::Theme::light())
    }
}

impl CodePalette {
    /// Pick colors against the secondary container used by preformatted blocks.
    pub fn from_cosmic(theme: &cosmic::theme::Theme) -> Self {
        // The shared renderer draws monospaced spans over the opaque
        // secondary surface, even when the window uses transparency.
        let surface = theme.cosmic().secondary(false).base;
        let background = luminance([surface.red, surface.green, surface.blue]);
        let readable = |dark, light| readable_color(background, dark, light);
        Self {
            comment: readable([79, 91, 108], [173, 186, 205]),
            string: readable([29, 104, 57], [151, 221, 159]),
            literal: readable([147, 63, 23], [255, 183, 132]),
            keyword: readable([105, 46, 147], [219, 170, 250]),
            type_name: readable([0, 98, 107], [142, 223, 229]),
            function: readable([33, 75, 153], [156, 194, 255]),
        }
    }

    fn color(self, tag: &str) -> Option<Rgb> {
        // Arborium's flat tokens use the short tags from its theme slots.
        match tag {
            "c" => Some(self.comment),
            "s" => Some(self.string),
            "co" | "n" | "tl" => Some(self.literal),
            "k" | "o" => Some(self.keyword),
            "t" | "cr" => Some(self.type_name),
            "f" | "m" => Some(self.function),
            _ => None,
        }
    }
}

fn luminance(rgb: [f32; 3]) -> f32 {
    let [red, green, blue] = rgb.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn contrast(first: f32, second: f32) -> f32 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

fn rgb_luminance(rgb: Rgb) -> f32 {
    luminance(rgb.map(|channel| f32::from(channel) / 255.0))
}

fn readable_color(background: f32, dark: Rgb, light: Rgb) -> Rgb {
    [dark, light]
        .into_iter()
        .filter(|&color| contrast(background, rgb_luminance(color)) >= 4.5)
        .max_by(|&a, &b| {
            contrast(background, rgb_luminance(a))
                .total_cmp(&contrast(background, rgb_luminance(b)))
        })
        .unwrap_or_else(|| {
            if contrast(background, 0.0) >= contrast(background, 1.0) {
                [0; 3]
            } else {
                [255; 3]
            }
        })
}

static GRAMMARS: LazyLock<Arc<GrammarStore>> = LazyLock::new(|| Arc::new(GrammarStore::new()));

/// Reuse the parser across blocks within one document load.
pub(crate) struct CodeHighlighter {
    engine: Highlighter,
    palette: CodePalette,
}

impl CodeHighlighter {
    pub(crate) fn new(palette: CodePalette) -> Self {
        Self {
            engine: Highlighter::with_store(Arc::clone(&GRAMMARS)),
            palette,
        }
    }

    /// @feature: reading.markdown_syntax_highlighting
    pub(crate) fn highlight(&mut self, language: &str, text: &str, original: &mut Vec<TextSpan>) {
        let Some(language) = bundled_language(language) else {
            return;
        };
        if let Ok(captures) = self.engine.highlight_spans(language, text)
            && let Some(spans) = apply_captures(text, original, captures, self.palette)
        {
            *original = spans;
        }
    }
}

fn bundled_language(tag: &str) -> Option<&'static str> {
    match tag.to_ascii_lowercase().as_str() {
        "rust" | "rs" => Some("rust"),
        "javascript" | "js" => Some("javascript"),
        "java" => Some("java"),
        "kotlin" | "kt" | "kts" => Some("kotlin"),
        "typescript" | "ts" => Some("typescript"),
        "bash" | "sh" | "shell" => Some("bash"),
        "python" | "py" => Some("python"),
        "go" | "golang" => Some("go"),
        _ => None,
    }
}

fn apply_captures(
    text: &str,
    original: &[TextSpan],
    captures: Vec<Span>,
    palette: CodePalette,
) -> Option<Vec<TextSpan>> {
    for capture in &captures {
        // Validate raw captures before the engine's renderer normalizes them.
        text.get(capture.start as usize..capture.end as usize)?;
    }
    let trimmed_len = text.trim_end_matches('\n').len();
    let tokens = if captures
        .iter()
        .any(|capture| capture.end as usize > trimmed_len)
    {
        // Arborium trims trailing LFs before flattening and skips events beyond
        // that boundary. Keep the original bounds with an uncaptured sentinel.
        let mut source = String::with_capacity(text.len() + 1);
        source.push_str(text);
        source.push(' ');
        spans_to_flat_tokens(&source, captures)
    } else {
        spans_to_flat_tokens(text, captures)
    };
    if tokens
        .iter()
        .all(|token| palette.color(token.tag).is_none())
    {
        return None;
    }
    split_spans(text, original, tokens, palette)
}

fn split_spans(
    text: &str,
    original: &[TextSpan],
    tokens: Vec<FlatToken>,
    palette: CodePalette,
) -> Option<Vec<TextSpan>> {
    let mut tokens = tokens.into_iter().peekable();
    let mut result = Vec::new();
    let mut offset = 0;
    for span in original {
        let end = offset + span.text.len();
        if text.get(offset..end)? != span.text {
            return None;
        }
        if span.color.is_some() || span.text.is_empty() {
            result.push(span.clone());
            offset = end;
            continue;
        }

        let mut scalar = 0;
        while offset < end {
            while tokens
                .peek()
                .is_some_and(|token| token.end as usize <= offset)
            {
                tokens.next();
            }
            let (boundary, color) = match tokens.peek() {
                Some(token) if (token.start as usize) <= offset => {
                    (end.min(token.end as usize), palette.color(token.tag))
                }
                Some(token) => (end.min(token.start as usize), None),
                None => (end, None),
            };
            let piece = text.get(offset..boundary)?;
            let next_scalar = scalar + piece.chars().count();
            let origins = if span.origins.is_empty() {
                Vec::new()
            } else {
                span.origins.get(scalar..next_scalar)?.to_vec()
            };
            result.push(TextSpan {
                origins,
                image: span.image.clone(),
                text: piece.to_owned(),
                style: span.style.clone(),
                link: span.link.clone(),
                color,
                font_size_em: span.font_size_em,
            });
            offset = boundary;
            scalar = next_scalar;
        }
        if !span.origins.is_empty() && scalar != span.origins.len() {
            return None;
        }
    }
    (offset == text.len()).then_some(result)
}

#[cfg(test)]
mod tests {
    use cosmic_reader_layout::content::InlineStyle;
    use cosmic_reader_layout::content::TextOrigin;
    use rstest::rstest;

    use super::*;

    fn span(text: &str, event: usize) -> TextSpan {
        TextSpan {
            text: text.into(),
            origins: (0..text.chars().count())
                .map(|scalar| TextOrigin::Text { event, scalar })
                .collect(),
            image: None,
            style: InlineStyle {
                bold: true,
                monospaced: true,
                ..InlineStyle::default()
            },
            color: None,
            link: Some("#code".into()),
            font_size_em: Some(1.25),
        }
    }

    fn capture(start: u32, end: u32, name: &str, pattern_index: u32) -> Span {
        Span {
            start,
            end,
            capture: name.into(),
            pattern_index,
        }
    }

    #[test]
    fn highlight_respects_engine_overlap_precedence_and_original_spans() {
        let palette = CodePalette::default();
        let original = [
            span("él", 0),
            span("et中 ", 1),
            TextSpan {
                color: Some([1, 2, 3]),
                ..span("xyz", 2)
            },
        ];
        let result = apply_captures(
            "élet中 xyz",
            &original,
            vec![
                capture(0, 8, "string", 0),
                capture(2, 5, "comment", 1),
                capture(2, 5, "keyword", 2),
                capture(9, 12, "string", 0),
            ],
            palette,
        )
        .unwrap();

        let attrs = result
            .iter()
            .map(|span| (span.text.as_str(), span.color))
            .collect::<Vec<_>>();
        assert_eq!(
            attrs,
            [
                ("é", Some(palette.string)),
                ("l", Some(palette.keyword)),
                ("et", Some(palette.keyword)),
                ("中", Some(palette.string)),
                (" ", None),
                ("xyz", Some([1, 2, 3])),
            ]
        );
        assert_eq!(
            result
                .iter()
                .flat_map(|span| &span.origins)
                .collect::<Vec<_>>(),
            original
                .iter()
                .flat_map(|span| &span.origins)
                .collect::<Vec<_>>()
        );
        for span in result {
            assert_eq!(span.style, original[0].style);
            assert_eq!(span.link, original[0].link);
            assert_eq!(span.font_size_em, original[0].font_size_em);
        }
    }

    #[test]
    fn highlight_keeps_captures_that_end_in_trailing_newlines() {
        let palette = CodePalette::default();
        let code = "x\n\n";
        let result = apply_captures(
            code,
            &[span(code, 0)],
            vec![capture(0, 2, "string", 0)],
            palette,
        )
        .unwrap();
        assert_eq!(
            result
                .iter()
                .map(|span| (span.text.as_str(), span.color))
                .collect::<Vec<_>>(),
            [("x\n", Some(palette.string)), ("\n", None)]
        );
    }

    #[rstest]
    #[case(1, 2)]
    #[case(2, 20)]
    #[case(3, 2)]
    fn highlight_rejects_bad_byte_ranges(#[case] start: u32, #[case] end: u32) {
        let code = "é1";
        let original = [span(code, 0)];
        assert!(
            apply_captures(
                code,
                &original,
                vec![capture(2, 3, "number", 0), capture(start, end, "string", 0)],
                CodePalette::default(),
            )
            .is_none()
        );
    }

    #[rstest]
    #[case(cosmic::theme::Theme::light())]
    #[case(cosmic::theme::Theme::dark())]
    fn highlight_palette_contrasts_with_rendered_code_surface(
        #[case] mut theme: cosmic::theme::Theme,
        #[values(false, true)] transparent: bool,
    ) {
        theme.transparent = transparent;
        let palette = CodePalette::from_cosmic(&theme);
        let style = cosmic::theme::Container::secondary(theme.cosmic(), false);
        let Some(cosmic::iced::Background::Color(background)) = style.background else {
            panic!("expected a solid code surface");
        };
        assert_eq!(background.a, 1.0);
        let background = luminance([background.r, background.g, background.b]);
        for color in [
            palette.comment,
            palette.string,
            palette.literal,
            palette.keyword,
            palette.type_name,
            palette.function,
        ] {
            assert!(
                contrast(background, rgb_luminance(color)) >= 4.5,
                "{color:?}"
            );
            assert!(color != [0; 3] && color != [255; 3], "{color:?}");
        }
    }
}
