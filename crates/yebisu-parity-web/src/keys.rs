//! The key bar: presses, and its editor.
use crate::Play;
use yebisu_parity::key_rows::{Chord, Edit, Effect, Entry, KeyRows, Mods, Surface, Zone, press};

/// The page's numbers for the two keys that have no id of their own.
pub(crate) const ARROWS: u32 = 1_000_000;
/// See [`ARROWS`].
pub(crate) const MORE: u32 = 1_000_001;
/// The surface that the page draws.
pub(crate) const SURFACE: Surface = Surface::Row;

/// The page's number of an entry.
pub(crate) fn number(entry: Entry) -> u32 {
    match entry {
        Entry::Builtin(id) | Entry::Custom(id) => id,
        Entry::Arrows => ARROWS,
        Entry::More => MORE,
    }
}

/// What a legacy terminal gets for a chord: the bytes of xterm.
fn encode(chord: &Chord) -> Option<Vec<u8>> {
    if let Some(typed) = chord.typed() {
        return Some(typed.into_bytes());
    }
    let mods = chord.mods();
    if mods.cmd {
        return None;
    }
    let number = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let csi = |end: char| match number {
        1 => format!("\x1b[{end}"),
        _ => format!("\x1b[1;{number}{end}"),
    };
    let tilde = |code: u8| match number {
        1 => format!("\x1b[{code}~"),
        _ => format!("\x1b[{code};{number}~"),
    };
    let text = match chord.key() {
        "enter" => "\r".into(),
        "escape" => "\x1b".into(),
        "tab" if mods.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "backspace" => "\x7f".into(),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "delete" => tilde(3),
        "insert" => tilde(2),
        key => {
            let one = key.bytes().next().filter(|_| key.len() == 1)?;
            let byte = if mods.ctrl { one & 0x1f } else { one };
            let mut bytes = Vec::from(if mods.alt { &b"\x1b"[..] } else { b"" });
            bytes.push(byte);
            return Some(bytes);
        }
    };
    Some(text.into_bytes())
}

impl Play {
    /// Sends one key with modifiers to the focused terminal.
    pub(crate) fn chord(&mut self, key: &str, mods: Mods) {
        let bytes = Chord::new(key, mods).ok().and_then(|chord| encode(&chord));
        if let Some(bytes) = bytes {
            let pane = self.pane.clone();
            self.send(&pane, &bytes);
        }
    }

    pub(crate) fn press_named(&mut self, key: &str) {
        let latch = std::mem::replace(&mut self.latch, Mods::NONE);
        self.chord(key, latch);
    }

    pub(crate) fn press_key(&mut self, id: &str) {
        let Ok(id) = id.parse() else { return };
        let press = press(&self.keys, id, self.latch, false);
        self.latch = press.latch;
        let pane = self.pane.clone();
        for effect in press.effects {
            match effect {
                Effect::Key(chord) => {
                    if let Some(bytes) = encode(&chord) {
                        self.send(&pane, &bytes);
                    }
                }
                Effect::Commit(text) => {
                    self.send(&pane, text.as_str().as_bytes());
                }
                Effect::Paste(text) => {
                    self.send(
                        &pane,
                        format!("\x1b[200~{}\x1b[201~", text.as_str()).as_bytes(),
                    );
                }
                Effect::Enter => {
                    self.send(&pane, b"\r");
                }
                Effect::Prefix => {
                    self.send(&pane, b"\x02");
                }
                Effect::Compose => self.compose_tap("compose:open"),
                Effect::EditKeys => self.key_editor = true,
                Effect::CommandChord(_) | Effect::SystemPaste | Effect::Hide => {
                    self.notice = "This key works only in the iPad app".into();
                }
            }
        }
    }

    fn entry(&self, number: u32) -> Option<Entry> {
        let mut entries = self.keys.entries(SURFACE, Zone::Keys);
        entries.extend(self.keys.available(SURFACE));
        entries
            .into_iter()
            .find(|entry| self::number(*entry) == number)
    }

    pub(crate) fn edit_keys(&mut self, what: &str) {
        let (verb, id) = what.split_once(':').unwrap_or((what, ""));
        let entry = id.parse().ok().and_then(|id| self.entry(id));
        let keys = self.keys.entries(SURFACE, Zone::Keys);
        let at = entry.and_then(|entry| keys.iter().position(|key| *key == entry));
        let (surface, zone) = (SURFACE, Zone::Keys);
        let edit = match (verb, entry, at) {
            ("edit", ..) => return self.key_editor = true,
            ("done", ..) => return self.key_editor = false,
            ("reset", ..) => Edit::ResetSurface(surface),
            ("add", Some(entry), None) => Edit::Insert {
                surface,
                entry,
                zone,
                index: keys.len(),
            },
            ("remove", Some(entry), Some(_)) => Edit::Remove { surface, entry },
            ("left", Some(entry), Some(at)) => Edit::Move {
                surface,
                entry,
                zone,
                index: at.saturating_sub(1),
            },
            ("right", Some(entry), Some(at)) => Edit::Move {
                surface,
                entry,
                zone,
                index: at + 1,
            },
            _ => return,
        };
        if let Err(error) = self.keys.apply(edit) {
            self.notice = error.to_string();
        }
    }

    /// Whether another key fits on the surface.
    pub(crate) fn keys_full(keys: &KeyRows) -> bool {
        keys.entries(SURFACE, Zone::Keys).len() >= keys.limit(SURFACE, Zone::Keys)
    }
}
