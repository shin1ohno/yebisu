//! A toast's colours. Its edge tells the kind and stays visible on every
//! terminal background, a light one too (herdr-app #1808).
use crate::{app::Smoke, shell::style::color, theme::Theme};
use sheprd_client::protocol::SemanticNotificationKind as Kind;

/// WCAG's least contrast for a shape that carries meaning.
const EDGE_CONTRAST: f64 = 3.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ToastStyle {
    pub(crate) fill: u32,
    pub(crate) edge: u32,
}

/// The style of a toast over `theme`'s terminal; no kind is the status line.
pub(crate) fn toast_style(kind: Option<Kind>, theme: &Theme) -> ToastStyle {
    let ink = match kind {
        Some(Kind::NeedsAttention) => color::YELLOW,
        Some(Kind::Finished) => color::GREEN,
        Some(Kind::UpdateInstalled | Kind::Custom) => color::ACCENT,
        None => color::MUTED,
    };
    ToastStyle {
        fill: color::RAISED,
        edge: visible(ink, theme.background),
    }
}

/// `ink`, moved towards black or white until it stands out from `ground`.
fn visible(ink: u32, ground: u32) -> u32 {
    let end = if contrast(0, ground) > contrast(0xffffff, ground) {
        0
    } else {
        0xffffff
    };
    (0..=10)
        .map(|step| mix(ink, end, step))
        .find(|shade| contrast(*shade, ground) >= EDGE_CONTRAST)
        .unwrap_or(end)
}

/// `step` tenths of the way from `from` to `to`.
fn mix(from: u32, to: u32, step: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |rgb, shift| {
        let part = |colour: u32| (colour >> shift) & 0xff;
        rgb | (((part(from) * (10 - step) + part(to) * step) / 10) << shift)
    })
}

/// The WCAG contrast ratio of two `0xRRGGBB` colours.
pub(crate) fn contrast(a: u32, b: u32) -> f64 {
    let luminance = |rgb: u32| {
        let channel = |shift: u32| {
            let value = f64::from((rgb >> shift) & 0xff) / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Smoke {
    /// `toast_style` over the terminal theme in use.
    pub(crate) fn toast_style(&self, kind: Option<Kind>) -> ToastStyle {
        toast_style(kind, &Theme::from_palette(self.local_theme))
    }
}
