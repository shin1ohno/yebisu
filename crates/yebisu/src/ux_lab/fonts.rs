//! The faces the lab draws with. The terminal's faces are the app's own
//! files. SF Pro and Hiragino may not be used outside Apple's systems: Inter
//! and Noto Sans CJK JP stand in for them, and every report says so.
use std::{borrow::Cow, path::PathBuf};

/// The family GPUI's system font resolves to here.
pub(crate) const SYSTEM: &str = "Inter";

fn files() -> Vec<PathBuf> {
    let assets = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/SauceCodePro"
    );
    let terminal = ["Regular", "Bold", "Italic", "BoldItalic"]
        .map(|face| format!("{assets}/SauceCodeProNerdFontMono-{face}.ttf"));
    let shared =
        std::env::var("YEBISU_UX_FONTS").unwrap_or_else(|_| "/usr/share/fonts/opentype".to_owned());
    let system = ["Regular", "Medium", "SemiBold", "Bold"]
        .map(|face| format!("{shared}/inter/Inter-{face}.otf"));
    let japanese = ["Regular", "Bold"].map(|face| format!("{shared}/noto/NotoSansCJK-{face}.ttc"));
    terminal
        .into_iter()
        .chain(system)
        .chain(japanese)
        .map(PathBuf::from)
        .collect()
}

pub(crate) fn load() -> crate::Result<Vec<Cow<'static, [u8]>>> {
    let read = |path: PathBuf| {
        std::fs::read(&path).map(Cow::Owned).map_err(|error| {
            let what = format!("{}: {error}", path.display());
            crate::Error::from(std::io::Error::new(error.kind(), what))
        })
    };
    files().into_iter().map(read).collect()
}
