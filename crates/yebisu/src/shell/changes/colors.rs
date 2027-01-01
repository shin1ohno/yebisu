//! The diff's colours (issue 61), taken from the chosen terminal theme and
//! moved only as far as reading them needs: a changed row stands out from the
//! ground and from the other kind, and all text on it reads. Any theme can be
//! imported, so this holds for every ground, not only for the app's own.
use super::{diff::Kind, syntax::Token};
use crate::{shell::style::color, terminal_contrast::ratio as contrast, theme::Theme};

/// The least contrast of a changed row with the ground, and between an added
/// and a removed row.
pub(super) const ROW: f32 = 1.3;
/// The least contrast of a chosen row with the same row before.
pub(super) const CHOSEN: f32 = 1.5;
/// The least contrast of text with its row (WCAG AA).
pub(super) const TEXT: f32 = 4.5;
const STEPS: u32 = 64;

/// One kind of row: its ground and the inks that read on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) ground: u32,
    pub(crate) text: u32,
    /// Line numbers, places and notes.
    pub(crate) quiet: u32,
    keyword: u32,
    string: u32,
    number: u32,
    comment: u32,
}

impl Row {
    fn new(ground: u32, theme: &Theme) -> Self {
        let quiet = ink(theme.muted, ground);
        let mut used = vec![ink(theme.foreground, ground)];
        // The theme's own magenta, cyan and yellow; the next colour when it
        // draws two of them alike.
        let mut pick = |wanted: usize| {
            let own = ink(theme.palette[wanted], ground);
            let color = [5, 3, 6, 4, 2, 1]
                .into_iter()
                .map(|index| ink(theme.palette[index], ground))
                .chain([0xb48ead, 0xebcb8b, 0x88c0d0].map(|color| ink(color, ground)))
                .find(|color| !used.contains(color));
            let color = if used.contains(&own) {
                color.unwrap_or(own)
            } else {
                own
            };
            used.push(color);
            color
        };
        Self {
            ground,
            keyword: pick(5),
            string: pick(6),
            number: pick(3),
            comment: quiet,
            quiet,
            text: ink(theme.foreground, ground),
        }
    }

    pub(crate) fn token(&self, token: Token) -> u32 {
        match token {
            Token::Comment => self.comment,
            Token::Keyword => self.keyword,
            Token::Number => self.number,
            Token::String => self.string,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    pub(crate) plain: Row,
    added: Row,
    removed: Row,
}

impl Colors {
    pub(crate) fn new(theme: &Theme) -> Self {
        let ground = theme.background;
        let removed = tint(ground, theme.palette[1], |color| {
            contrast(color, ground) >= ROW
        });
        let added = tint(ground, theme.palette[2], |color| {
            contrast(color, ground) >= ROW && contrast(color, removed) >= ROW
        });
        Self {
            plain: Row::new(ground, theme),
            added: Row::new(added, theme),
            removed: Row::new(removed, theme),
        }
    }

    /// The same rows once a person chose them to be copied.
    pub(crate) fn selected(&self, theme: &Theme) -> Self {
        let row = |row: &Row| {
            let ground = tint(row.ground, color::ACCENT, |color| {
                contrast(color, row.ground) >= CHOSEN
            });
            Row::new(ground, theme)
        };
        Self {
            plain: row(&self.plain),
            added: row(&self.added),
            removed: row(&self.removed),
        }
    }

    pub(crate) fn row(&self, kind: Kind) -> &Row {
        match kind {
            Kind::Added => &self.added,
            Kind::Removed => &self.removed,
            Kind::Context | Kind::Hunk | Kind::Note => &self.plain,
        }
    }
}

/// `color`, moved toward black or white until it reads on `ground`.
pub(super) fn ink(color: u32, ground: u32) -> u32 {
    let end = opposite(ground);
    (0..=STEPS)
        .map(|step| mix(color, end, step))
        .find(|ink| contrast(*ink, ground) >= TEXT)
        .unwrap_or(end)
}

/// The least of `hue` over `ground` that is `enough`; past the full hue it
/// goes on toward black or white, which always is.
fn tint(ground: u32, hue: u32, enough: impl Fn(u32) -> bool) -> u32 {
    let end = opposite(ground);
    let toward_hue = (1..=STEPS).map(|step| mix(ground, hue, step));
    let past_hue = (1..=STEPS).map(|step| mix(hue, end, step));
    toward_hue
        .chain(past_hue)
        .find(|color| enough(*color))
        .unwrap_or(end)
}

/// Black or white, whichever reads better on `ground`: at least 4.58:1.
fn opposite(ground: u32) -> u32 {
    if contrast(0xffffff, ground) >= contrast(0, ground) {
        0xffffff
    } else {
        0
    }
}

fn mix(from: u32, to: u32, step: u32) -> u32 {
    let channel = |shift: u32| {
        let (from, to) = ((from >> shift) & 0xff, (to >> shift) & 0xff);
        ((from * (STEPS - step) + to * step + STEPS / 2) / STEPS) << shift
    };
    channel(16) | channel(8) | channel(0)
}
