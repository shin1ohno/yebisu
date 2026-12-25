//! Minimal terminal palette; settings and theme selection arrive in P15.
pub(crate) use crate::font_weight::bold as bold_font_weight;
#[derive(Clone, PartialEq)]
pub(crate) struct Theme {
    pub background: u32,
    pub bold: Option<u32>,
    /// Bold text in palette colours 0 to 7 takes the bright 8 to 15.
    pub bold_is_bright: bool,
    pub cursor: u32,
    pub foreground: u32,
    pub muted: u32,
    pub primary: u32,
    /// The tint over selected terminal text, when it is not `primary`.
    pub terminal_selection: Option<u32>,
    pub selected: Selected,
    pub palette: [u32; 256],
}

/// A theme's own selection colours; what is unset stays the app's tint and
/// the cell's own text colour (theme_picker/ink.rs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selected {
    pub background: Option<u32>,
    pub foreground: Option<u32>,
}

impl Theme {
    /// The number of indexed colours.
    pub(crate) const PALETTE: usize = 256;

    pub(crate) fn from_palette(palette: crate::theme_picker::Palette) -> Self {
        let mut theme = Self::default();
        if let Some(colors) = palette.colors() {
            theme.background = colors.background;
            theme.foreground = colors.foreground;
            theme.bold = Some(colors.foreground);
            theme.cursor = colors.foreground;
            theme.muted = colors.muted;
            theme.primary = colors.primary;
            theme.terminal_selection = colors.terminal_selection;
        }
        theme
    }

    /// The colours for the choice `palette`; `imported` counts only for
    /// `Palette::Imported`, and without it that choice draws the default.
    pub(crate) fn chosen(
        palette: crate::theme_picker::Palette,
        imported: Option<&crate::theme_picker::custom::CustomTheme>,
    ) -> Self {
        let mut theme = Self::from_palette(palette);
        let Some(custom) = imported.filter(|_| palette == crate::theme_picker::Palette::Imported)
        else {
            return theme;
        };
        for (index, color) in &custom.palette {
            theme.palette[usize::from(*index)] = *color;
        }
        let roles = &custom.roles;
        if let Some(foreground) = roles.foreground {
            theme.foreground = foreground;
            theme.cursor = foreground;
            theme.bold = Some(foreground);
        }
        theme.background = roles.background.unwrap_or(theme.background);
        theme.cursor = roles.cursor.unwrap_or(theme.cursor);
        theme.bold = roles.bold.or(theme.bold);
        let gray = custom.palette.get(&8).copied();
        theme.muted = roles.muted.or(gray).unwrap_or(theme.muted);
        theme.primary = roles.primary.unwrap_or(theme.primary);
        theme.terminal_selection = roles.selection;
        theme
    }

    /// The colour that marks selected terminal text, before its opacity.
    pub(crate) fn terminal_selection(&self) -> u32 {
        self.terminal_selection.unwrap_or_else(|| self.primary())
    }

    pub fn primary(&self) -> u32 {
        self.primary
    }
}
impl Default for Theme {
    fn default() -> Self {
        let mut palette = [0; 256];
        palette[..16].copy_from_slice(&[
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ]);
        let levels = [0, 95, 135, 175, 215, 255];
        for r in 0..6 {
            for g in 0..6 {
                for b in 0..6 {
                    palette[16 + r * 36 + g * 6 + b] =
                        (levels[r] << 16) | (levels[g] << 8) | levels[b];
                }
            }
        }
        for n in 0..24 {
            let v = 8 + n as u32 * 10;
            palette[232 + n] = v * 0x010101;
        }
        Self {
            background: 0x101419,
            foreground: 0xd8dee9,
            bold: Some(0xeceff4),
            bold_is_bright: false,
            cursor: 0xd8dee9,
            muted: 0x4c566a,
            primary: 0x88c0d0,
            terminal_selection: None,
            selected: Selected::default(),
            palette,
        }
    }
}
