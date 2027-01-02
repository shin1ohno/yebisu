//! Local theme selection. The catalog contains only palettes implemented by the
//! consumer. Beside it stand the one imported theme (`custom`) and the Ghostty
//! colours of a host (`ghostty`).
pub(crate) mod custom;
pub(crate) mod ghostty;
pub(crate) mod ink;
#[cfg(test)]
#[path = "legibility_tests.rs"]
pub(crate) mod legibility;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Palette {
    #[default]
    OwnerDefault,
    HighContrast,
    /// The theme in `custom`, kept in its own file.
    Imported,
}

/// The built-in themes.
pub(crate) const SUPPORTED: &[Palette] = &[Palette::OwnerDefault, Palette::HighContrast];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    UnsupportedPalette,
    InvalidSettings,
}
impl Palette {
    pub fn key(self) -> &'static str {
        match self {
            Self::OwnerDefault => "owner-default",
            Self::HighContrast => "high-contrast",
            Self::Imported => "imported",
        }
    }
    pub fn from_key(key: &str) -> Result<Self, Error> {
        match key {
            "owner-default" => Ok(Self::OwnerDefault),
            "high-contrast" => Ok(Self::HighContrast),
            "imported" => Ok(Self::Imported),
            _ => Err(Error::UnsupportedPalette),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OwnerDefault => "Owner default",
            Self::HighContrast => "High contrast",
            Self::Imported => "Imported theme",
        }
    }

    /// Optional role override; ANSI palette and owner default are unchanged.
    pub fn colors(self) -> Option<Colors> {
        match self {
            Self::OwnerDefault | Self::Imported => None,
            Self::HighContrast => Some(Colors {
                background: 0x000000,
                foreground: 0xffffff,
                muted: 0xa0a0a0,
                primary: 0x00ffff,
                terminal_selection: None,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    pub background: u32,
    pub foreground: u32,
    pub muted: u32,
    pub primary: u32,
    /// Selected terminal text; without it `primary` marks it.
    pub terminal_selection: Option<u32>,
}

/// Absence preserves Theme::default. Unsupported persisted data is not reset.
pub(crate) fn read_local(document: &serde_json::Value) -> Result<Palette, Error> {
    let object = document.as_object().ok_or(Error::InvalidSettings)?;
    match object.get("theme") {
        None => Ok(Palette::default()),
        Some(value) => Palette::from_key(value.as_str().ok_or(Error::InvalidSettings)?),
    }
}

/// Pure patch for the future SettingsHost-owned serialization path. Never writes IO.
/// A failed patch leaves the input unchanged; unrelated and unknown keys survive.
pub(crate) fn patch_local(document: &mut serde_json::Value, palette: Palette) -> Result<(), Error> {
    let object = document.as_object_mut().ok_or(Error::InvalidSettings)?;
    object.insert(
        "theme".into(),
        serde_json::Value::String(palette.key().into()),
    );
    Ok(())
}
