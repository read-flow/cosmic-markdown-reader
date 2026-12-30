use std::collections::HashMap;
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use cosmic::Action;
use cosmic::Application;
use cosmic::ApplicationExt;
use cosmic::Element;
use cosmic::Task;
use cosmic::app::Core;
use cosmic::cosmic_config::Config;
use cosmic::cosmic_config::ConfigGet;
use cosmic::cosmic_config::ConfigSet;
use cosmic::iced::ContentFit;
use cosmic::iced::Event;
use cosmic::iced::Length;
use cosmic::iced::Subscription;
use cosmic::iced::alignment::Horizontal;
use cosmic::iced::event;
use cosmic::iced::keyboard::Event as KeyEvent;
use cosmic::iced::keyboard::Key;
use cosmic::iced::keyboard::key::Named;
use cosmic::widget;
use cosmic::widget::about::About;
use cosmic::widget::menu;
use cosmic_markdown::RenderOptions;
use cosmic_markdown::reader::Reader;
use cosmic_markdown::reader::ReaderMessage;
use cosmic_reader_layout::page_view::DualPageMode;
use cosmic_reader_layout::page_view::PageViewMessage;
use cosmic_reader_layout::pagination::PageAnchor;
use cosmic_reader_layout::render::BookImage;
use cosmic_reader_layout::render::RenderMessage;
use cosmic_reader_widgets::FontPicker;
use cosmic_reader_widgets::NavTree;
use cosmic_reader_widgets::nav_items_from_depths;
use sha2::Digest;
use sha2::Sha256;

#[derive(Clone, Debug)]
enum Message {
    Open,
    Selected(Option<PathBuf>),
    Loaded(
        u64,
        PathBuf,
        Option<String>,
        Result<
            (
                Vec<cosmic_reader_layout::ContentBlock>,
                bool,
                String,
                Option<MigrationData>,
            ),
            String,
        >,
    ),
    ImagesLoaded(u64, Result<Vec<cosmic_reader_layout::ContentBlock>, String>),
    SystemThemeChanged,
    Reader(ReaderMessage),
    ScrollInput,
    SetPaginated(bool),
    RestoreScroll {
        generation: u64,
        epoch: u64,
        anchor: PageAnchor,
    },
    TextSize(f32),
    SetJustifyParagraphs(bool),
    FontOptionsLoaded(Vec<&'static str>),
    FontPicker(FontTarget, FontPickerAction),
    SelectHeading(PageAnchor),
    SelectContents(usize),
    ToggleContents,
    ToggleContentsBranch(usize),
    Spread(DualPageMode),
    CloseImage,
    ToggleContext(ContextPage),
    LaunchUrl(String),
}

/// Which font a font picker chooses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FontTarget {
    Text,
    Monospace,
}

#[derive(Clone, Debug)]
enum FontPickerAction {
    Open,
    Close,
    Query(String),
    Select(String),
}

#[derive(Default)]
struct FontPickerState {
    options: Vec<&'static str>,
    /// The text the input shows: the confirmed font's label while idle, the
    /// typed text while editing.
    value: String,
    /// The text the options are filtered by, `None` while not editing.
    query: Option<String>,
    focused: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ContextPage {
    #[default]
    About,
    ViewSettings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MenuAction {
    Open,
    Contents,
    ViewSettings,
    About,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Message {
        match self {
            Self::Open => Message::Open,
            Self::Contents => Message::ToggleContents,
            Self::ViewSettings => Message::ToggleContext(ContextPage::ViewSettings),
            Self::About => Message::ToggleContext(ContextPage::About),
        }
    }
}

struct App {
    core: Core,
    reader: Option<Reader>,
    path: Option<PathBuf>,
    error: Option<String>,
    show_contents: bool,
    show_condensed_contents: bool,
    collapsed_contents: HashSet<usize>,
    selected_contents: Option<usize>,
    key_binds: HashMap<menu::KeyBind, MenuAction>,
    image: Option<BookImage>,
    scroll_y: f32,
    about: About,
    context_page: ContextPage,
    load_generation: u64,
    scroll_epoch: u64,
    position_can_save: bool,
    /// Theme snapshot used to render the current document.
    render_options: RenderOptions,
    preferences: ViewPreferences,
    text_font_picker: FontPickerState,
    monospace_font_picker: FontPickerState,
}

const VIEW_PREFERENCES_VERSION: u64 = 1;
const MIN_TEXT_SIZE: f32 = 10.0;
const MAX_TEXT_SIZE: f32 = 32.0;
const DEFAULT_TEXT_SIZE: f32 = 16.0;

const KEY_PAGINATED: &str = "paginated";
const KEY_DUAL_PAGE: &str = "dual_page";
const KEY_JUSTIFY_PARAGRAPHS: &str = "justify_paragraphs";
const KEY_TEXT_FONT: &str = "text_font";
const KEY_MONOSPACE_FONT: &str = "monospace_font";
const KEY_TEXT_SIZE: &str = "text_size";

#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewPreferences {
    scrolling: bool,
    spread: DualPageMode,
    justify_paragraphs: bool,
    font_family: FontFamily,
    monospace_font: Option<&'static str>,
    font_size: f32,
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            scrolling: true,
            spread: DualPageMode::Auto,
            justify_paragraphs: false,
            font_family: FontFamily::default(),
            monospace_font: None,
            font_size: DEFAULT_TEXT_SIZE,
        }
    }
}

fn clamp_text_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
    } else {
        DEFAULT_TEXT_SIZE
    }
}

fn spread_key(spread: DualPageMode) -> &'static str {
    match spread {
        DualPageMode::Off => "off",
        DualPageMode::Auto => "auto",
        DualPageMode::On => "on",
    }
}

fn spread_from_key(key: &str) -> Option<DualPageMode> {
    match key {
        "off" => Some(DualPageMode::Off),
        "auto" => Some(DualPageMode::Auto),
        "on" => Some(DualPageMode::On),
        _ => None,
    }
}

fn read_view_preferences(config: &Config) -> ViewPreferences {
    let defaults = ViewPreferences::default();
    let scrolling = config
        .get::<bool>(KEY_PAGINATED)
        .map(|paginated| !paginated)
        .unwrap_or(defaults.scrolling);
    let spread = config
        .get::<String>(KEY_DUAL_PAGE)
        .ok()
        .and_then(|key| spread_from_key(&key))
        .unwrap_or(defaults.spread);
    let justify_paragraphs = config
        .get::<bool>(KEY_JUSTIFY_PARAGRAPHS)
        .unwrap_or(defaults.justify_paragraphs);
    let font_family = config
        .get::<String>(KEY_TEXT_FONT)
        .map(|label| FontFamily::from_stored(&label))
        .unwrap_or(defaults.font_family);
    let monospace_font = config
        .get::<String>(KEY_MONOSPACE_FONT)
        .map(|label| fonts::monospace_from_stored(&label))
        .unwrap_or(defaults.monospace_font);
    let font_size = config
        .get::<f32>(KEY_TEXT_SIZE)
        .map(clamp_text_size)
        .unwrap_or(defaults.font_size);
    ViewPreferences {
        scrolling,
        spread,
        justify_paragraphs,
        font_family,
        monospace_font,
        font_size,
    }
}

fn write_view_preferences(
    config: &Config,
    preferences: &ViewPreferences,
) -> Result<(), cosmic::cosmic_config::Error> {
    let transaction = config.transaction();
    transaction.set(KEY_PAGINATED, !preferences.scrolling)?;
    transaction.set(KEY_DUAL_PAGE, spread_key(preferences.spread))?;
    transaction.set(KEY_JUSTIFY_PARAGRAPHS, preferences.justify_paragraphs)?;
    transaction.set(KEY_TEXT_FONT, preferences.font_family.label())?;
    transaction.set(
        KEY_MONOSPACE_FONT,
        preferences
            .monospace_font
            .unwrap_or(fonts::SYSTEM_MONOSPACE),
    )?;
    transaction.set(KEY_TEXT_SIZE, preferences.font_size)?;
    transaction.commit()
}

fn apply_view_preferences(reader: &mut Reader, preferences: &ViewPreferences) {
    reader.scrolling = preferences.scrolling;
    reader.spread = preferences.spread;
    reader.font_size = preferences.font_size;
    reader.justify_paragraphs = preferences.justify_paragraphs;
    reader.family = preferences.font_family.to_family();
    reader.monospace = preferences.monospace_font;
}

/// Capture the active theme for document rendering.
fn current_render_options() -> RenderOptions {
    RenderOptions::from_cosmic(&cosmic::theme::active())
}

fn collapsed_branches(depths: impl Iterator<Item = usize>) -> HashSet<usize> {
    let mut depths = depths.enumerate().peekable();
    let mut collapsed = HashSet::new();
    while let Some((index, depth)) = depths.next() {
        if depths.peek().is_some_and(|(_, next)| *next > depth) {
            collapsed.insert(index);
        }
    }
    collapsed
}

fn position_key(path: &Path) -> String {
    use std::fmt::Write;
    Sha256::digest(path.as_os_str().as_encoded_bytes())
        .iter()
        .fold(String::from("document_"), |mut output, byte| {
            write!(output, "{byte:02x}").expect("write to string");
            output
        })
}

type SavedPosition = (usize, usize, usize, f32, bool);

fn current_position_key(path: &Path) -> String {
    format!("{}_v2", position_key(path))
}

fn read_position(config: &Config, path: &Path) -> Option<(SavedPosition, bool)> {
    config
        .get(&current_position_key(path))
        .ok()
        .map(|position| (position, false))
        .or_else(|| {
            config
                .get(&position_key(path))
                .ok()
                .map(|position| (position, true))
        })
}

fn write_position(
    config: &Config,
    path: &Path,
    position: SavedPosition,
) -> Result<(), cosmic::cosmic_config::Error> {
    config.set(&current_position_key(path), position)
}

type MigrationData = (
    Vec<cosmic_reader_layout::ContentBlock>,
    cosmic_markdown::migration::ImageOrigins,
    cosmic_markdown::migration::ImageOrigins,
);

/// @feature: reading.markdown_mermaid
/// @feature: reading.markdown_plantuml
/// @feature: reading.markdown_inline_images
fn parse_document(
    path: &Path,
    source: &str,
    fetch_remote: bool,
    render_options: RenderOptions,
) -> Result<(Vec<cosmic_reader_layout::ContentBlock>, bool), String> {
    parse_document_inner(path, source, fetch_remote, false, render_options)
        .map(|(blocks, remote, _)| (blocks, remote))
}

fn parse_document_inner(
    path: &Path,
    source: &str,
    fetch_remote: bool,
    migrate: bool,
    render_options: RenderOptions,
) -> Result<
    (
        Vec<cosmic_reader_layout::ContentBlock>,
        bool,
        Option<MigrationData>,
    ),
    String,
> {
    grammars::prepare_document(source);
    let base = url::Url::from_file_path(path.canonicalize().map_err(|e| e.to_string())?)
        .map_err(|_| "invalid document path".to_string())?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut has_remote = false;
    let mut resolve = |location: &str| {
        let url = base.join(location).ok()?;
        let (bytes, media_type) = if matches!(url.scheme(), "https" | "http") {
            has_remote = true;
            if !fetch_remote {
                return None;
            }
            let response = client
                .get(url.clone())
                .send()
                .ok()?
                .error_for_status()
                .ok()?;
            let mime = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .map(str::to_owned)
                .filter(|v| v.starts_with("image/"));
            let mut bytes = Vec::new();
            response
                .take(10 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > 10 * 1024 * 1024 {
                return None;
            }
            (
                bytes,
                mime.unwrap_or_else(|| cosmic_reader_layout::content::guess_media_type(url.path())),
            )
        } else if url.scheme() == "file" {
            let file = std::fs::File::open(url.to_file_path().ok()?).ok()?;
            let mut bytes = Vec::new();
            file.take(10 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > 10 * 1024 * 1024 {
                return None;
            }
            (
                bytes,
                cosmic_reader_layout::content::guess_media_type(url.path()),
            )
        } else {
            return None;
        };
        Some((bytes, media_type))
    };
    let (blocks, migration) = if migrate {
        let (legacy, old_images, current, new_images) =
            cosmic_markdown::parse_with_legacy_options(source, render_options, &mut resolve)
                .map_err(|e| e.to_string())?;
        (current, Some((legacy, old_images, new_images)))
    } else {
        (
            cosmic_markdown::parse_with_options(source, render_options, &mut resolve)
                .map_err(|e| e.to_string())?,
            None,
        )
    };
    Ok((blocks, has_remote, migration))
}

fn load_initial(
    path: &Path,
    render_options: RenderOptions,
) -> Result<
    (
        Vec<cosmic_reader_layout::ContentBlock>,
        bool,
        String,
        Option<MigrationData>,
    ),
    String,
> {
    let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let migrate = Config::new_state(App::APP_ID, 1)
        .ok()
        .and_then(|config| read_position(&config, path))
        .is_some_and(|(_, legacy)| legacy);
    let (blocks, has_remote, migration) =
        parse_document_inner(path, &source, false, migrate, render_options)?;
    Ok((blocks, has_remote, source, migration))
}

/// Whether a command-line path names a Markdown file by its extension.
fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown")
        })
}

fn font_picker<'a>(
    target: FontTarget,
    picker: &'a FontPickerState,
    selected: &'static str,
    placeholder: String,
) -> Element<'a, Message> {
    FontPicker::new(&picker.options, placeholder, &picker.value, move |text| {
        Message::FontPicker(target, FontPickerAction::Query(text))
    })
    .query(picker.query.as_deref())
    .selected(selected)
    .on_select(move |label| Message::FontPicker(target, FontPickerAction::Select(label)))
    .on_open(Message::FontPicker(target, FontPickerAction::Open))
    .on_close(Message::FontPicker(target, FontPickerAction::Close))
    .focused(picker.focused)
    .view()
}

fn landing_item<'a>(title: String, body: String) -> Element<'a, Message> {
    widget::Column::new()
        .spacing(4)
        .push(widget::text::heading(title))
        .push(widget::text::body(body))
        .into()
}

fn landing_card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    widget::container(content)
        .padding(16)
        .width(Length::Fill)
        .class(cosmic::theme::Container::Card)
        .into()
}

impl App {
    fn contents_sidebar(&self) -> Option<Element<'_, Action<Message>>> {
        let condensed = self.core.is_condensed();
        let visible = if condensed {
            self.show_condensed_contents
        } else {
            self.show_contents
        };
        let reader = self.reader.as_ref().filter(|reader| {
            visible && self.image.is_none() && reader.headings().next().is_some()
        })?;
        let entries: Vec<_> = reader
            .headings()
            .map(|(_, level, title)| (usize::from(level), title))
            .collect();
        let items = nav_items_from_depths(
            &entries,
            &self.collapsed_contents,
            self.selected_contents,
            Message::SelectContents,
            Message::ToggleContentsBranch,
        );
        let tree = items
            .into_iter()
            .fold(NavTree::new().without_icon_placeholders(), NavTree::push);
        Some(
            widget::container(tree.view_with_spacing(0, 16.0).map(Action::App))
                .width(if condensed {
                    Length::Fill
                } else {
                    Length::Fixed(280.0)
                })
                .height(Length::Fill)
                .into(),
        )
    }
    /// Welcome page for when no document is open: what the app does and how to start.
    /// @feature: reading.landing_page
    fn landing_page(&self) -> Element<'_, Message> {
        let mut content = widget::Column::new()
            .spacing(24)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .push(
                widget::Column::new()
                    .spacing(8)
                    .align_x(Horizontal::Center)
                    .push(
                        widget::icon::icon(widget::icon::from_svg_bytes(include_bytes!(
                            "../resources/io.github.read_flow.CosmicMarkdownReader.svg"
                        )))
                        .size(96),
                    )
                    .push(widget::text::title1(fl!("app-title")))
                    .push(widget::text::body(fl!("landing-tagline")).align_x(Horizontal::Center)),
            );
        if let Some(error) = &self.error {
            content = content.push(landing_card(
                widget::Column::new()
                    .spacing(4)
                    .push(widget::text::heading(fl!("landing-open-error")))
                    .push(widget::text::body(error.clone())),
            ));
        }
        content = content.push(
            widget::Column::new()
                .spacing(8)
                .align_x(Horizontal::Center)
                .push(widget::button::suggested(fl!("open-markdown")).on_press(Message::Open))
                .push(widget::text::caption(fl!("landing-shortcut"))),
        );
        let mut start = widget::Column::new()
            .spacing(12)
            .width(Length::Fill)
            .push(widget::text::heading(fl!("landing-start-title")))
            .push(landing_card(
                widget::Column::new()
                    .spacing(8)
                    .push(widget::text::heading(fl!("landing-open-title")))
                    .push(widget::text::body(fl!("landing-open-body")))
                    .push(widget::text::monotext("cosmic-markdown-reader FILE.md")),
            ));
        let features = [
            (fl!("landing-read-title"), fl!("landing-read-body")),
            (fl!("landing-content-title"), fl!("landing-content-body")),
        ];
        for (title, body) in features {
            start = start.push(landing_card(landing_item(title, body)));
        }
        content = content.push(start);
        widget::scrollable(
            widget::container(
                widget::container(content)
                    .padding(32)
                    .width(Length::Fill)
                    .max_width(640),
            )
            .width(Length::Fill)
            .center_x(Length::Fill),
        )
        .height(Length::Fill)
        .into()
    }
    /// @feature: reading.markdown_text_style
    fn view_settings(&self) -> Element<'_, Message> {
        let Some(reader) = self.reader.as_ref() else {
            return widget::Space::new().into();
        };
        let mut section = widget::settings::section().title(fl!("display"));
        section = section.add(
            widget::settings::item::builder(fl!("paginated"))
                .toggler(!reader.scrolling, Message::SetPaginated),
        );
        if !reader.scrolling {
            section = section.add(widget::settings::item::builder(fl!("page-layout")).control(
                widget::dropdown(
                    vec![fl!("single"), fl!("automatic"), fl!("dual")],
                    Some(match reader.spread {
                        DualPageMode::Off => 0,
                        DualPageMode::Auto => 1,
                        DualPageMode::On => 2,
                    }),
                    |index| {
                        Message::Spread(match index {
                            0 => DualPageMode::Off,
                            2 => DualPageMode::On,
                            _ => DualPageMode::Auto,
                        })
                    },
                ),
            ));
        }
        section = section.add(
            widget::settings::item::builder(fl!("justify-paragraphs")).toggler(
                self.preferences.justify_paragraphs,
                Message::SetJustifyParagraphs,
            ),
        );
        section = section.add(
            widget::settings::item::builder(fl!("font")).control(font_picker(
                FontTarget::Text,
                &self.text_font_picker,
                self.preferences.font_family.label(),
                fl!("font"),
            )),
        );
        section = section.add(
            widget::settings::item::builder(fl!("monospace-font")).control(font_picker(
                FontTarget::Monospace,
                &self.monospace_font_picker,
                self.preferences
                    .monospace_font
                    .unwrap_or(fonts::SYSTEM_MONOSPACE),
                fl!("monospace-font"),
            )),
        );
        section = section.add(
            widget::settings::item::builder(format!(
                "{} ({}px)",
                fl!("text-size"),
                reader.font_size.round() as u32
            ))
            .control(
                widget::slider(
                    MIN_TEXT_SIZE..=MAX_TEXT_SIZE,
                    reader.font_size,
                    Message::TextSize,
                )
                .step(1.0_f32),
            ),
        );
        widget::settings::view_column(vec![section.into()]).into()
    }

    fn update_font_picker(
        &mut self,
        target: FontTarget,
        action: FontPickerAction,
    ) -> Task<Action<Message>> {
        let picker = match target {
            FontTarget::Text => &mut self.text_font_picker,
            FontTarget::Monospace => &mut self.monospace_font_picker,
        };
        let selection = match action {
            FontPickerAction::Open => {
                picker.focused = true;
                picker.query = None;
                return Task::none();
            }
            FontPickerAction::Close => {
                // Discard text typed but not picked: show the confirmed font.
                let label = match target {
                    FontTarget::Text => self.preferences.font_family.label(),
                    FontTarget::Monospace => self
                        .preferences
                        .monospace_font
                        .unwrap_or(fonts::SYSTEM_MONOSPACE),
                };
                picker.focused = false;
                picker.query = None;
                picker.value = label.to_string();
                return Task::none();
            }
            FontPickerAction::Query(text) => {
                picker.query = Some(text.clone());
                picker.value = text;
                return Task::none();
            }
            FontPickerAction::Select(label) => {
                picker.focused = false;
                picker.query = None;
                picker.value = label.to_string();
                picker
                    .options
                    .iter()
                    .copied()
                    .find(|option| *option == label)
            }
        };
        match (target, selection) {
            (_, None) => Task::none(),
            (FontTarget::Text, Some(label)) => {
                self.preferences.font_family = FontFamily::from_label(label);
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                let preferences = self.preferences;
                if let Some(r) = &mut self.reader {
                    apply_view_preferences(r, &preferences);
                }
                self.save_view_preferences();
                Task::none()
            }
            (FontTarget::Monospace, Some(label)) => {
                self.preferences.monospace_font =
                    (label != fonts::SYSTEM_MONOSPACE).then_some(label);
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                let preferences = self.preferences;
                if let Some(r) = &mut self.reader {
                    apply_view_preferences(r, &preferences);
                }
                self.save_view_preferences();
                Task::none()
            }
        }
    }

    fn save_position(&self) {
        if !self.position_can_save {
            return;
        }
        if let (Some(path), Some(reader), Ok(config)) =
            (&self.path, &self.reader, Config::new_state(Self::APP_ID, 1))
            && let Err(error) = write_position(
                &config,
                path,
                (
                    reader.anchor.block,
                    reader.anchor.cut.child,
                    reader.anchor.cut.char_offset,
                    self.scroll_y,
                    reader.scrolling,
                ),
            )
        {
            tracing::warn!("could not save reading position: {error}");
        }
    }
    fn save_view_preferences(&self) {
        if cfg!(test) {
            return;
        }
        if let Ok(config) = Config::new(Self::APP_ID, VIEW_PREFERENCES_VERSION)
            && let Err(error) = write_view_preferences(&config, &self.preferences)
        {
            tracing::warn!("could not save view preferences: {error}");
        }
    }
    fn open(&mut self, path: PathBuf, fragment: Option<String>) -> Task<Action<Message>> {
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        self.render_options = current_render_options();
        let render_options = self.render_options;
        Task::perform(
            async move {
                let path = path.canonicalize().unwrap_or(path);
                let load_path = path.clone();
                let result =
                    tokio::task::spawn_blocking(move || load_initial(&load_path, render_options))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r);
                (generation, path, fragment, result)
            },
            |(generation, path, fragment, result)| {
                Action::App(Message::Loaded(generation, path, fragment, result))
            },
        )
    }
}
/// @feature: reading.standalone_markdown
impl Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Message;
    const APP_ID: &'static str = "io.github.read_flow.CosmicMarkdownReader";
    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
    fn system_theme_mode_update(
        &mut self,
        _keys: &[&'static str],
        _mode: &cosmic::cosmic_theme::ThemeMode,
    ) -> Task<Action<Message>> {
        // libcosmic switches the active theme after this hook returns, so
        // check the theme in the next update rather than here.
        Task::done(Action::App(Message::SystemThemeChanged))
    }

    fn system_theme_update(
        &mut self,
        _keys: &[&'static str],
        _theme: &cosmic::cosmic_theme::Theme,
    ) -> Task<Action<Message>> {
        // Also fires for accent changes; see `system_theme_mode_update`.
        Task::done(Action::App(Message::SystemThemeChanged))
    }

    fn subscription(&self) -> Subscription<Message> {
        let paginated = self.reader.as_ref().is_some_and(|reader| !reader.scrolling);
        if !paginated {
            return event::listen_with(|event, status, _| {
                if matches!(
                    &event,
                    Event::Mouse(cosmic::iced::mouse::Event::WheelScrolled { .. })
                        | Event::Mouse(cosmic::iced::mouse::Event::ButtonPressed(
                            cosmic::iced::mouse::Button::Left
                        ))
                        | Event::Touch(cosmic::iced::touch::Event::FingerPressed { .. })
                        | Event::Touch(cosmic::iced::touch::Event::FingerMoved { .. })
                        | Event::Keyboard(KeyEvent::KeyPressed {
                            key: Key::Named(
                                Named::ArrowUp
                                    | Named::ArrowDown
                                    | Named::PageUp
                                    | Named::PageDown
                                    | Named::Home
                                    | Named::End
                            ),
                            ..
                        })
                        | Event::A11y(..)
                ) {
                    return Some(Message::ScrollInput);
                }
                if status == event::Status::Captured {
                    return None;
                }
                let Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. }) = event else {
                    return None;
                };
                if modifiers.control()
                    && matches!(&key, Key::Character(key) if key.eq_ignore_ascii_case("o"))
                {
                    return Some(Message::Open);
                }
                matches!(key, Key::Named(Named::Escape)).then_some(Message::CloseImage)
            });
        }
        event::listen_with(|event, status, _| {
            if status == event::Status::Captured {
                return None;
            }
            let Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. }) = event else {
                return None;
            };
            if modifiers.control()
                && matches!(&key, Key::Character(key) if key.eq_ignore_ascii_case("o"))
            {
                return Some(Message::Open);
            }
            match key {
                Key::Named(Named::ArrowLeft | Named::PageUp) => Some(Message::Reader(
                    ReaderMessage::Page(PageViewMessage::PreviousPage),
                )),
                Key::Named(Named::ArrowRight | Named::PageDown) => Some(Message::Reader(
                    ReaderMessage::Page(PageViewMessage::NextPage),
                )),
                Key::Named(Named::Escape) => Some(Message::CloseImage),
                _ => None,
            }
        })
    }
    fn init(core: Core, path: Self::Flags) -> (Self, Task<Action<Message>>) {
        let preferences = if cfg!(test) {
            ViewPreferences::default()
        } else {
            Config::new(Self::APP_ID, VIEW_PREFERENCES_VERSION)
                .map(|config| read_view_preferences(&config))
                .unwrap_or_default()
        };
        let mut app = Self {
            core,
            reader: None,
            path: None,
            error: None,
            show_contents: true,
            show_condensed_contents: false,
            collapsed_contents: HashSet::new(),
            selected_contents: None,
            key_binds: HashMap::from([(
                menu::KeyBind {
                    modifiers: vec![menu::key_bind::Modifier::Ctrl],
                    key: Key::Character("o".into()),
                },
                MenuAction::Open,
            )]),
            image: None,
            scroll_y: 0.0,
            load_generation: 0,
            scroll_epoch: 0,
            position_can_save: true,
            render_options: current_render_options(),
            preferences,
            text_font_picker: FontPickerState::default(),
            monospace_font_picker: FontPickerState::default(),
            context_page: ContextPage::About,
            about: About::default()
                .name(fl!("app-title"))
                .icon(widget::icon::from_svg_bytes(include_bytes!(
                    "../resources/io.github.read_flow.CosmicMarkdownReader.svg"
                )))
                .version(env!("CARGO_PKG_VERSION"))
                .links([(fl!("repository"), env!("CARGO_PKG_REPOSITORY"))])
                .license(env!("CARGO_PKG_LICENSE")),
        };
        let task = match path {
            Some(path) if is_markdown_path(&path) => app.open(path, None),
            Some(path) => {
                app.error = Some(fl!(
                    "landing-not-markdown",
                    name = path.display().to_string()
                ));
                Task::none()
            }
            None => Task::none(),
        };
        // Font enumeration shells out and can take seconds, so it runs off the UI thread.
        let installed_fonts = Task::perform(
            async {
                tokio::task::spawn_blocking(fonts::installed_fonts)
                    .await
                    .unwrap_or_default()
            },
            |installed| Action::App(Message::FontOptionsLoaded(installed)),
        );
        (app, Task::batch([task, installed_fonts]))
    }
    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let has_contents = self
            .reader
            .as_ref()
            .is_some_and(|reader| reader.headings().next().is_some());
        let mut view = Vec::new();
        if has_contents {
            view.push(menu::Item::Button(
                fl!("contents"),
                None,
                MenuAction::Contents,
            ));
        }
        if self.reader.is_some() {
            view.push(menu::Item::Button(
                fl!("view-settings"),
                None,
                MenuAction::ViewSettings,
            ));
        }
        view.push(menu::Item::Button(fl!("about"), None, MenuAction::About));
        let menus = menu::bar(vec![
            menu::Tree::with_children(
                Element::from(menu::root(fl!("menu-file"))),
                menu::items(
                    &self.key_binds,
                    vec![menu::Item::Button(fl!("open"), None, MenuAction::Open)],
                ),
            ),
            menu::Tree::with_children(
                Element::from(menu::root(fl!("menu-view"))),
                menu::items(&self.key_binds, view),
            ),
        ]);
        let mut controls = vec![menus.into()];
        if has_contents {
            let shown = if self.core.is_condensed() {
                self.show_condensed_contents
            } else {
                self.show_contents
            };
            let icon = if shown {
                "navbar-open-symbolic"
            } else {
                "navbar-closed-symbolic"
            };
            controls.insert(
                0,
                widget::button::icon(widget::icon::from_name(icon).size(16))
                    .tooltip(fl!("toggle-contents"))
                    .on_press(Message::ToggleContents)
                    .into(),
            );
        }
        controls
    }

    fn nav_bar(&self) -> Element<'_, Action<Message>> {
        self.contents_sidebar()
            .unwrap_or_else(|| widget::space().into())
    }
    fn context_drawer(&self) -> widget::ContextDrawer<'_, Message> {
        if !self.core.show_context() {
            return widget::context_drawer_disabled();
        }
        match self.context_page {
            ContextPage::About => widget::context_drawer(
                widget::about(&self.about, |url| Message::LaunchUrl(url.to_owned())),
                Message::ToggleContext(ContextPage::About),
            ),
            ContextPage::ViewSettings => widget::context_drawer(
                self.view_settings(),
                Message::ToggleContext(ContextPage::ViewSettings),
            )
            .title(fl!("view-settings")),
        }
    }
    fn header_center(&self) -> Vec<Element<'_, Message>> {
        vec![
            widget::text::heading(
                self.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or_else(|| fl!("app-title"), |s| s.to_string_lossy().into_owned()),
            )
            .into(),
        ]
    }
    fn header_end(&self) -> Vec<Element<'_, Message>> {
        self.reader.as_ref().map_or_else(Vec::new, |_| {
            vec![
                widget::button::icon(widget::icon::from_name("open-menu-symbolic").size(16))
                    .tooltip(fl!("view-settings"))
                    .on_press(Message::ToggleContext(ContextPage::ViewSettings))
                    .into(),
            ]
        })
    }
    fn view(&self) -> Element<'_, Message> {
        if let Some(image) = &self.image {
            let image: Element<'_, Message> = match image {
                BookImage::Raster { handle, .. } => widget::image(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::ScaleDown)
                    .into(),
                BookImage::Svg(handle) => widget::svg(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::ScaleDown)
                    .into(),
            };
            return widget::Column::new()
                .push(widget::button::standard(fl!("back")).on_press(Message::CloseImage))
                .push(image)
                .into();
        }
        if self.reader.is_none() {
            return self.landing_page();
        }
        let mut col = widget::Column::new()
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(error) = &self.error {
            col = col.push(widget::text::body(error));
        }
        if self.core.is_condensed()
            && self.show_condensed_contents
            && self
                .reader
                .as_ref()
                .is_some_and(|reader| reader.headings().next().is_some())
        {
            return widget::Space::new().into();
        }
        if let Some(reader) = &self.reader {
            col = col.push(reader.view().map(Message::Reader));
        }
        col.into()
    }

    fn update(&mut self, message: Message) -> Task<Action<Message>> {
        match message {
            Message::Open => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Markdown", &["md", "markdown"])
                            .pick_file()
                            .await
                            .map(|f| f.path().to_owned())
                    },
                    |p| Action::App(Message::Selected(p)),
                );
            }
            Message::Selected(Some(path)) if self.reader.is_some() => {
                match std::env::current_exe()
                    .and_then(|exe| std::process::Command::new(exe).arg(path).spawn())
                {
                    Ok(mut child) => {
                        std::thread::spawn(move || {
                            let _ = child.wait();
                        });
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            Message::Selected(Some(path)) => return self.open(path, None),
            Message::Selected(None) => {}
            Message::Loaded(generation, _, _, _) if generation != self.load_generation => {}
            Message::Loaded(
                generation,
                path,
                fragment,
                Ok((blocks, has_remote, source, migration)),
            ) => {
                tracing::info!(blocks = blocks.len(), "opened Markdown document");
                self.save_position();
                let mut reader = Reader::new(blocks);
                reader.copy_code_label = || fl!("copy-code");
                reader.open_image_label = || fl!("open-image");
                reader.open_link_label = || fl!("open-link");
                let preferences = self.preferences;
                apply_view_preferences(&mut reader, &preferences);
                self.collapsed_contents =
                    collapsed_branches(reader.headings().map(|(_, level, _)| usize::from(level)));
                self.selected_contents = None;
                self.show_condensed_contents = false;
                self.scroll_y = 0.0;
                self.position_can_save = true;
                let mut restore_anchor = None;
                if let Ok(config) = Config::new_state(Self::APP_ID, 1)
                    && let Some(((block, child, char_offset, y, saved_scrolling), legacy)) =
                        read_position(&config, &path)
                {
                    let saved = PageAnchor {
                        block,
                        cut: cosmic_reader_layout::pagination::BlockCut { child, char_offset },
                    };
                    let anchor = if legacy {
                        migration
                            .as_ref()
                            .and_then(|(old, old_images, new_images)| {
                                cosmic_markdown::migration::map_anchor(
                                    old,
                                    reader.blocks(),
                                    old_images,
                                    new_images,
                                    saved,
                                )
                            })
                    } else {
                        Some(saved)
                    };
                    let mut anchor_restored = false;
                    if let Some(anchor) = anchor {
                        reader.anchor = anchor;
                        if let Some(block) = reader.blocks().get(reader.anchor.block) {
                            reader.anchor.cut = cosmic_reader_layout::pagination::normalize_cut(
                                block,
                                reader.anchor.cut,
                            );
                        }
                        anchor_restored = true;
                    } else {
                        self.position_can_save = false;
                        tracing::warn!(
                            "could not migrate saved Markdown position; retaining the legacy record"
                        );
                    }
                    if reader.scrolling {
                        if saved_scrolling {
                            self.scroll_y = y;
                            if legacy {
                                tracing::warn!(
                                    "restoring legacy scroll offset approximately; old layout geometry is unavailable"
                                );
                            }
                        } else if anchor_restored {
                            restore_anchor = Some(reader.anchor);
                        }
                    }
                }
                let target = fragment
                    .as_deref()
                    .and_then(|fragment| reader.anchor_for_fragment(fragment));
                let scrolling = reader.scrolling;
                self.reader = Some(reader);
                self.path = Some(path.clone());
                self.error = None;
                let images = if has_remote {
                    let render_options = self.render_options;
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                parse_document(&path, &source, true, render_options)
                                    .map(|(blocks, _)| blocks)
                            })
                            .await
                            .map_err(|error| error.to_string())
                            .and_then(|result| result)
                        },
                        move |result| Action::App(Message::ImagesLoaded(generation, result)),
                    )
                } else {
                    Task::none()
                };
                if let Some(anchor) = target {
                    return Task::batch([
                        images,
                        Task::done(Action::App(Message::SelectHeading(anchor))),
                    ]);
                }
                if let Some(anchor) = restore_anchor {
                    return Task::batch([
                        images,
                        Task::done(Action::App(Message::RestoreScroll {
                            generation: self.load_generation,
                            epoch: self.scroll_epoch,
                            anchor,
                        })),
                    ]);
                }
                if scrolling && self.scroll_y > 0.0 {
                    return Task::batch([
                        images,
                        cosmic::iced::widget::scrollable::scroll_to(
                            widget::Id::new("markdown-content"),
                            cosmic::iced::widget::scrollable::AbsoluteOffset {
                                x: 0.0,
                                y: self.scroll_y,
                            }
                            .into(),
                        ),
                    ]);
                }
                return images;
            }
            Message::Loaded(_, _, _, Err(error)) => self.error = Some(error),
            Message::ImagesLoaded(generation, _) if generation != self.load_generation => {}
            Message::ImagesLoaded(_, Ok(blocks)) => {
                if let Some(reader) = &mut self.reader {
                    let anchor = if reader.scrolling {
                        reader.anchor_at_offset(self.scroll_y)
                    } else {
                        reader.anchor
                    };
                    reader.replace_blocks(blocks);
                    reader.anchor = anchor;
                    let scrolling = reader.scrolling;
                    if scrolling {
                        return Task::done(Action::App(Message::RestoreScroll {
                            generation: self.load_generation,
                            epoch: self.scroll_epoch,
                            anchor,
                        }));
                    }
                }
            }
            Message::ImagesLoaded(_, Err(error)) => {
                tracing::warn!("could not load remote images: {error}")
            }
            Message::SystemThemeChanged => {
                // Diagrams are baked into the blocks, so reload under the new
                // scheme. `Loaded` saves the current position and restores it.
                if let Some(path) = self
                    .path
                    .clone()
                    .filter(|_| current_render_options() != self.render_options)
                {
                    return self.open(path, None);
                }
            }
            Message::SetPaginated(paginated) => {
                let scrolling = !paginated;
                let preference_changed = self.preferences.scrolling != scrolling;
                let reader_changed = self
                    .reader
                    .as_ref()
                    .is_some_and(|reader| reader.scrolling != scrolling);
                if !preference_changed && !reader_changed {
                    return Task::none();
                }
                self.preferences.scrolling = scrolling;
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                if let Some(r) = &mut self.reader {
                    if r.scrolling {
                        r.anchor = r.anchor_at_offset(self.scroll_y);
                    }
                    r.scrolling = scrolling;
                    if r.scrolling {
                        let anchor = r.anchor;
                        self.save_position();
                        self.save_view_preferences();
                        return Task::done(Action::App(Message::RestoreScroll {
                            generation: self.load_generation,
                            epoch: self.scroll_epoch,
                            anchor,
                        }));
                    }
                }
                self.save_position();
                self.save_view_preferences();
            }
            Message::ToggleContents => {
                if self.core.is_condensed() {
                    self.show_condensed_contents = !self.show_condensed_contents;
                } else {
                    self.show_contents = !self.show_contents;
                }
            }
            Message::ToggleContentsBranch(index) => {
                if !self.collapsed_contents.remove(&index) {
                    self.collapsed_contents.insert(index);
                }
            }
            Message::ToggleContext(page) => {
                self.show_condensed_contents = false;
                if self.context_page == page {
                    self.set_show_context(!self.core.show_context());
                } else {
                    self.context_page = page;
                    self.set_show_context(true);
                }
            }
            Message::LaunchUrl(url) => {
                if let Err(error) = open::that_detached(url) {
                    self.error = Some(error.to_string());
                }
            }
            Message::Spread(spread) => {
                self.preferences.spread = spread;
                if let Some(r) = &mut self.reader {
                    r.spread = spread;
                }
                self.save_view_preferences();
            }
            Message::CloseImage => self.image = None,
            Message::RestoreScroll {
                generation,
                epoch,
                anchor,
            } => {
                if generation != self.load_generation || epoch != self.scroll_epoch {
                    return Task::none();
                }
                if let Some(reader) = &self.reader {
                    if !reader.scrolling {
                        return Task::none();
                    }
                    self.scroll_y = reader.scroll_offset_for_anchor(anchor);
                    self.save_position();
                    return cosmic::iced::widget::scrollable::scroll_to(
                        widget::Id::new("markdown-content"),
                        cosmic::iced::widget::scrollable::AbsoluteOffset {
                            x: 0.0,
                            y: self.scroll_y,
                        }
                        .into(),
                    );
                }
            }
            Message::SelectContents(index) => {
                let anchor = self.reader.as_ref().and_then(|reader| {
                    reader
                        .heading_anchors()
                        .nth(index)
                        .map(|(anchor, _, _)| anchor)
                });
                if let Some(anchor) = anchor {
                    self.selected_contents = Some(index);
                    self.show_condensed_contents = false;
                    return self.update(Message::SelectHeading(anchor));
                }
            }
            Message::SelectHeading(anchor) => {
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                self.selected_contents = self.reader.as_ref().and_then(|reader| {
                    reader
                        .heading_anchors()
                        .position(|(target, _, _)| target == anchor)
                });
                if let Some(r) = &mut self.reader {
                    let y = r.select_anchor(anchor);
                    let scrolling = r.scrolling;
                    self.scroll_y = y;
                    self.save_position();
                    if scrolling {
                        return cosmic::iced::widget::scrollable::scroll_to(
                            widget::Id::new("markdown-content"),
                            cosmic::iced::widget::scrollable::AbsoluteOffset { x: 0.0, y }.into(),
                        );
                    }
                }
            }
            Message::TextSize(size) => {
                let size = clamp_text_size(size);
                self.preferences.font_size = size;
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                if let Some(r) = &mut self.reader {
                    r.font_size = size;
                }
                self.save_view_preferences();
            }
            Message::SetJustifyParagraphs(enabled) => {
                self.preferences.justify_paragraphs = enabled;
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                let preferences = self.preferences;
                if let Some(r) = &mut self.reader {
                    apply_view_preferences(r, &preferences);
                }
                self.save_view_preferences();
            }
            Message::FontOptionsLoaded(installed) => {
                self.text_font_picker.options = fonts::family_labels(&installed);
                self.monospace_font_picker.options = fonts::monospace_labels(&installed);
                self.text_font_picker.value = self.preferences.font_family.label().to_string();
                self.monospace_font_picker.value = self
                    .preferences
                    .monospace_font
                    .unwrap_or(fonts::SYSTEM_MONOSPACE)
                    .to_string();
            }
            Message::FontPicker(target, action) => return self.update_font_picker(target, action),
            Message::ScrollInput => self.scroll_epoch = self.scroll_epoch.wrapping_add(1),
            Message::Reader(ReaderMessage::Scrolled(y)) => {
                self.scroll_y = y;
                self.save_position();
            }
            Message::Reader(ReaderMessage::Page(PageViewMessage::PreviousPage)) => {
                if let Some(r) = &mut self.reader {
                    r.turn_page(false);
                }
                self.save_position();
            }
            Message::Reader(ReaderMessage::Page(PageViewMessage::NextPage)) => {
                if let Some(r) = &mut self.reader {
                    r.turn_page(true);
                }
                self.save_position();
            }
            Message::Reader(ReaderMessage::Page(PageViewMessage::Block(
                RenderMessage::FollowLink(href),
            ))) => {
                if let Some(fragment) = href.strip_prefix('#') {
                    let fragment =
                        percent_encoding::percent_decode_str(fragment).decode_utf8_lossy();
                    if let Some(r) = &self.reader
                        && let Some(anchor) = r.anchor_for_fragment(&fragment)
                    {
                        return Task::done(Action::App(Message::SelectHeading(anchor)));
                    }
                } else if let Ok(url) = url::Url::parse(&href) {
                    if matches!(url.scheme(), "http" | "https" | "mailto") {
                        if let Err(error) = open::that_detached(href) {
                            self.error = Some(error.to_string());
                        }
                    } else if url.scheme() == "file" {
                        let fragment = url.fragment().map(|value| {
                            percent_encoding::percent_decode_str(value)
                                .decode_utf8_lossy()
                                .into_owned()
                        });
                        if let Ok(path) = url.to_file_path() {
                            return self.open(path, fragment);
                        }
                    }
                } else if let Some(path) = &self.path
                    && let Ok(base) = url::Url::from_file_path(path)
                    && let Ok(url) = base.join(&href)
                {
                    let fragment = url.fragment().map(|value| {
                        percent_encoding::percent_decode_str(value)
                            .decode_utf8_lossy()
                            .into_owned()
                    });
                    if let Ok(path) = url.to_file_path() {
                        return self.open(path, fragment);
                    }
                }
            }
            Message::Reader(ReaderMessage::Page(PageViewMessage::Block(
                RenderMessage::CopyCodeBlock(text),
            ))) => return cosmic::iced::clipboard::write(text),
            Message::Reader(ReaderMessage::Page(PageViewMessage::Block(
                RenderMessage::OpenImageViewer(image),
            ))) => self.image = Some(image),
        }
        Task::none()
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    i18n::init();
    let mut paths = std::env::args_os().skip(1).map(PathBuf::from);
    let path = paths.next();
    for path in paths {
        let mut child = std::process::Command::new(std::env::current_exe()?)
            .arg(path)
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    cosmic::app::run::<App>(cosmic::app::Settings::default(), path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    static GOLDEN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn context_pages_toggle_and_switch_without_closing() {
        let (mut app, _) = App::init(Core::default(), None);
        let _ = app.update(Message::ToggleContext(ContextPage::ViewSettings));
        assert!(app.core.show_context());
        assert_eq!(app.context_page, ContextPage::ViewSettings);
        let _ = app.update(Message::ToggleContext(ContextPage::About));
        assert!(app.core.show_context());
        assert_eq!(app.context_page, ContextPage::About);
        let _ = app.update(Message::ToggleContext(ContextPage::About));
        assert!(!app.core.show_context());
    }

    #[test]
    fn view_settings_update_the_reader() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(blocks));
        let _ = app.update(Message::TextSize(20.0));
        let _ = app.update(Message::Spread(DualPageMode::On));
        let _ = app.update(Message::SetPaginated(true));
        let _ = app.update(Message::SetPaginated(true));
        let reader = app.reader.as_ref().unwrap();
        assert_eq!(reader.font_size, 20.0);
        assert_eq!(reader.spread, DualPageMode::On);
        assert!(!reader.scrolling);
        let _ = app.update(Message::SetPaginated(false));
        let _ = app.update(Message::SetPaginated(false));
        assert!(app.reader.as_ref().unwrap().scrolling);
    }

    #[test]
    fn text_style_settings_update_the_reader() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(blocks));
        let _ = app.update(Message::SetJustifyParagraphs(true));
        let _ = app.update(Message::FontOptionsLoaded(vec!["Fira Sans"]));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Open,
        ));
        assert!(app.text_font_picker.query.is_none());
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Query("Fi".into()),
        ));
        assert_eq!(app.text_font_picker.value, "Fi");
        assert_eq!(app.text_font_picker.query.as_deref(), Some("Fi"));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Select("Fira Sans".into()),
        ));
        let reader = app.reader.as_ref().unwrap();
        assert!(reader.justify_paragraphs);
        assert_eq!(reader.family, cosmic::iced::font::Family::Name("Fira Sans"));
        assert!(!app.text_font_picker.focused);
        assert!(app.text_font_picker.query.is_none());
        assert_eq!(app.text_font_picker.value, "Fira Sans");
    }

    #[test]
    fn closing_the_picker_restores_the_confirmed_font() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(blocks));
        let _ = app.update(Message::FontOptionsLoaded(vec!["Fira Sans"]));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Open,
        ));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Query("Fi".into()),
        ));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Close,
        ));
        assert!(app.text_font_picker.query.is_none());
        assert!(!app.text_font_picker.focused);
        assert_eq!(app.text_font_picker.value, "Sans Serif");
    }

    #[test]
    fn monospace_picker_sets_and_resets_the_monospace_font() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(blocks));
        let _ = app.update(Message::FontOptionsLoaded(vec!["Fira Mono"]));
        let _ = app.update(Message::FontPicker(
            FontTarget::Monospace,
            FontPickerAction::Select("Fira Mono".into()),
        ));
        assert_eq!(app.preferences.monospace_font, Some("Fira Mono"));
        assert_eq!(app.reader.as_ref().unwrap().monospace, Some("Fira Mono"));
        let _ = app.update(Message::FontPicker(
            FontTarget::Monospace,
            FontPickerAction::Select(fonts::SYSTEM_MONOSPACE.into()),
        ));
        assert_eq!(app.preferences.monospace_font, None);
        assert_eq!(app.reader.as_ref().unwrap().monospace, None);
    }

    #[test]
    fn view_settings_update_the_preferences() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(blocks));
        let _ = app.update(Message::TextSize(24.0));
        let _ = app.update(Message::Spread(DualPageMode::On));
        let _ = app.update(Message::SetPaginated(false));
        let _ = app.update(Message::SetJustifyParagraphs(true));
        let _ = app.update(Message::FontOptionsLoaded(vec!["Fira Sans", "Fira Mono"]));
        let _ = app.update(Message::FontPicker(
            FontTarget::Text,
            FontPickerAction::Select("Serif".into()),
        ));
        let _ = app.update(Message::FontPicker(
            FontTarget::Monospace,
            FontPickerAction::Select("Fira Mono".into()),
        ));
        assert_eq!(
            app.preferences,
            ViewPreferences {
                scrolling: true,
                spread: DualPageMode::On,
                justify_paragraphs: true,
                font_family: FontFamily::Serif,
                monospace_font: Some("Fira Mono"),
                font_size: 24.0,
            }
        );
        let reader = app.reader.as_ref().unwrap();
        assert!(reader.scrolling);
        assert_eq!(reader.spread, DualPageMode::On);
        assert!(reader.justify_paragraphs);
        assert_eq!(reader.family, cosmic::iced::font::Family::Serif);
        assert_eq!(reader.monospace, Some("Fira Mono"));
        assert_eq!(reader.font_size, 24.0);
    }

    #[test]
    fn view_preferences_round_trip_through_config() {
        let dir = tempfile::tempdir().unwrap();
        let config =
            Config::with_custom_path(App::APP_ID, VIEW_PREFERENCES_VERSION, dir.path().into())
                .unwrap();
        let preferences = ViewPreferences {
            scrolling: false,
            spread: DualPageMode::On,
            justify_paragraphs: true,
            font_family: FontFamily::Named("Fira Sans"),
            monospace_font: Some("Fira Mono"),
            font_size: 21.0,
        };
        write_view_preferences(&config, &preferences).unwrap();
        assert_eq!(read_view_preferences(&config), preferences);
    }

    #[test]
    fn missing_view_preferences_use_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config =
            Config::with_custom_path(App::APP_ID, VIEW_PREFERENCES_VERSION, dir.path().into())
                .unwrap();
        assert_eq!(read_view_preferences(&config), ViewPreferences::default());
    }

    #[rstest]
    #[case(5.0, 10.0)]
    #[case(16.0, 16.0)]
    #[case(50.0, 32.0)]
    #[case(f32::NAN, 16.0)]
    fn text_size_is_clamped(#[case] size: f32, #[case] expected: f32) {
        assert_eq!(clamp_text_size(size), expected);
    }

    #[rstest]
    #[case(DualPageMode::Off, "off")]
    #[case(DualPageMode::Auto, "auto")]
    #[case(DualPageMode::On, "on")]
    fn spread_keys_round_trip(#[case] spread: DualPageMode, #[case] key: &str) {
        assert_eq!(spread_key(spread), key);
        assert_eq!(spread_from_key(key), Some(spread));
    }

    #[test]
    fn view_preferences_apply_to_a_reader() {
        let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
        let mut reader = Reader::new(blocks);
        let preferences = ViewPreferences {
            scrolling: false,
            spread: DualPageMode::Off,
            justify_paragraphs: true,
            font_family: FontFamily::Serif,
            monospace_font: Some("Fira Mono"),
            font_size: 22.0,
        };
        apply_view_preferences(&mut reader, &preferences);
        assert!(!reader.scrolling);
        assert_eq!(reader.spread, DualPageMode::Off);
        assert!(reader.justify_paragraphs);
        assert_eq!(reader.family, cosmic::iced::font::Family::Serif);
        assert_eq!(reader.monospace, Some("Fira Mono"));
        assert_eq!(reader.font_size, 22.0);
    }

    #[test]
    fn loaded_document_uses_view_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("document.md");
        let source = "# Title\n\nBody";
        let blocks = cosmic_markdown::parse(source, &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        app.preferences = ViewPreferences {
            scrolling: false,
            spread: DualPageMode::On,
            justify_paragraphs: true,
            font_family: FontFamily::Serif,
            monospace_font: Some("Fira Mono"),
            font_size: 24.0,
        };
        let _ = app.update(Message::Loaded(
            app.load_generation,
            path,
            None,
            Ok((blocks, false, source.to_string(), None)),
        ));
        let reader = app.reader.as_ref().unwrap();
        assert!(!reader.scrolling);
        assert_eq!(reader.spread, DualPageMode::On);
        assert!(reader.justify_paragraphs);
        assert_eq!(reader.family, cosmic::iced::font::Family::Serif);
        assert_eq!(reader.monospace, Some("Fira Mono"));
        assert_eq!(reader.font_size, 24.0);
    }

    #[test]
    fn switching_to_scroll_does_not_clear_a_page_cut() {
        let blocks =
            cosmic_markdown::parse(&"A long paragraph. ".repeat(100), &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        let mut reader = Reader::new(blocks);
        reader.scrolling = false;
        reader.anchor.cut.char_offset = 100;
        let saved = reader.anchor;
        app.reader = Some(reader);
        let _ = app.update(Message::SetPaginated(false));
        let _ = app.update(Message::RestoreScroll {
            generation: app.load_generation,
            epoch: app.scroll_epoch,
            anchor: saved,
        });
        assert_eq!(app.reader.as_ref().unwrap().anchor, saved);
    }

    #[test]
    fn stale_scroll_restoration_does_not_override_a_new_document_or_navigation() {
        let (mut app, _) = App::init(Core::default(), None);
        app.reader = Some(Reader::new(
            cosmic_markdown::parse("# Title\n\nBody", &mut |_| None).unwrap(),
        ));
        app.load_generation = 3;
        app.scroll_epoch = 8;
        app.scroll_y = 150.0;
        let anchor = PageAnchor::default();
        let _ = app.update(Message::Reader(ReaderMessage::Scrolled(150.0)));
        assert_eq!(app.scroll_epoch, 8);
        let _ = app.update(Message::RestoreScroll {
            generation: 2,
            epoch: 8,
            anchor,
        });
        assert_eq!(app.scroll_y, 150.0);
        let _ = app.update(Message::RestoreScroll {
            generation: 3,
            epoch: 7,
            anchor,
        });
        assert_eq!(app.scroll_y, 150.0);
        let epoch = app.scroll_epoch;
        // A geometry-induced clamp is not user input and must not cancel restoration.
        let _ = app.update(Message::Reader(ReaderMessage::Scrolled(125.0)));
        assert_eq!(app.scroll_epoch, epoch);
        let _ = app.update(Message::ScrollInput);
        let _ = app.update(Message::Reader(ReaderMessage::Scrolled(175.0)));
        let _ = app.update(Message::RestoreScroll {
            generation: 3,
            epoch,
            anchor,
        });
        assert_eq!(app.scroll_y, 175.0);
    }

    #[test]
    fn contents_tree_collapses_only_headings_with_children() {
        assert_eq!(
            collapsed_branches([1, 3, 4, 1, 2, 1].into_iter()),
            HashSet::from([0, 1, 3])
        );
    }

    #[test]
    fn selecting_contents_uses_heading_order_not_block_index() {
        let blocks =
            cosmic_markdown::parse("# First\n\nA paragraph.\n\n## Second", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        let mut reader = Reader::new(blocks);
        reader.scrolling = false;
        app.reader = Some(reader);
        let _ = app.update(Message::SelectContents(1));
        assert_eq!(app.reader.as_ref().unwrap().anchor.block, 2);
        assert_eq!(app.selected_contents, Some(1));
    }

    #[test]
    fn selecting_nested_headings_keeps_their_distinct_targets() {
        let blocks =
            cosmic_markdown::parse("> ## First\n>\n> body\n>\n> ## Second", &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        let mut reader = Reader::new(blocks);
        reader.scrolling = false;
        let expected = reader.anchor_for_fragment("second").unwrap();
        app.reader = Some(reader);
        let _ = app.update(Message::SelectContents(1));
        assert_eq!(app.reader.as_ref().unwrap().anchor, expected);
        assert_eq!(app.selected_contents, Some(1));
    }

    #[test]
    fn contents_branches_toggle_without_changing_the_selected_heading() {
        let (mut app, _) = App::init(Core::default(), None);
        app.collapsed_contents.insert(1);
        app.selected_contents = Some(2);
        let _ = app.update(Message::ToggleContentsBranch(1));
        assert!(!app.collapsed_contents.contains(&1));
        assert_eq!(app.selected_contents, Some(2));
        let _ = app.update(Message::ToggleContentsBranch(1));
        assert!(app.collapsed_contents.contains(&1));
    }

    #[test]
    fn sidebar_requires_headings_and_can_be_hidden() {
        let (mut app, _) = App::init(Core::default(), None);
        let blocks = cosmic_markdown::parse("A paragraph.", &mut |_| None).unwrap();
        app.reader = Some(Reader::new(blocks));
        assert!(app.contents_sidebar().is_none());
        let blocks = cosmic_markdown::parse("# Heading", &mut |_| None).unwrap();
        app.reader = Some(Reader::new(blocks));
        assert!(app.contents_sidebar().is_some());
        let _ = app.update(Message::ToggleContents);
        assert!(app.contents_sidebar().is_none());
    }

    #[test]
    fn loads_local_image_relative_to_document() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(
            dir.path().join("image.svg"),
            b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'></svg>",
        )
        .unwrap();
        let document = dir.path().join("docs/test.md");
        std::fs::write(&document, "![picture](../image.svg)").unwrap();
        let (blocks, _, _, _) = load_initial(&document, RenderOptions::default()).unwrap();
        assert!(blocks.iter().any(
            |b| matches!(b, cosmic_reader_layout::ContentBlock::Svg { content, .. } if content.contains("<svg"))
        ));
    }

    #[test]
    fn reading_positions_are_saved_per_document() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::with_custom_path(App::APP_ID, 1, dir.path().into()).unwrap();
        let first = Path::new("first.md");
        let second = Path::new("second.md");
        write_position(&config, first, (3, 2, 7, 42.0, false)).unwrap();
        write_position(&config, second, (5, 0, 0, 18.0, true)).unwrap();
        assert_eq!(
            read_position(&config, first),
            Some(((3, 2, 7, 42.0, false), false))
        );
        assert_eq!(
            read_position(&config, second),
            Some(((5, 0, 0, 18.0, true), false))
        );
    }

    #[test]
    #[ignore = "legacy split-block positions require provenance-based migration"]
    fn restores_legacy_position_after_inline_image() {
        // The legacy parser emitted three blocks: "before", the image, and
        // "after". A saved cut two characters into the last block therefore
        // has to move into the merged paragraph after the image.
        let blocks = cosmic_markdown::parse("before ![image](image.png) after", &mut |_| {
            Some((vec![1], "image/png".into()))
        })
        .unwrap();
        let saved = (2_usize, 0_usize, 2_usize, 0.0_f32, false);
        let mut reader = Reader::new(blocks);
        reader.anchor.block = saved.0.min(reader.blocks().len().saturating_sub(1));
        reader.anchor.cut.child = saved.1;
        reader.anchor.cut.char_offset = saved.2;
        reader.anchor.cut = cosmic_reader_layout::pagination::normalize_cut(
            &reader.blocks()[reader.anchor.block],
            reader.anchor.cut,
        );
        assert_eq!(
            reader.anchor,
            PageAnchor {
                block: 0,
                cut: cosmic_reader_layout::pagination::BlockCut {
                    child: 0,
                    char_offset: 11
                },
            }
        );
    }

    const HIGHLIGHTED_CODE: &str = include_str!("../fixtures/highlighted-code.md");

    // COSMIC widgets consult the global theme as well as the renderer theme.
    struct ThemedApp {
        wrapper: cosmic::app::cosmic::Cosmic<App>,
        original: cosmic::Theme,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl ThemedApp {
        fn new() -> Self {
            let lock = GOLDEN_LOCK.lock().unwrap();
            let original = cosmic::theme::active();
            let (app, _) = App::init(Core::default(), None);
            Self {
                wrapper: cosmic::app::cosmic::Cosmic::new(app),
                original,
                _lock: lock,
            }
        }

        fn set_theme(&mut self, theme: cosmic::Theme) {
            let _ = self
                .wrapper
                .update(Action::Cosmic(cosmic::app::Action::AppThemeChange(theme)));
        }
    }

    impl Drop for ThemedApp {
        fn drop(&mut self) {
            self.set_theme(self.original.clone());
        }
    }

    #[test]
    fn highlighted_code_light_and_dark_layout_goldens() {
        use cosmic_reader_layout::ContentBlock;
        use cosmic_reader_layout::pagination::char_offset_to_byte;

        let mut app = ThemedApp::new();
        cosmic_golden::init();
        for (scheme, theme) in [
            ("light", cosmic::Theme::light()),
            ("dark", cosmic::Theme::dark()),
        ] {
            app.set_theme(theme.clone());
            let (blocks, _) = parse_document(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/highlighted-code.md"),
                HIGHLIGHTED_CODE,
                false,
                current_render_options(),
            )
            .unwrap();
            let mut reader = Reader::new(blocks);
            let mut golden = cosmic_golden::HeadlessRenderer::with_theme(theme);
            let scroll = golden.render(reader.view(), 390, 320);
            cosmic_golden::assert_snapshot_rgba!(
                &format!("highlighted_code_{scheme}_scroll"),
                scroll,
                390,
                320
            );

            reader.scrolling = false;
            reader.spread = DualPageMode::Off;
            let first = golden.render(reader.view(), 390, 135);
            reader.turn_page(true);
            assert_eq!(reader.anchor.block, 0);
            let ContentBlock::Preformatted { text, spans, .. } = &reader.blocks()[0] else {
                panic!("expected the Rust fence");
            };
            let offset = char_offset_to_byte(text, reader.anchor.cut.char_offset);
            let string_start = text.find('"').unwrap();
            let string_end = text.rfind('"').unwrap();
            assert!(
                (string_start + 1..string_end).contains(&offset),
                "page cut must be inside the string: {offset}"
            );
            let color = spans
                .iter()
                .find(|span| span.text.contains("second line"))
                .unwrap()
                .color
                .unwrap();
            let second = golden.render(reader.view(), 390, 135);
            for (page, rgba) in [("first", first), ("continued", second)] {
                assert!(
                    rgba.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|pixel| pixel[..3] == color),
                    "missing string color in {scheme} {page} page"
                );
                cosmic_golden::assert_snapshot_rgba!(
                    &format!("highlighted_code_{scheme}_{page}"),
                    rgba,
                    390,
                    135
                );
            }
        }
    }

    #[test]
    fn scrolling_content_is_centered_in_a_wide_window() {
        let mut app = ThemedApp::new();
        let theme = cosmic::Theme::light();
        app.set_theme(theme.clone());
        cosmic_golden::init();
        let source = "lorem ipsum dolor sit amet ".repeat(60);
        let blocks = cosmic_markdown::parse(&source, &mut |_| None).unwrap();
        let reader = Reader::new(blocks);
        let mut golden = cosmic_golden::HeadlessRenderer::with_theme(theme);
        let width = 1200;
        let rgba = golden.render(reader.view(), width, 500);
        let background = rgba[..3].to_vec();
        let columns: Vec<usize> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[..3] != background[..])
            .map(|(index, _)| index % width as usize)
            .collect();
        let left = *columns.iter().min().expect("rendered text");
        let right = width as usize - 1 - *columns.iter().max().expect("rendered text");
        assert!(
            left.abs_diff(right) < 120,
            "left margin {left}px and right margin {right}px differ"
        );
    }

    #[test]
    fn command_line_paths_must_be_markdown_files() {
        assert!(is_markdown_path(Path::new("notes.md")));
        assert!(is_markdown_path(Path::new("/docs/Guide.MARKDOWN")));
        assert!(!is_markdown_path(Path::new("notes.txt")));
        assert!(!is_markdown_path(Path::new("README")));
    }

    #[test]
    fn non_markdown_command_line_path_shows_the_landing_page_with_a_reason() {
        let (app, _) = App::init(Core::default(), Some(PathBuf::from("photo.png")));
        assert!(app.reader.is_none());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|error| error.contains("photo.png"))
        );
    }

    #[test]
    fn landing_page_is_centered_and_shows_open_errors() {
        let mut themed = ThemedApp::new();
        let theme = cosmic::Theme::light();
        themed.set_theme(theme.clone());
        cosmic_golden::init();
        let (mut app, _) = App::init(Core::default(), None);
        app.error = Some("No such file or directory (os error 2)".into());
        let mut golden = cosmic_golden::HeadlessRenderer::with_theme(theme);
        let width = 1200;
        // Tall enough that the page does not scroll, so no scrollbar sits at the edge.
        let rgba = golden.render(app.view(), width, 2000);
        let background = rgba[..3].to_vec();
        let columns: Vec<usize> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[..3] != background[..])
            .map(|(index, _)| index % width as usize)
            .collect();
        let left = *columns.iter().min().expect("rendered landing page");
        let right = width as usize - 1 - *columns.iter().max().expect("rendered landing page");
        assert!(
            left.abs_diff(right) < 40,
            "left margin {left}px and right margin {right}px differ"
        );
    }

    #[test]
    fn theme_change_reloads_highlighted_code_at_the_open_reading_position() {
        use std::future::poll_fn;
        use std::sync::Arc;

        use cosmic::cosmic_theme::ThemeMode;
        use cosmic::iced::runtime::Action as RuntimeAction;
        use cosmic::iced::runtime::task::into_stream;
        use cosmic_reader_layout::ContentBlock;
        use cosmic_reader_layout::pagination::BlockCut;

        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut harness = ThemedApp::new();
        let light = cosmic::Theme::system(Arc::new(cosmic::Theme::light().cosmic().clone()));
        let dark = cosmic::Theme::system(Arc::new(cosmic::Theme::dark().cosmic().clone()));
        // libcosmic only announces a theme change when the mode differs from the
        // current system theme, so flip from whatever the host reports and start
        // from the palette that change moves away from.
        let target_dark = !harness.wrapper.app.core().system_is_dark();
        let start = if target_dark {
            light.clone()
        } else {
            dark.clone()
        };
        let target = if target_dark { dark } else { light };
        let keyword = |reader: &Reader| {
            let ContentBlock::Preformatted { spans, .. } = &reader.blocks()[0] else {
                panic!("expected the Rust fence");
            };
            spans
                .iter()
                .find(|span| span.text == "let")
                .unwrap()
                .color
                .unwrap()
        };

        for scrolling in [true, false] {
            harness.set_theme(start.clone());
            let document = dir
                .path()
                .canonicalize()
                .unwrap()
                .join(format!("{scrolling}.md"));
            std::fs::write(&document, HIGHLIGHTED_CODE).unwrap();
            let config = Config::new_state(App::APP_ID, 1).unwrap();
            let state_file = config
                .user_path()
                .unwrap()
                .join(current_position_key(&document));
            let (app, _) = App::init(Core::default(), None);
            harness.wrapper.app = app;

            let opening = harness.wrapper.app.open(document.clone(), None);
            let next_action = |task| async move {
                let mut stream = into_stream(task).expect("expected action");
                poll_fn(|cx| stream.as_mut().poll_next(cx)).await.unwrap()
            };
            // On Linux, libcosmic batches window commands with the theme-change
            // notification. Take the first app message rather than the first task
            // action, which may be a widget command.
            let next_app_action = |task| async move {
                let mut stream = into_stream(task).expect("expected action");
                loop {
                    if let RuntimeAction::Output(action) =
                        poll_fn(|cx| stream.as_mut().poll_next(cx)).await.unwrap()
                    {
                        break action;
                    }
                }
            };
            let RuntimeAction::Output(loaded @ Action::App(Message::Loaded(..))) =
                runtime.block_on(next_action(opening))
            else {
                panic!("expected the initial document load");
            };
            let _ = harness.wrapper.update(loaded);

            let app = &mut harness.wrapper.app;
            app.preferences.scrolling = scrolling;
            let reader = app.reader.as_mut().unwrap();
            reader.scrolling = scrolling;
            let position = PageAnchor {
                block: 0,
                cut: BlockCut {
                    child: 0,
                    char_offset: 24,
                },
            };
            reader.anchor = position;
            app.scroll_y = if scrolling { 45.0 } else { 0.0 };
            let old_color = keyword(reader);
            let scroll_y = app.scroll_y;

            let mode = ThemeMode {
                is_dark: target_dark,
                auto_switch: false,
            };
            let changed =
                harness
                    .wrapper
                    .update(Action::Cosmic(cosmic::app::Action::SystemThemeModeChange(
                        vec![],
                        mode,
                    )));
            // libcosmic resolves system palettes from cosmic-config, whose
            // light/dark entries may be absent in a clean environment. Apply the
            // target palette directly so this test covers the app's reload
            // behaviour rather than the host desktop theme configuration.
            harness.set_theme(target.clone());
            assert_eq!(cosmic::theme::is_dark(), target_dark);
            let changed = runtime.block_on(next_app_action(changed));
            let Action::App(Message::SystemThemeChanged) = changed else {
                panic!("expected an app notification after the COSMIC theme change");
            };

            let reload = harness.wrapper.update(changed);
            let RuntimeAction::Output(loaded @ Action::App(Message::Loaded(..))) =
                runtime.block_on(next_action(reload))
            else {
                panic!("expected the document reload");
            };
            let restore = harness.wrapper.update(loaded);
            std::fs::remove_file(state_file).unwrap();

            let app = &harness.wrapper.app;
            let reader = app.reader.as_ref().unwrap();
            assert_eq!(app.render_options, current_render_options());
            assert_ne!(keyword(reader), old_color);
            assert_eq!(reader.anchor, position);
            assert_eq!(reader.scrolling, scrolling);
            assert_eq!(app.scroll_y, scroll_y);
            if scrolling {
                assert!(matches!(
                    runtime.block_on(next_action(restore)),
                    RuntimeAction::Widget(_)
                ));
            }
        }
    }

    #[test]
    fn remote_image_refresh_retains_the_initial_code_palette() {
        use std::io::Read as _;
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = socket.read(&mut request);
            let body = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'></svg>";
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            socket.write_all(body).unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let document = dir.path().join("test.md");
        std::fs::write(
            &document,
            format!("```rust\nlet value = 42;\n```\n\n![remote](http://{address}/image?id=1)"),
        )
        .unwrap();
        let rendering = RenderOptions::from_cosmic(&cosmic::theme::Theme::dark());
        let (initial, remote, source, _) = load_initial(&document, rendering).unwrap();
        assert!(remote);
        let (blocks, _) = parse_document(&document, &source, true, rendering).unwrap();
        let keyword_color = |blocks: &[cosmic_reader_layout::ContentBlock]| match &blocks[0] {
            cosmic_reader_layout::ContentBlock::Preformatted { spans, .. } => spans
                .iter()
                .find(|span| span.text == "let")
                .and_then(|span| span.color)
                .unwrap(),
            other => panic!("expected preformatted code, got {other:?}"),
        };
        let light = cosmic_markdown::parse(&source, &mut |_| None).unwrap();
        assert_ne!(keyword_color(&initial), keyword_color(&light));
        assert_eq!(keyword_color(&initial), keyword_color(&blocks));
        server.join().unwrap();
        assert!(blocks.iter().any(
            |b| matches!(b, cosmic_reader_layout::ContentBlock::Svg { content, .. } if content.contains("<svg"))
        ));
    }

    #[test]
    fn initial_document_load_does_not_wait_for_remote_images() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let document = dir.path().join("test.md");
        std::fs::write(
            &document,
            format!(
                "Readable text.\n\n![remote](http://{}/image.svg)",
                listener.local_addr().unwrap()
            ),
        )
        .unwrap();
        let (blocks, remote, _, _) = load_initial(&document, RenderOptions::default()).unwrap();
        assert!(remote);
        assert!(blocks.iter().any(|b| matches!(b, cosmic_reader_layout::ContentBlock::Paragraph { text, .. } if text.contains("Readable text"))));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn remote_image_completion_keeps_reader_settings_and_ignores_stale_results() {
        let (mut app, _) = App::init(Core::default(), None);
        app.load_generation = 2;
        let blocks = cosmic_markdown::parse("# Title\n\nBody", &mut |_| None).unwrap();
        let mut reader = Reader::new(blocks.clone());
        reader.scrolling = false;
        reader.font_size = 23.0;
        reader.spread = DualPageMode::On;
        reader.anchor.block = 1;
        app.reader = Some(reader);
        let _ = app.update(Message::ImagesLoaded(1, Ok(Vec::new())));
        assert_eq!(app.reader.as_ref().unwrap().blocks().len(), blocks.len());
        let _ = app.update(Message::ImagesLoaded(2, Ok(blocks)));
        let reader = app.reader.as_ref().unwrap();
        assert_eq!(reader.anchor.block, 1);
        assert_eq!(reader.font_size, 23.0);
        assert_eq!(reader.spread, DualPageMode::On);
        assert!(!reader.scrolling);
    }

    #[test]
    fn concepts_fixture_contains_readable_structures() {
        let source = include_str!("../fixtures/concepts.md");
        let blocks = cosmic_markdown::parse(source, &mut |_| None).unwrap();
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::Heading { .. }))
        );
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::Table { .. }))
        );
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::Preformatted { .. }))
        );
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::BlockQuote { .. }))
        );
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::OrderedList { .. }))
        );
        assert!(blocks.iter().any(|b| matches!(b, cosmic_reader_layout::ContentBlock::UnorderedList { items } if items.iter().any(|item| item.text.contains('☑')))));
        assert!(blocks.iter().any(|b| matches!(b, cosmic_reader_layout::ContentBlock::BlockQuote { children } if children.iter().any(|child| matches!(child, cosmic_reader_layout::ContentBlock::UnorderedList { items } if items.iter().any(|item| item.text.contains("Nested item")))))));
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, cosmic_reader_layout::ContentBlock::HorizontalRule))
        );
    }

    // Ignored until the reader pins task-list checkbox glyphs. The glyphs come
    // from platform fallback fonts, so this snapshot differs between macOS and
    // Linux. The Markdown reader is not released as a download yet.
    #[tokio::test]
    #[ignore = "task-list glyphs use platform fallback fonts; re-enable when they are pinned"]
    async fn reader_with_contents_golden() {
        let _guard = GOLDEN_LOCK.lock().unwrap();
        cosmic_golden::init();
        i18n::select_languages(&["en".parse().unwrap()]);
        let source = include_str!("../fixtures/concepts.md");
        let blocks = cosmic_markdown::parse(source, &mut |_| None).unwrap();
        let (mut app, _) = App::init(Core::default(), None);
        let reader = Reader::new(blocks);
        app.collapsed_contents =
            collapsed_branches(reader.headings().map(|(_, level, _)| usize::from(level)));
        app.reader = Some(reader);
        let view = || {
            widget::Row::new()
                .push(app.contents_sidebar().expect("contents sidebar"))
                .push(app.view().map(Action::App))
                .height(Length::Fill)
        };
        cosmic_golden::assert_snapshot!("markdown_with_contents", view().into(), 1000, 700);
        app.collapsed_contents.clear();
        let expanded = widget::Row::new()
            .push(app.contents_sidebar().expect("contents sidebar"))
            .push(app.view().map(Action::App))
            .height(Length::Fill);
        cosmic_golden::assert_snapshot!("markdown_contents_expanded", expanded.into(), 1000, 700);
        let header = widget::Row::with_children(app.header_start()).spacing(8);
        cosmic_golden::assert_snapshot!("markdown_menus", header.into(), 500, 48);
        let controls = widget::Row::with_children(app.header_end()).spacing(8);
        cosmic_golden::assert_snapshot!("markdown_header_controls", controls.into(), 600, 48);
    }

    fn settings_drawer(app: &App, width: f32) -> Element<'_, Message> {
        widget::container(
            widget::Column::new()
                .spacing(12)
                .push(widget::text::title4(fl!("view-settings")))
                .push(app.view_settings()),
        )
        .width(Length::Fixed(width))
        .padding(16)
        .into()
    }

    #[tokio::test]
    #[ignore = "settings goldens differ between macOS and Linux renderers; re-enable when the baseline is stable"]
    async fn view_settings_goldens_in_all_locales() {
        let _guard = GOLDEN_LOCK.lock().unwrap();
        cosmic_golden::init();
        for language in ["en", "fr", "nl"] {
            i18n::select_languages(&[language.parse().unwrap()]);
            let blocks = cosmic_markdown::parse("# Title", &mut |_| None).unwrap();
            let (mut app, _) = App::init(Core::default(), None);
            app.reader = Some(Reader::new(blocks));
            let _ = app.update(Message::ToggleContext(ContextPage::ViewSettings));
            for scrolling in [true, false] {
                app.reader.as_mut().unwrap().scrolling = scrolling;
                let drawer = settings_drawer(&app, 420.0);
                let mode = if scrolling { "scroll" } else { "pages" };
                cosmic_golden::assert_snapshot!(
                    &format!("markdown_settings_{language}_{mode}"),
                    drawer,
                    420,
                    600
                );
                if language == "fr" && !scrolling {
                    let narrow = settings_drawer(&app, 320.0);
                    cosmic_golden::assert_snapshot!(
                        "markdown_settings_fr_narrow",
                        narrow,
                        320,
                        600
                    );
                }
            }
        }
        i18n::select_languages(&["en".parse().unwrap()]);
    }
}
mod fonts;
mod grammars;
mod i18n;
use fonts::FontFamily;
use i18n::fl;
