//! Opt-in native tree-sitter grammars from user-enabled directories.
//!
//! The enabled directories come from the `grammar_directories` key of the app's
//! config. Each one is scanned for descriptors (`*.grammar.toml`) and for
//! conventional files (`libtree-sitter-<id>.{so,dylib}` with `<id>.highlights.scm`).
//! Scanning only reads names and descriptors. A library is opened when a fence in
//! the document being loaded requests its ID. Enabled directories are trusted
//! native code sources.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;

use cosmic::Application;
use cosmic::cosmic_config::Config;
use cosmic::cosmic_config::ConfigGet;
use libloading::Library;
use libloading::Symbol;
use serde::Deserialize;

/// Config key holding the ordered list of enabled grammar directories.
const CONFIG_KEY: &str = "grammar_directories";
const DESCRIPTOR_SUFFIX: &str = ".grammar.toml";
const LIBRARY_PREFIX: &str = "libtree-sitter-";
const QUERY_SUFFIX: &str = ".highlights.scm";
const MAX_ID_LEN: usize = 32;

/// A grammar found in an enabled directory. Nothing is opened yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    /// Canonical library path, inside the directory it was found in.
    pub library: PathBuf,
    /// Tree-sitter entry point exported by the library.
    pub entry: String,
    /// Canonical highlights query path, when one was found.
    pub query: Option<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    pub candidates: BTreeMap<String, Candidate>,
    pub diagnostics: Vec<String>,
}

/// Explicit grammar descriptor, for files whose names do not carry the ID.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    id: String,
    library: String,
    #[serde(default)]
    entry: Option<String>,
    query: String,
}

/// Grammar IDs are lowercase ASCII, so a fence tag can only match one by value.
pub fn is_valid_id(id: &str) -> bool {
    id.len() <= MAX_ID_LEN
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

const fn library_extension() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("dylib")
    } else if cfg!(target_os = "linux") {
        Some("so")
    } else {
        None
    }
}

fn default_entry(id: &str) -> String {
    format!("tree_sitter_{}", id.replace('-', "_"))
}

/// Find grammars in the listed directories, in order. Reads names and
/// descriptors only; no library is opened here.
pub fn discover(directories: &[PathBuf]) -> Discovery {
    let mut discovery = Discovery::default();
    if directories.is_empty() {
        return discovery;
    }
    if library_extension().is_none() {
        discovery
            .diagnostics
            .push("native grammars are not supported on this platform".into());
        return discovery;
    }
    for directory in directories {
        discover_directory(directory, &mut discovery);
    }
    discovery
}

fn discover_directory(directory: &Path, discovery: &mut Discovery) {
    let Some(root) = directory.canonicalize().ok().filter(|root| root.is_dir()) else {
        discovery.diagnostics.push(format!(
            "grammar directory {} is not a readable directory",
            directory.display()
        ));
        return;
    };
    let Ok(entries) = std::fs::read_dir(&root) else {
        discovery.diagnostics.push(format!(
            "grammar directory {} cannot be listed",
            root.display()
        ));
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names
        .iter()
        .filter(|name| name.ends_with(DESCRIPTOR_SUFFIX))
    {
        let path = root.join(name);
        match descriptor_candidate(&root, &path) {
            Ok(candidate) => add_candidate(discovery, &root, candidate),
            Err(error) => discovery
                .diagnostics
                .push(format!("{}: {error}", path.display())),
        }
    }
    for name in &names {
        let Some(id) = conventional_id(name) else {
            continue;
        };
        match conventional_candidate(&root, id, name) {
            Ok(candidate) => add_candidate(discovery, &root, candidate),
            Err(error) => discovery
                .diagnostics
                .push(format!("{}: {error}", root.join(name).display())),
        }
    }
}

/// `libtree-sitter-<id>.<extension>` with the platform's library extension.
fn conventional_id(name: &str) -> Option<&str> {
    let extension = library_extension()?;
    name.strip_prefix(LIBRARY_PREFIX)?
        .strip_suffix(&format!(".{extension}"))
}

fn descriptor_candidate(root: &Path, path: &Path) -> Result<Candidate, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let descriptor: Descriptor = toml::from_str(&text).map_err(|error| error.to_string())?;
    if !is_valid_id(&descriptor.id) {
        return Err(format!("invalid grammar id {:?}", descriptor.id));
    }
    let library = contained(root, &descriptor.library)
        .ok_or("library is not a file inside the grammar directory")?;
    Ok(Candidate {
        entry: descriptor
            .entry
            .unwrap_or_else(|| default_entry(&descriptor.id)),
        query: contained(root, &descriptor.query),
        id: descriptor.id,
        library,
    })
}

fn conventional_candidate(root: &Path, id: &str, library: &str) -> Result<Candidate, String> {
    if !is_valid_id(id) {
        return Err(format!("invalid grammar id {id:?}"));
    }
    let library =
        contained(root, library).ok_or("library is not a file inside the grammar directory")?;
    Ok(Candidate {
        id: id.to_owned(),
        library,
        entry: default_entry(id),
        query: contained(root, &format!("{id}{QUERY_SUFFIX}")),
    })
}

/// Resolve a name inside `root`, following links. Anything resolving outside is refused.
fn contained(root: &Path, name: &str) -> Option<PathBuf> {
    root.join(name)
        .canonicalize()
        .ok()
        .filter(|path| path.starts_with(root) && path.is_file())
}

fn add_candidate(discovery: &mut Discovery, root: &Path, candidate: Candidate) {
    if cosmic_markdown::is_bundled_language(&candidate.id) {
        discovery.diagnostics.push(format!(
            "{}: {} names a built-in language; ignored",
            root.display(),
            candidate.id
        ));
    } else if discovery.candidates.contains_key(&candidate.id) {
        discovery.diagnostics.push(format!(
            "{}: duplicate grammar {}; keeping the first definition in configured order",
            root.display(),
            candidate.id
        ));
    } else {
        discovery.candidates.insert(candidate.id.clone(), candidate);
    }
}

/// Lowercased info-string tags of every fence in the source. Quoting and list
/// prefixes are skipped; a tag is only ever a lookup key, never a path.
pub fn fence_tags(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| {
            let content = line.trim_start_matches(|c: char| {
                c.is_whitespace()
                    || matches!(c, '>' | '-' | '*' | '+' | '.' | ')')
                    || c.is_ascii_digit()
            });
            if !(content.starts_with("```") || content.starts_with("~~~")) {
                return None;
            }
            let info = content.trim_start_matches(['`', '~']).trim_start();
            let tag = info.split(|c: char| c.is_whitespace() || c == '{').next()?;
            (!tag.is_empty()).then(|| tag.to_ascii_lowercase())
        })
        .collect()
}

/// Opened grammars, kept for the life of the process. A failed open is
/// remembered so a broken grammar is not retried on every document load.
pub struct Loader<L> {
    outcomes: HashMap<String, Result<(), String>>,
    retained: Vec<L>,
}

impl<L> Default for Loader<L> {
    fn default() -> Self {
        Self {
            outcomes: HashMap::new(),
            retained: Vec::new(),
        }
    }
}

impl<L> Loader<L> {
    fn ensure(
        &mut self,
        candidate: &Candidate,
        open: &mut impl FnMut(&Candidate) -> Result<L, String>,
    ) -> Result<(), String> {
        if let Some(outcome) = self.outcomes.get(&candidate.id) {
            return outcome.clone();
        }
        let outcome = open(candidate).map(|library| self.retained.push(library));
        self.outcomes.insert(candidate.id.clone(), outcome.clone());
        outcome
    }
}

/// Open only the discovered grammars that the source's fences request. Built-in
/// names are skipped, and unknown tags are plain code without a diagnostic.
pub fn load_requested<L>(
    loader: &mut Loader<L>,
    discovery: &Discovery,
    source: &str,
    mut open: impl FnMut(&Candidate) -> Result<L, String>,
) -> Vec<String> {
    let tags: BTreeSet<String> = fence_tags(source).into_iter().collect();
    let mut diagnostics = Vec::new();
    for tag in tags {
        if cosmic_markdown::is_bundled_language(&tag) {
            continue;
        }
        let Some(candidate) = discovery.candidates.get(&tag) else {
            continue;
        };
        if let Err(error) = loader.ensure(candidate, &mut open) {
            diagnostics.push(format!("grammar {tag}: {error}"));
        }
    }
    diagnostics
}

fn open_native(candidate: &Candidate) -> Result<Library, String> {
    let query_path = candidate
        .query
        .as_ref()
        .ok_or("no highlights query was found")?;
    let query = std::fs::read_to_string(query_path).map_err(|error| format!("query: {error}"))?;
    // SAFETY: enabled directories are trusted. Loading runs the library's initializers.
    let library =
        unsafe { Library::new(&candidate.library) }.map_err(|error| format!("library: {error}"))?;
    let language = {
        // SAFETY: a tree-sitter grammar exports its entry point with this signature.
        let entry: Symbol<unsafe extern "C" fn() -> *const c_void> =
            unsafe { library.get(candidate.entry.as_bytes()) }
                .map_err(|error| format!("entry point: {error}"))?;
        // SAFETY: calling the grammar's entry point returns its language.
        unsafe { entry() }
    };
    // SAFETY: `language` came from the entry point of `library`, which is returned
    // and retained by the loader whenever registration succeeds.
    unsafe { cosmic_markdown::register_native_grammar(&candidate.id, language, &query) }?;
    tracing::info!(
        grammar = %candidate.id,
        library = %candidate.library.display(),
        "native grammar loaded"
    );
    Ok(library)
}

static LOADER: LazyLock<Mutex<Loader<Library>>> = LazyLock::new(Mutex::default);

/// Directories enabled in the app config, in order. Empty unless the user adds them.
pub fn configured_directories() -> Vec<PathBuf> {
    Config::new(crate::App::APP_ID, 1)
        .ok()
        .map_or_else(Vec::new, |config| directories_in(&config))
}

fn directories_in(config: &Config) -> Vec<PathBuf> {
    config.get::<Vec<PathBuf>>(CONFIG_KEY).unwrap_or_default()
}

/// Load the enabled grammars that the document's fences request. Problems are
/// logged; the affected fences stay plain code.
/// @feature: reading.markdown_native_grammars
pub fn prepare_document(source: &str) {
    let directories = configured_directories();
    if directories.is_empty() {
        return;
    }
    let discovery = discover(&directories);
    let mut loader = LOADER.lock().unwrap_or_else(PoisonError::into_inner);
    let loading = load_requested(&mut loader, &discovery, source, open_native);
    for diagnostic in discovery.diagnostics.iter().chain(&loading) {
        tracing::warn!("native grammar: {diagnostic}");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;

    use cosmic::cosmic_config::ConfigSet;
    use rstest::rstest;

    use super::*;

    fn library_name(id: &str) -> String {
        format!(
            "{LIBRARY_PREFIX}{id}.{}",
            library_extension().unwrap_or("so")
        )
    }

    fn write(directory: &Path, name: &str, contents: &str) {
        fs::write(directory.join(name), contents).unwrap();
    }

    fn discovered(directory: &Path) -> Discovery {
        discover(&[directory.to_path_buf()])
    }

    fn candidate(id: &str, library: &Path, query: Option<&Path>) -> Candidate {
        Candidate {
            id: id.into(),
            library: library.to_path_buf(),
            entry: default_entry(id),
            query: query.map(Path::to_path_buf),
        }
    }

    #[test]
    fn enabled_directories_come_from_the_grammar_directories_key() {
        let config_dir = tempfile::tempdir().unwrap();
        let config =
            Config::with_custom_path(crate::App::APP_ID, 1, config_dir.path().into()).unwrap();
        assert!(directories_in(&config).is_empty());

        let listed = vec![
            PathBuf::from("/grammars/first"),
            PathBuf::from("/grammars/second"),
        ];
        config.set(CONFIG_KEY, listed.clone()).unwrap();

        assert_eq!(directories_in(&config), listed);
    }

    #[test]
    fn nothing_is_discovered_unless_a_directory_is_enabled() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name("foo"), "not a library");
        write(dir.path(), "foo.highlights.scm", "(identifier) @variable");
        assert_eq!(discover(&[]), Discovery::default());
    }

    #[test]
    fn discovery_reads_names_and_descriptors_without_opening_libraries() {
        let dir = tempfile::tempdir().unwrap();
        // Not valid libraries: opening either one would fail, so discovery must not open them.
        write(dir.path(), &library_name("foo"), "not a library");
        write(dir.path(), "foo.highlights.scm", "(identifier) @variable");
        write(dir.path(), "libbar.so", "not a library");
        write(dir.path(), "bar.scm", "(identifier) @variable");
        write(
            dir.path(),
            "bar.grammar.toml",
            "id = \"bar\"\nlibrary = \"libbar.so\"\nquery = \"bar.scm\"\n",
        );

        let discovery = discovered(dir.path());

        assert_eq!(discovery.diagnostics, Vec::<String>::new());
        let ids: Vec<&str> = discovery.candidates.keys().map(String::as_str).collect();
        assert_eq!(ids, ["bar", "foo"]);
        assert_eq!(discovery.candidates["foo"].entry, "tree_sitter_foo");
        assert!(discovery.candidates["foo"].query.is_some());
        assert_eq!(discovery.candidates["bar"].entry, "tree_sitter_bar");
    }

    #[test]
    fn descriptor_names_its_own_entry_point_and_hyphenated_entry_defaults() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "libcustom.so", "not a library");
        write(dir.path(), "q.scm", "");
        write(
            dir.path(),
            "custom.grammar.toml",
            "id = \"c-thing\"\nlibrary = \"libcustom.so\"\nquery = \"q.scm\"\nentry = \"tree_sitter_custom_entry\"\n",
        );
        write(dir.path(), &library_name("my-lang"), "not a library");

        let discovery = discovered(dir.path());

        assert!(
            discovery.candidates.contains_key("c-thing"),
            "{:?}",
            discovery.diagnostics
        );
        assert_eq!(
            discovery.candidates["c-thing"].entry,
            "tree_sitter_custom_entry"
        );
        assert_eq!(discovery.candidates["my-lang"].entry, "tree_sitter_my_lang");
    }

    #[test]
    fn earlier_directory_wins_duplicate_ids() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        write(first.path(), &library_name("foo"), "first");
        write(second.path(), &library_name("foo"), "second");

        let discovery = discover(&[first.path().into(), second.path().into()]);

        let root = first.path().canonicalize().unwrap();
        assert!(discovery.candidates["foo"].library.starts_with(root));
        assert_eq!(discovery.diagnostics.len(), 1);
        assert!(discovery.diagnostics[0].contains("duplicate grammar foo"));
    }

    #[rstest]
    #[case("rust")]
    #[case("rs")]
    #[case("py")]
    #[case("golang")]
    fn built_in_names_and_aliases_never_become_candidates(#[case] id: &str) {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name(id), "not a library");

        let discovery = discovered(dir.path());

        assert!(discovery.candidates.is_empty());
        assert!(discovery.diagnostics[0].contains("built-in"));
    }

    #[test]
    fn invalid_ids_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name("Bad"), "not a library");
        let extension = library_extension().unwrap_or("so");
        write(
            dir.path(),
            &format!("libtree-sitter-9x.{extension}"),
            "not a library",
        );
        write(
            dir.path(),
            &format!("libtree-sitter-.{extension}"),
            "not a library",
        );
        write(
            dir.path(),
            &format!("libtree-sitter-too_long_{}.{extension}", "x".repeat(40)),
            "not a library",
        );

        let discovery = discovered(dir.path());

        assert!(discovery.candidates.is_empty());
        assert_eq!(
            discovery.diagnostics.len(),
            4,
            "{:?}",
            discovery.diagnostics
        );
    }

    #[test]
    fn descriptor_library_must_stay_inside_its_directory() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("grammars");
        fs::create_dir(&dir).unwrap();
        write(parent.path(), "libescape.so", "not a library");
        write(
            &dir,
            "escape.grammar.toml",
            "id = \"escape\"\nlibrary = \"../libescape.so\"\nquery = \"q.scm\"\n",
        );

        let discovery = discovered(&dir);

        assert!(discovery.candidates.is_empty());
        assert!(discovery.diagnostics[0].contains("not a file inside"));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_pointing_outside_the_directory_is_rejected() {
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        write(outside.path(), "real.so", "not a library");
        std::os::unix::fs::symlink(
            outside.path().join("real.so"),
            dir.path().join(library_name("linked")),
        )
        .unwrap();

        let discovery = discovered(dir.path());

        assert!(discovery.candidates.is_empty());
    }

    #[test]
    fn only_requested_grammars_are_opened_and_each_once() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name("foo"), "");
        write(dir.path(), &library_name("bar"), "");
        let discovery = discovered(dir.path());
        let opened = RefCell::new(Vec::new());
        let open = |candidate: &Candidate| {
            opened.borrow_mut().push(candidate.id.clone());
            Ok(())
        };
        let mut loader = Loader::default();

        let first = load_requested(&mut loader, &discovery, "```foo\nx\n```", open);
        assert!(first.is_empty());
        assert_eq!(*opened.borrow(), ["foo"]);

        load_requested(&mut loader, &discovery, "```foo\nx\n```", open);
        assert_eq!(*opened.borrow(), ["foo"]);

        load_requested(&mut loader, &discovery, "```bar\nx\n```", open);
        assert_eq!(*opened.borrow(), ["foo", "bar"]);
    }

    #[test]
    fn path_like_fence_tags_never_open_anything() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name("foo"), "");
        let discovery = discovered(dir.path());
        let source = "```../../foo\nx\n```\n\n```/tmp/libfoo.so\nx\n```\n\n```foo/../foo\nx\n```";
        let opened = RefCell::new(0);
        let mut loader = Loader::default();

        let diagnostics = load_requested(&mut loader, &discovery, source, |_| {
            *opened.borrow_mut() += 1;
            Ok(())
        });

        assert!(diagnostics.is_empty());
        assert_eq!(*opened.borrow(), 0);
    }

    #[test]
    fn failed_grammar_is_reported_and_not_retried() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &library_name("foo"), "");
        let discovery = discovered(dir.path());
        let attempts = RefCell::new(0);
        let mut loader: Loader<()> = Loader::default();
        let fail = |_: &Candidate| {
            *attempts.borrow_mut() += 1;
            Err("incompatible ABI".to_owned())
        };

        let first = load_requested(&mut loader, &discovery, "```foo\nx\n```", fail);
        let second = load_requested(&mut loader, &discovery, "```foo\nx\n```", fail);

        assert_eq!(first, ["grammar foo: incompatible ABI"]);
        assert_eq!(second, first);
        assert_eq!(*attempts.borrow(), 1);
    }

    #[rstest]
    #[case("```Foo\nx\n```", &["foo"])]
    #[case("> ```bar-baz\n> x\n> ```", &["bar-baz"])]
    #[case("1. ```py\n   x\n   ```", &["py"])]
    #[case("~~~~Qux x\n~~~~", &["qux"])]
    #[case("text ```inline``` here", &[])]
    fn fence_tags_are_lowercased_and_found_in_quotes_and_lists(
        #[case] source: &str,
        #[case] expected: &[&str],
    ) {
        assert_eq!(fence_tags(source), expected);
    }

    #[test]
    fn missing_query_fails_before_any_library_is_opened() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join(library_name("foo"));
        write(dir.path(), &library_name("foo"), "not a library");

        let error = open_native(&candidate("foo", &library, None)).unwrap_err();

        assert!(error.contains("no highlights query"));
    }

    #[test]
    fn incompatible_library_fails_to_open() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join(library_name("foo"));
        write(dir.path(), &library_name("foo"), "not a library");
        write(dir.path(), "foo.highlights.scm", "");
        let query = dir.path().join("foo.highlights.scm");

        let error = open_native(&candidate("foo", &library, Some(&query))).unwrap_err();

        assert!(error.starts_with("library:"), "{error}");
    }

    /// Needs a real grammar and its matching query. Point the variables at a
    /// compatible JSON library and `highlights.scm`, for example the ones from
    /// the grammar proof, then run with `--ignored`.
    #[test]
    #[ignore = "needs COSMIC_MARKDOWN_TEST_GRAMMAR_LIBRARY and COSMIC_MARKDOWN_TEST_GRAMMAR_QUERY"]
    fn native_grammar_highlights_a_custom_fence() {
        let library =
            PathBuf::from(std::env::var_os("COSMIC_MARKDOWN_TEST_GRAMMAR_LIBRARY").unwrap());
        let query = PathBuf::from(std::env::var_os("COSMIC_MARKDOWN_TEST_GRAMMAR_QUERY").unwrap());
        let source = "```json\n{\"answer\": 42}\n```";
        let discovery = Discovery {
            candidates: BTreeMap::from([(
                "json".to_owned(),
                candidate("json", &library.canonicalize().unwrap(), Some(&query)),
            )]),
            diagnostics: Vec::new(),
        };
        let mut loader = Loader::default();

        let diagnostics = load_requested(&mut loader, &discovery, source, open_native);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let blocks = cosmic_markdown::parse(source, &mut |_| None).unwrap();
        let cosmic_reader_layout::ContentBlock::Preformatted { spans, .. } = &blocks[0] else {
            panic!("{blocks:?}");
        };
        assert!(
            spans
                .iter()
                .any(|span| span.text == "42" && span.color.is_some()),
            "{spans:?}"
        );
    }
}
