//! Terminal font density backed by the persisted `compact` setting.

use crate::settings::Values;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Density {
    Regular,
    Compact,
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the density buttons paint `label()`; these owner metrics are what tests hold it to"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TerminalFont {
    pub density: Density,
    pub size_px: f32,
    pub line_height_px: f32,
}

impl Density {
    pub(crate) const ALL: [Self; 2] = [Self::Regular, Self::Compact];

    pub(crate) const fn from_values(values: &Values) -> Self {
        if values.compact {
            Self::Compact
        } else {
            Self::Regular
        }
    }

    /// The density button's text: the name and its size / line height in
    /// px, as `metrics` gives them ("Regular 14/20", "Compact 12/17").
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Regular => "Regular 14/20",
            Self::Compact => "Compact 12/17",
        }
    }

    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "the density buttons paint `label()`; these owner metrics are what tests hold it to"
        )
    )]
    pub(crate) const fn metrics(self) -> TerminalFont {
        match self {
            Self::Regular => TerminalFont {
                density: self,
                size_px: 14.0,
                line_height_px: 20.0,
            },
            Self::Compact => TerminalFont {
                density: self,
                size_px: 12.0,
                line_height_px: 17.0,
            },
        }
    }

    /// Edits the real SettingsHost draft field; the host still owns saving.
    pub(crate) fn apply(self, values: &mut Values) {
        values.compact = matches!(self, Self::Compact);
    }
}

/// The only bundled face currently consumed by the terminal painter.
pub(crate) const TERMINAL_FAMILY: &str = "SauceCodePro Nerd Font Mono";

/// Families for Chinese, Japanese and Korean text that iPadOS brings.
const SYSTEM_CJK: &[&str] = &[
    // keep-sorted start
    "Apple SD Gothic Neo",
    "Hiragino Maru Gothic ProN",
    "Hiragino Sans",
    "PingFang SC",
    "PingFang TC",
    // keep-sorted end
];
/// In the names of the usual terminal faces with CJK glyphs a person installs.
const INSTALLED_CJK: &[&str] = &[
    // keep-sorted start
    "Cica",
    "CJK",
    "HackGen",
    "PlemolJP",
    "Sarasa",
    "UDEV Gothic",
    // keep-sorted end
];
const MAX_CJK: usize = 8;

/// The families Settings offers for CJK text: those of `installed` known to
/// have it, and the one in use.
pub(crate) fn cjk_families(installed: &[String], chosen: Option<&str>) -> Vec<String> {
    let known = installed.iter().map(String::as_str).filter(|family| {
        SYSTEM_CJK.contains(family) || INSTALLED_CJK.iter().any(|part| family.contains(part))
    });
    let mut families: Vec<String> = Vec::new();
    for family in chosen.into_iter().chain(known) {
        if families.len() < MAX_CJK && !families.iter().any(|listed| listed == family) {
            families.push(family.to_owned());
        }
    }
    families.sort();
    families
}
