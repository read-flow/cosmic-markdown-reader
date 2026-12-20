use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::RwLock;

use arborium::GrammarStore;
use arborium::Highlighter;
use arborium::advanced::CompiledGrammar;
use arborium::advanced::GrammarConfig;
use arborium::tree_sitter::LANGUAGE_VERSION;
use arborium::tree_sitter::Language;
use arborium::tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION;
use arborium::tree_sitter::ffi;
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

/// Store keys carry a prefix that matches no built-in alias, so custom grammars
/// can never replace a bundled one.
const CUSTOM_PREFIX: &str = "custom:";

static CUSTOM_IDS: LazyLock<RwLock<HashSet<String>>> = LazyLock::new(Default::default);

/// Whether a fence tag names one of the bundled languages or one of its aliases.
pub fn is_bundled_language(tag: &str) -> bool {
    bundled_language(tag).is_some()
}

/// Register a native tree-sitter grammar for fences tagged `id`.
///
/// Built-in names and aliases are refused. The language must match the parser
/// ABI range and the highlight query must compile against it.
///
/// # Safety
///
/// `language` must be the `TSLanguage` pointer returned by a grammar's entry
/// point. The library that exports that entry point must stay loaded for as long
/// as the process can highlight with the grammar, because the compiled grammar
/// refers to its code.
pub unsafe fn register_native_grammar(
    id: &str,
    language: *const c_void,
    highlights: &str,
) -> Result<(), String> {
    let id = id.to_ascii_lowercase();
    if is_bundled_language(&id) {
        return Err(format!("{id} is a built-in language"));
    }
    if language.is_null() {
        return Err(format!("{id}: grammar entry point returned null"));
    }
    let mut ids = CUSTOM_IDS.write().unwrap_or_else(|e| e.into_inner());
    if ids.contains(&id) {
        return Err(format!("{id} is already registered"));
    }
    let ptr = language.cast::<ffi::TSLanguage>();
    // SAFETY: the pointer is non-null and comes from the caller's trusted entry point.
    let abi = unsafe { ffi::ts_language_abi_version(ptr) } as usize;
    let supported = MIN_COMPATIBLE_LANGUAGE_VERSION..=LANGUAGE_VERSION;
    if !supported.contains(&abi) {
        return Err(format!("{id}: ABI {abi} outside {supported:?}"));
    }
    // SAFETY: the ABI was checked above and the caller keeps the library loaded.
    let grammar = CompiledGrammar::new(GrammarConfig {
        language: unsafe { Language::from_raw(ptr) },
        highlights_query: highlights,
        injections_query: "",
        locals_query: "",
    })
    .map_err(|e| format!("{id}: {e}"))?;
    GRAMMARS.insert(format!("{CUSTOM_PREFIX}{id}"), Arc::new(grammar));
    ids.insert(id);
    Ok(())
}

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
        let Some(language) = self.grammar_key(language) else {
            return;
        };
        if let Ok(captures) = self.engine.highlight_spans(&language, text)
            && let Some(spans) = apply_captures(text, original, captures, self.palette)
        {
            *original = spans;
        }
    }
}

impl CodeHighlighter {
    /// Built-in languages resolve first; otherwise only registered custom IDs match.
    fn grammar_key(&self, tag: &str) -> Option<String> {
        if let Some(name) = bundled_language(tag) {
            return Some(name.to_owned());
        }
        let id = tag.to_ascii_lowercase();
        CUSTOM_IDS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&id)
            .then(|| format!("{CUSTOM_PREFIX}{id}"))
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
    use cosmic_reader_layout::ContentBlock;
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

    fn rust_entry() -> *const c_void {
        // SAFETY: the Arborium Rust entry point returns a static grammar.
        unsafe { (arborium::lang_rust::language().into_raw())() }.cast()
    }

    fn custom_fence_tokens(tag: &str, code: &str) -> Vec<(String, Option<[u8; 3]>)> {
        let source = format!("```{tag}\n{code}\n```");
        let blocks = crate::parse(&source, &mut |_| None).unwrap();
        let ContentBlock::Preformatted { spans, .. } = &blocks[0] else {
            panic!("{blocks:?}");
        };
        spans
            .iter()
            .map(|span| (span.text.clone(), span.color))
            .collect()
    }

    #[test]
    fn native_grammar_highlights_its_registered_custom_tag() {
        // SAFETY: the pointer comes from the Arborium Rust grammar, which stays linked.
        unsafe {
            register_native_grammar(
                "Custom-Rust",
                rust_entry(),
                arborium::lang_rust::HIGHLIGHTS_QUERY,
            )
        }
        .unwrap();
        let tokens = custom_fence_tokens("custom-rust", "fn main() {}");
        assert!(
            tokens
                .iter()
                .any(|(text, color)| text == "fn" && color.is_some()),
            "{tokens:?}"
        );
    }

    #[test]
    fn unregistered_custom_tag_keeps_plain_code() {
        let tokens = custom_fence_tokens("never-registered", "fn main() {}");
        assert!(
            tokens.iter().all(|(_, color)| color.is_none()),
            "{tokens:?}"
        );
    }

    #[rstest]
    #[case("rust")]
    #[case("rs")]
    #[case("py")]
    #[case("Golang")]
    fn native_grammar_refuses_built_in_names_and_aliases(#[case] id: &str) {
        assert!(is_bundled_language(id));
        // SAFETY: the rejected registration never retains the pointer.
        let result = unsafe {
            register_native_grammar(id, rust_entry(), arborium::lang_rust::HIGHLIGHTS_QUERY)
        };
        assert!(result.is_err());
    }

    #[test]
    fn native_grammar_refuses_null_and_bad_queries_without_registering() {
        // SAFETY: a null pointer is rejected before any dereference.
        let null = unsafe { register_native_grammar("null-grammar", std::ptr::null(), "") };
        assert!(null.unwrap_err().contains("null"));
        // SAFETY: the pointer comes from the Arborium Rust grammar, which stays linked.
        let bad = unsafe {
            register_native_grammar("bad-query", rust_entry(), "(invented_node) @keyword")
        };
        assert!(bad.is_err());
        assert!(
            custom_fence_tokens("bad-query", "fn main() {}")
                .iter()
                .all(|(_, color)| color.is_none())
        );
    }

    #[test]
    fn native_grammar_rejects_duplicate_registration() {
        // SAFETY: the pointer comes from the Arborium Rust grammar, which stays linked.
        let first = unsafe {
            register_native_grammar(
                "duplicate-rust",
                rust_entry(),
                arborium::lang_rust::HIGHLIGHTS_QUERY,
            )
        };
        assert!(first.is_ok());
        // SAFETY: as above.
        let second = unsafe {
            register_native_grammar(
                "DUPLICATE-rust",
                rust_entry(),
                arborium::lang_rust::HIGHLIGHTS_QUERY,
            )
        };
        assert!(second.unwrap_err().contains("already registered"));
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
