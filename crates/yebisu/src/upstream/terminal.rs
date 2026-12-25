// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal.rs at 398c132a06723a0cc1494842a34666d173ec0200
use crate::theme::Theme;
use gpui::{Bounds, KeyDownEvent, Keystroke, Pixels, Point, point, px, size};
use sheprd_client::protocol::{
    CellData, ClientKeyCode, ClientKeyKind, ClientPaneInputEvent, ClientSurfaceSize, CursorState,
    FrameData, PaneSurfaceFrame, PaneSurfacePane, SurfaceRect,
};
#[cfg(test)]
pub const BACKGROUND: u32 = 0x101419;
#[cfg(test)]
pub const FOREGROUND: u32 = 0xd8dee9;
pub const FONT_SIZE: f32 = 14.;
pub const CELL_HEIGHT: f32 = 20.;

pub(crate) const BOLD: u16 = 1;
pub(crate) const DIM: u16 = 1 << 1;
pub(crate) const ITALIC: u16 = 1 << 2;
pub(crate) const UNDERLINE: u16 = 1 << 3;
pub(crate) const REVERSED: u16 = 1 << 6;
pub(crate) const HIDDEN: u16 = 1 << 7;
pub(crate) const STRIKETHROUGH: u16 = 1 << 8;

pub(crate) fn popup_origin(
    frame: &FrameData,
    popup: &FrameData,
    cell_width: f32,
    cell_height: f32,
) -> Point<Pixels> {
    point(
        px((frame.width.saturating_sub(popup.width) as f32 * cell_width / 2.).floor()),
        px(frame.height.saturating_sub(popup.height) as f32 * cell_height / 2.),
    )
}

pub(crate) fn cursor_offset(
    cursor: &CursorState,
    cell_width: f32,
    cell_height: f32,
) -> Point<Pixels> {
    point(
        px(cursor.x as f32 * cell_width),
        px(cursor.y as f32 * cell_height),
    )
}

pub(crate) fn input_cursor_bounds(
    surface: Option<&PaneSurfaceFrame>,
    origin: Point<Pixels>,
    cell_width: f32,
    cell_height: f32,
) -> Bounds<Pixels> {
    let mut origin = origin;
    if let Some(surface) = surface {
        let frame = if let Some(popup) = &surface.popup {
            origin += popup_origin(&surface.frame, &popup.frame, cell_width, cell_height);
            &popup.frame
        } else {
            &surface.frame
        };
        if let Some(cursor) = &frame.cursor {
            origin += cursor_offset(cursor, cell_width, cell_height);
        }
    }
    Bounds::new(origin, size(px(cell_width), px(cell_height)))
}

/// Where input lands: the popup when one is open, otherwise the whole grid.
/// An IME composition and its candidate window stay inside this area.
pub(crate) fn input_area(
    surface: Option<&PaneSurfaceFrame>,
    grid: Bounds<Pixels>,
    cell_width: f32,
    cell_height: f32,
) -> Bounds<Pixels> {
    let Some((frame, popup)) =
        surface.and_then(|surface| Some((&surface.frame, surface.popup.as_ref()?)))
    else {
        return grid;
    };
    Bounds::new(
        grid.origin + popup_origin(frame, &popup.frame, cell_width, cell_height),
        size(
            px(f32::from(popup.frame.width) * cell_width),
            px(f32::from(popup.frame.height) * cell_height),
        ),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InputTarget {
    Pane(String),
    Popup(String),
}

pub fn color(value: u32, default: u32, theme: &Theme) -> u32 {
    match value >> 24 {
        0 => match value & 255 {
            1..=16 => theme.palette[((value & 255) - 1) as usize],
            _ => default,
        },
        1 => theme.palette[(value & 255) as usize],
        2 => value & 0xffffff,
        _ => default,
    }
}

/// Whether `cell` shows the theme's own background rather than a color its
/// program chose, even one equal to it.
pub(crate) fn on_default_background(cell: &CellData) -> bool {
    is_default(cell.bg) && cell.modifier & REVERSED == 0
}

fn is_default(value: u32) -> bool {
    match value >> 24 {
        0 => !(1..=16).contains(&(value & 255)),
        1 | 2 => false,
        _ => true,
    }
}

/// The bright variant of one of the first eight colours; others stay.
fn brightened(value: u32) -> u32 {
    match (value >> 24, value & 255) {
        (0, 1..=8) | (1, 0..=7) => value + 8,
        _ => value,
    }
}

/// The background `cell` shows.
pub(crate) fn cell_background(cell: &CellData, theme: &Theme) -> u32 {
    chosen_colors(cell, theme).1
}

/// The colours `cell` is drawn in: the program's own, except that text too
/// close to its background to read moves away from it. A hidden cell, and one
/// whose program chose the same colour twice, stay unreadable on purpose.
pub fn cell_colors(cell: &CellData, theme: &Theme) -> (u32, u32) {
    let (fg, bg) = chosen_colors(cell, theme);
    if concealed(cell, theme) || crate::terminal_contrast::is_drawing(&cell.symbol) {
        return (fg, bg);
    }
    (crate::terminal_contrast::readable(fg, bg), bg)
}

/// Whether the program of `cell` means its text not to be seen. The colours
/// are compared as chosen: dimming rounds the same colour to two. A 24-bit
/// text colour that is the theme's background is no coincidence, the program
/// asked for that background; an ANSI black on black is.
pub(crate) fn concealed(cell: &CellData, theme: &Theme) -> bool {
    let chosen = !is_default(cell.fg) && (!is_default(cell.bg) || cell.fg >> 24 == 2);
    cell.modifier & HIDDEN != 0
        || chosen
            && color(cell.fg, theme.foreground, theme) == color(cell.bg, theme.background, theme)
}

fn chosen_colors(cell: &CellData, theme: &Theme) -> (u32, u32) {
    let mut fg = match theme.bold {
        Some(bold) if cell.modifier & BOLD != 0 && is_default(cell.fg) => bold,
        _ if theme.bold_is_bright && cell.modifier & BOLD != 0 => {
            color(brightened(cell.fg), theme.foreground, theme)
        }
        _ => color(cell.fg, theme.foreground, theme),
    };
    let mut bg = color(cell.bg, theme.background, theme);
    if cell.modifier & REVERSED != 0 {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.modifier & DIM != 0 {
        fg = ((fg & 0xfefefe) >> 1) + ((bg & 0xfefefe) >> 1);
    }
    if cell.modifier & HIDDEN != 0 {
        fg = bg;
    }
    (fg, bg)
}

/// The fewest columns asked for: one column holds no wide character.
pub(crate) const LEAST_COLUMNS: u16 = 2;

pub fn viewport(width: f32, height: f32, cell_width: f32, cell_height: f32) -> ClientSurfaceSize {
    let cols = (width / cell_width.max(1.))
        .floor()
        .clamp(f32::from(LEAST_COLUMNS), 4096.) as u16;
    let rows = (height / cell_height.max(1.)).floor().clamp(1., 4096.) as u16;
    ClientSurfaceSize {
        cols,
        rows: rows.min((1_000_000 / u32::from(cols)) as u16),
    }
}

// Printable text belongs to EntityInputHandler, not key-down: this preserves
// keyboard layouts, dead keys and IME commits without double-sending characters.
// `alt_keys` claims Alt-modified characters as shortcuts instead; without it
// macOS Option-P commits `π` and the shortcut never reaches the pane.
pub fn key_input(event: &KeyDownEvent, alt_keys: bool) -> Option<ClientPaneInputEvent> {
    // Windows reports AltGr as Ctrl+Alt, and GPUI marks a keystroke whose
    // modifiers change the character it types as preferring character input.
    // A marked Ctrl+Alt keystroke with a character is AltGr typing, as `?` on
    // a Brazilian layout: claimed as a chord, Windows never delivers the
    // character. The mark alone is not enough, because GPUI also sets it on
    // every keystroke it replays after an unfinished multi-key binding.
    let modifiers = event.keystroke.modifiers;
    if event.prefer_character_input
        && modifiers.control
        && modifiers.alt
        && event.keystroke.key_char.is_some()
    {
        return None;
    }
    keystroke_input(&event.keystroke, event.is_held, alt_keys)
}
fn keystroke_input(
    keystroke: &Keystroke,
    is_held: bool,
    alt_keys: bool,
) -> Option<ClientPaneInputEvent> {
    key_code(keystroke, alt_keys).map(|code| ClientPaneInputEvent::Key {
        code,
        modifiers: u8::from(keystroke.modifiers.shift)
            | (u8::from(keystroke.modifiers.control) << 1)
            | (u8::from(keystroke.modifiers.alt) << 2),
        kind: if is_held {
            ClientKeyKind::Repeat
        } else {
            ClientKeyKind::Press
        },
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    })
}

/// Key presses sent while the daemon reported `ClientShellKeyboardReportAll`,
/// by GPUI key name, so a key-up releases exactly the key that was pressed even
/// when its modifiers were let go first. Bounded: a key-up lost to a focus
/// change must not grow it.
#[derive(Default)]
pub struct HeldKeys(Vec<(String, ClientPaneInputEvent)>);

impl HeldKeys {
    const LIMIT: usize = 16;

    /// Records a press about to be sent and marks it as tracking its release.
    /// Without report-all the press is returned unchanged and nothing is held.
    pub fn press(
        &mut self,
        key: &str,
        mut input: ClientPaneInputEvent,
        report_all: bool,
    ) -> ClientPaneInputEvent {
        self.forget(key);
        if !report_all {
            return input;
        }
        let ClientPaneInputEvent::Key { tracks_release, .. } = &mut input else {
            return input;
        };
        *tracks_release = true;
        let mut release = input.clone();
        if let ClientPaneInputEvent::Key {
            kind, repeat_count, ..
        } = &mut release
        {
            *kind = ClientKeyKind::Release;
            *repeat_count = 1;
        }
        if self.0.len() == Self::LIMIT {
            self.0.remove(0);
        }
        self.0.push((key.to_owned(), release));
        input
    }

    /// Drops a held key whose latest press went somewhere other than the pane.
    pub fn forget(&mut self, key: &str) {
        self.0.retain(|(held, _)| held != key);
    }

    /// The release for a key-up, if its press was sent while held.
    pub fn release(&mut self, key: &str) -> Option<ClientPaneInputEvent> {
        let index = self.0.iter().position(|(held, _)| held == key)?;
        Some(self.0.remove(index).1)
    }
}

fn key_code(key: &Keystroke, alt_keys: bool) -> Option<ClientKeyCode> {
    use ClientKeyCode::*;
    if key.modifiers.platform {
        return None;
    }
    Some(match key.key.as_str() {
        "enter" => Enter,
        "backspace" | "back" => Backspace,
        "escape" => Esc,
        "tab" if key.modifiers.shift => BackTab,
        "tab" => Tab,
        "up" => Up,
        "down" => Down,
        "left" => Left,
        "right" => Right,
        "home" => Home,
        "end" => End,
        "pageup" => PageUp,
        "pagedown" => PageDown,
        "delete" => Delete,
        "insert" => Insert,
        name if name.starts_with('f')
            && name[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            F(name[1..].parse().ok()?)
        }
        "space" if key.modifiers.control => Char(' '),
        name if key.modifiers.control && name.chars().count() == 1 => Char(name.chars().next()?),
        "space" if key.modifiers.alt && alt_keys => Char(' '),
        // GPUI reports Shift-letter as the lowercase key plus Shift; a shifted
        // symbol arrives as the symbol itself. Herdr expects the typed letter.
        name if key.modifiers.alt && alt_keys && name.chars().count() == 1 => {
            let ch = name.chars().next()?;
            Char(if key.modifiers.shift {
                ch.to_ascii_uppercase()
            } else {
                ch
            })
        }
        _ => return None,
    })
}

const MIN_THUMB: f32 = 24.;

/// A pane's scrollbar in grid pixels. The daemon draws it as cells, which
/// move the thumb a whole row per many lines; this places it to the pixel.
/// Painting and dragging share it so the thumb is where it is grabbed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Scrollbar {
    pub track: Bounds<Pixels>,
    pub thumb: Bounds<Pixels>,
    max: u64,
}

/// Where `pane`'s thumb runs: the daemon's bar column, or for a pane whose
/// daemon draws none (Herdr 2) its last column, the thumb over its cells.
pub(crate) fn scrollbar_track(pane: &PaneSurfacePane) -> Option<SurfaceRect> {
    pane.scroll?;
    pane.scrollbar_rect.or_else(|| {
        let rect = pane.inner_rect;
        (rect.width > 0).then(|| SurfaceRect {
            x: rect.x.saturating_add(rect.width - 1),
            width: 1,
            ..rect
        })
    })
}

impl Scrollbar {
    /// `pane`'s scrollbar along `scrollbar_track`.
    pub(crate) fn for_pane(
        pane: &PaneSurfacePane,
        cell_width: f32,
        cell_height: f32,
    ) -> Option<Self> {
        let (rect, scroll) = (scrollbar_track(pane)?, pane.scroll?);
        if scroll.max_offset_from_bottom == 0 || rect.height == 0 {
            return None;
        }
        let track = Bounds::new(
            point(
                px(f32::from(rect.x) * cell_width),
                px(f32::from(rect.y) * cell_height),
            ),
            size(
                px(f32::from(rect.width) * cell_width),
                px(f32::from(rect.height) * cell_height),
            ),
        );
        let height = f32::from(track.size.height);
        let max = scroll.max_offset_from_bottom as f32;
        let visible = scroll.viewport_rows as f32;
        let thumb = (height * visible / (max + visible))
            .max(MIN_THUMB)
            .min(height);
        let offset = scroll.offset_from_bottom.min(scroll.max_offset_from_bottom) as f32;
        let top = (height - thumb) * (1. - offset / max);
        Some(Self {
            track,
            thumb: Bounds::new(
                track.origin + point(px(0.), px(top)),
                size(track.size.width, px(thumb)),
            ),
            max: scroll.max_offset_from_bottom,
        })
    }

    /// The offset from the bottom that puts the thumb's top at `top`.
    pub(crate) fn offset_at(&self, top: f32) -> u64 {
        let travel = f32::from(self.track.size.height - self.thumb.size.height);
        if travel <= 0. {
            return 0;
        }
        let fraction = ((top - f32::from(self.track.top())) / travel).clamp(0., 1.);
        ((1. - fraction) * self.max as f32).round() as u64
    }
}

pub(crate) fn in_rect(rect: SurfaceRect, x: u16, y: u16) -> bool {
    x >= rect.x
        && y >= rect.y
        && u32::from(x) < u32::from(rect.x) + u32::from(rect.width)
        && u32::from(y) < u32::from(rect.y) + u32::from(rect.height)
}
