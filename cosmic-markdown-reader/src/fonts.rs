use std::process::Command;
use std::sync::LazyLock;

use cosmic::iced::font;

static FONT_CACHE: LazyLock<Vec<String>> = LazyLock::new(|| usable_families(load_fonts()));

/// Whether a family can be offered as a document font.
///
/// Bitmap-only fonts such as `GB18030 Bitmap` have no outline metric tables.
/// The text shaper panics on them in debug builds and lays out their glyphs
/// with zero width in release builds, so they are not offered.
fn is_usable(family: &str) -> bool {
    !family.contains("Bitmap")
}

fn usable_families(families: Vec<String>) -> Vec<String> {
    families
        .into_iter()
        .filter(|family| is_usable(family))
        .collect()
}

#[cfg(target_os = "linux")]
fn load_fonts() -> Vec<String> {
    let fc_list_result = Command::new("fc-list").arg(":").arg("family").output();

    let mut fonts: Vec<_> = match fc_list_result {
        Ok(output) => String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .collect(),
        Err(error) => {
            tracing::warn!("could not load all font families: {error}");
            tracing::warn!("ensure fontconfig is installed (e.g. `sudo apt install fontconfig`)");
            Default::default()
        }
    };

    fonts.sort();
    fonts
}

#[cfg(target_os = "macos")]
fn load_fonts() -> Vec<String> {
    if let Ok(output) = Command::new("fc-list").arg(":").arg("family").output()
        && output.status.success()
    {
        let mut fonts: Vec<_> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        fonts.sort();
        return fonts;
    }

    tracing::debug!(
        "fc-list not found, falling back to system_profiler (install fontconfig via Homebrew for faster font loading)"
    );
    let result = Command::new("system_profiler")
        .arg("SPFontsDataType")
        .output();

    let mut fonts: Vec<_> = match result {
        Ok(output) => String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| l.trim().strip_prefix("Family: ").map(str::to_string))
            .collect(),
        Err(error) => {
            tracing::warn!("could not load all font families: {error}");
            Default::default()
        }
    };

    fonts.sort();
    fonts.dedup();
    fonts
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn load_fonts() -> Vec<String> {
    tracing::warn!("font listing not supported on this platform");
    Default::default()
}

/// Installed font family names, sorted.
pub fn installed_fonts() -> Vec<&'static str> {
    FONT_CACHE.iter().map(|s| s.as_str()).collect()
}

/// Label of the monospace font the system provides; selecting it leaves the theme's font alone.
pub const SYSTEM_MONOSPACE: &str = "Monospace";

/// Labels for the text font picker: the generic families, then the installed families.
pub fn family_labels(installed: &[&'static str]) -> Vec<&'static str> {
    GENERIC_FAMILIES
        .into_iter()
        .map(FontFamily::label)
        .chain(installed.iter().copied())
        .collect()
}

/// Labels for the monospace font picker: the system default, then the installed families.
pub fn monospace_labels(installed: &[&'static str]) -> Vec<&'static str> {
    std::iter::once(SYSTEM_MONOSPACE)
        .chain(installed.iter().copied())
        .collect()
}

/// Font family for document text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontFamily {
    #[default]
    SansSerif,
    Serif,
    Monospace,
    Named(&'static str),
}

const GENERIC_FAMILIES: [FontFamily; 3] = [
    FontFamily::SansSerif,
    FontFamily::Serif,
    FontFamily::Monospace,
];

impl FontFamily {
    pub fn label(self) -> &'static str {
        match self {
            FontFamily::SansSerif => "Sans Serif",
            FontFamily::Serif => "Serif",
            FontFamily::Monospace => "Monospace",
            FontFamily::Named(name) => name,
        }
    }

    pub fn to_family(self) -> font::Family {
        match self {
            FontFamily::SansSerif => font::Family::SansSerif,
            FontFamily::Serif => font::Family::Serif,
            FontFamily::Monospace => font::Family::Monospace,
            FontFamily::Named(name) => font::Family::Name(name),
        }
    }

    /// Resolve a picker label; any label that is not a generic family names an installed font.
    pub fn from_label(label: &'static str) -> Self {
        GENERIC_FAMILIES
            .into_iter()
            .find(|family| family.label() == label)
            .unwrap_or(FontFamily::Named(label))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("GB18030 Bitmap", false)]
    #[case("Fira Sans", true)]
    fn bitmap_fonts_are_not_offered(#[case] family: &str, #[case] usable: bool) {
        assert_eq!(is_usable(family), usable);
    }

    #[test]
    fn usable_families_drops_bitmap_fonts_and_keeps_order() {
        let families = vec![
            "Fira Sans".to_string(),
            "GB18030 Bitmap".to_string(),
            "Noto Serif".to_string(),
        ];

        assert_eq!(
            usable_families(families),
            vec!["Fira Sans".to_string(), "Noto Serif".to_string()]
        );
    }

    #[rstest]
    #[case("Sans Serif", FontFamily::SansSerif)]
    #[case("Serif", FontFamily::Serif)]
    #[case("Monospace", FontFamily::Monospace)]
    #[case("Fira Sans", FontFamily::Named("Fira Sans"))]
    fn label_round_trips(#[case] label: &'static str, #[case] family: FontFamily) {
        assert_eq!(FontFamily::from_label(label), family);
        assert_eq!(family.label(), label);
    }

    #[test]
    fn named_family_maps_to_font_name() {
        assert_eq!(
            FontFamily::Named("Fira Sans").to_family(),
            font::Family::Name("Fira Sans")
        );
    }

    #[test]
    fn generic_families_map_to_generic_iced_families() {
        assert_eq!(FontFamily::Serif.to_family(), font::Family::Serif);
        assert_eq!(FontFamily::Monospace.to_family(), font::Family::Monospace);
    }

    #[test]
    fn monospace_choices_start_with_the_system_default() {
        assert_eq!(
            monospace_labels(&["Fira Mono"]),
            vec![SYSTEM_MONOSPACE, "Fira Mono"]
        );
    }
}
