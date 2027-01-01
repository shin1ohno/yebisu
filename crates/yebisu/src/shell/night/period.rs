//! Which stretch of time the report is about. "Last night" is the time the
//! owner was away: from the last touch or key before the longest recent
//! pause up to now. An app that merely stays on the screen is not in use, for
//! a connected host keeps the display lit all night (`keep_awake.rs`).
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use yebisu_recall::model::Moment;

const HOUR_MS: u64 = 3_600_000;
/// The report never reaches farther back on its own.
pub(crate) const MOST_MS: u64 = 24 * HOUR_MS;
/// A pause this long is being away; a coffee is not.
const AWAY_MS: u64 = 2 * HOUR_MS;
/// How often the last use is written down while the app is used.
const SAVE_EVERY_MS: u64 = 60_000;
const FILE: &str = "night-use.json";

/// What the owner can choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Period {
    #[default]
    LastNight,
    Hours(u8),
}

impl Period {
    pub(crate) const ALL: [Self; 4] = [
        Self::LastNight,
        Self::Hours(3),
        Self::Hours(12),
        Self::Hours(24),
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::LastNight => "Last night",
            Self::Hours(3) => "3 hours",
            Self::Hours(12) => "12 hours",
            Self::Hours(_) => "24 hours",
        }
    }

    pub(crate) fn bounds(self, used: &Use, now: Moment) -> (Moment, Moment) {
        let from = match self {
            Self::LastNight => used.left(now),
            Self::Hours(hours) => back(now, u64::from(hours) * HOUR_MS),
        };
        (from, now)
    }
}

fn back(now: Moment, ms: u64) -> Moment {
    Moment(now.0.saturating_sub(ms))
}

/// When the app was in use, as far as the report needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Use {
    last: Option<Moment>,
    /// The last time away: the use before it, and the one that ended it.
    away: Option<(Moment, Moment)>,
}

impl Use {
    /// A touch or a key at `now`. A clock set back starts over from there.
    pub(crate) fn touched(&mut self, now: Moment) {
        if let Some(last) = self.last
            && now.since(last) >= AWAY_MS
        {
            self.away = Some((last, now));
        }
        self.last = Some(now);
    }

    /// Since when nobody has looked: the start of the last time away, at most
    /// a day ago.
    pub(crate) fn left(&self, now: Moment) -> Moment {
        let day = back(now, MOST_MS);
        // Still away: a report asked for before the first touch.
        let going = self
            .last
            .filter(|last| now.since(*last) >= AWAY_MS)
            .map(|last| (last, now));
        match going.or(self.away) {
            Some((from, to)) if to > day && from <= now => from.max(day),
            _ => day,
        }
    }

    /// Whether `left` is a real absence and not only the limit of a day.
    pub(crate) fn knows(&self, now: Moment) -> bool {
        self.left(now) != back(now, MOST_MS)
    }

    fn json(self) -> Value {
        json!({
            "last": self.last.map(|at| at.0),
            "away": self.away.map(|(from, to)| [from.0, to.0]),
        })
    }

    fn read(value: &Value) -> Self {
        let moment = |value: &Value| value.as_u64().map(Moment);
        Self {
            last: value.get("last").and_then(moment),
            away: value.get("away").and_then(|pair| {
                Some((moment(pair.get(0)?)?, moment(pair.get(1)?)?)).filter(|(from, to)| from < to)
            }),
        }
    }

    /// What an earlier run of the app knew, before what this one saw.
    fn after(self, earlier: Self) -> Self {
        let mut joined = earlier;
        match self.away {
            Some(away) => {
                joined.away = Some(away);
                joined.last = self.last;
            }
            None => {
                if let Some(last) = self.last {
                    joined.touched(last);
                }
            }
        }
        joined
    }
}

/// The file with [`Use`]: two times and nothing else.
#[derive(Debug, Default)]
pub(crate) struct Diary {
    pub(crate) used: Use,
    root: Option<PathBuf>,
    loaded: bool,
    saved: Option<Moment>,
}

impl Diary {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            ..Self::default()
        }
    }

    /// The path to read once, off the UI thread.
    pub(crate) fn unread(&mut self) -> Option<PathBuf> {
        if std::mem::replace(&mut self.loaded, true) {
            return None;
        }
        self.root.clone()
    }

    pub(crate) fn loaded(&mut self, earlier: Use) {
        self.used = self.used.after(earlier);
    }

    /// Notes a use; returns what to write, off the UI thread, at most once a
    /// minute.
    pub(crate) fn touched(&mut self, now: Moment) -> Option<(PathBuf, Use)> {
        self.used.touched(now);
        let due = self
            .saved
            .is_none_or(|saved| now.0.abs_diff(saved.0) >= SAVE_EVERY_MS);
        if !due {
            return None;
        }
        self.saved = Some(now);
        Some((self.root.clone()?, self.used))
    }
}

pub(crate) fn load(root: &Path) -> Use {
    // A file that does not read is no file: the report then covers a day.
    std::fs::read(root.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .map(|value| Use::read(&value))
        .unwrap_or_default()
}

pub(crate) fn save(root: &Path, used: Use) -> std::io::Result<()> {
    let part = root.join(format!("{FILE}.part"));
    std::fs::write(&part, used.json().to_string())?;
    std::fs::rename(part, root.join(FILE))
}

#[cfg(test)]
#[path = "period_tests.rs"]
mod tests;
