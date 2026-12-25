//! Bytes a viewer types, as keys. The demo asks for bracketed paste only, so
//! every other key arrives in its plain form; one payload is one write of the
//! viewer, so an ESC at its end is the Esc key.

/// Where a bracketed paste ends.
const PASTE_END: &[u8] = b"\x1b[201~";
/// The most pasted bytes kept; the draft keeps less.
const MAX_PASTE: usize = 256 << 10;
/// The most keys taken from one payload.
const MAX_KEYS: usize = 4_096;
/// The longest parameter text of an escape sequence.
const MAX_PARAMS: usize = 64;

/// One thing a person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Text(String),
    Paste(String),
    Enter,
    /// A new line inside the text: Ctrl-J, or Option with Return.
    Newline,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Esc,
    /// Control with this lower-case letter.
    Ctrl(char),
}

/// Reads payloads, and keeps what the next one has to finish.
#[derive(Clone, Debug, Default)]
pub(super) struct Keys {
    /// An unfinished character, or the start of a paste's end mark.
    tail: Vec<u8>,
    /// What an open paste holds so far.
    paste: Option<Vec<u8>>,
}

impl Keys {
    /// The keys in `payload`, in order.
    pub(super) fn feed(&mut self, payload: &[u8]) -> Vec<Key> {
        let mut keys = Vec::new();
        // Esc or Ctrl-C alone ends a paste whose end mark never came.
        if matches!(payload, [0x1b | 0x03])
            && let Some(paste) = self.paste.take()
        {
            self.tail.clear();
            keys.push(Key::Paste(String::from_utf8_lossy(&paste).into_owned()));
            return keys;
        }
        let mut data = std::mem::take(&mut self.tail);
        data.extend_from_slice(payload);
        let mut rest = data.as_slice();
        while !rest.is_empty() && keys.len() < MAX_KEYS {
            rest = match self.paste.take() {
                Some(paste) => self.pasted(paste, rest, &mut keys),
                None => self.typed(rest, &mut keys),
            };
        }
        keys
    }

    /// Takes the bytes of an open paste, and returns what follows its end.
    fn pasted<'a>(&mut self, mut paste: Vec<u8>, data: &'a [u8], keys: &mut Vec<Key>) -> &'a [u8] {
        let end = data
            .windows(PASTE_END.len())
            .position(|window| window == PASTE_END);
        let (content, rest) = match end {
            Some(at) => (&data[..at], &data[at + PASTE_END.len()..]),
            None => {
                let open = (1..PASTE_END.len())
                    .rev()
                    .find(|&len| data.ends_with(&PASTE_END[..len]));
                let (content, tail) = data.split_at(data.len() - open.unwrap_or(0));
                self.tail = tail.to_vec();
                (content, &data[data.len()..])
            }
        };
        let room = MAX_PASTE.saturating_sub(paste.len());
        paste.extend_from_slice(&content[..content.len().min(room)]);
        if end.is_some() {
            keys.push(Key::Paste(String::from_utf8_lossy(&paste).into_owned()));
        } else {
            self.paste = Some(paste);
        }
        rest
    }

    /// Takes one key, and returns what follows it.
    fn typed<'a>(&mut self, data: &'a [u8], keys: &mut Vec<Key>) -> &'a [u8] {
        let (key, used) = match data {
            [] => return data,
            [0x1b, ..] => return self.escape(data, keys),
            [b'\r', b'\n', ..] => (Key::Enter, 2),
            [b'\r', ..] => (Key::Enter, 1),
            [b'\n', ..] => (Key::Newline, 1),
            [0x7f | 0x08, ..] => (Key::Backspace, 1),
            [byte @ 0x01..=0x1a, ..] => (Key::Ctrl(char::from(byte + 0x60)), 1),
            [0x00..=0x1f, ..] => return &data[1..],
            _ => return self.text(data, keys),
        };
        keys.push(key);
        &data[used..]
    }

    fn text<'a>(&mut self, data: &'a [u8], keys: &mut Vec<Key>) -> &'a [u8] {
        let end = data.iter().position(|byte| *byte < 0x20 || *byte == 0x7f);
        let (mut run, rest) = data.split_at(end.unwrap_or(data.len()));
        if rest.is_empty()
            && let Some(open) = unfinished(run)
        {
            self.tail = run[open..].to_vec();
            run = &run[..open];
        }
        if !run.is_empty() {
            let kept = &run[..run.len().min(MAX_PASTE)];
            keys.push(Key::Text(String::from_utf8_lossy(kept).into_owned()));
        }
        rest
    }

    fn escape<'a>(&mut self, data: &'a [u8], keys: &mut Vec<Key>) -> &'a [u8] {
        let (key, used) = match &data[1..] {
            // The oldest mouse report: the button and the place follow.
            [b'[', b'M', _, _, _, ..] => (None, 6),
            [b'[', sequence @ ..] => {
                let most = &sequence[..sequence.len().min(MAX_PARAMS)];
                let Some(len) = most.iter().position(|byte| !(0x20..0x40).contains(byte)) else {
                    // Not a sequence anyone sends: skip its parameters.
                    return &sequence[most.len()..];
                };
                if &sequence[..=len] == b"200~" {
                    self.paste = Some(Vec::new());
                    return &sequence[len + 1..];
                }
                (control(&sequence[..len], sequence[len]), len + 3)
            }
            [b'O', b'M', ..] => (Some(Key::Enter), 3),
            [b'O', last, ..] => (control(b"", *last), 3),
            [b'\r', b'\n', ..] => (Some(Key::Newline), 3),
            [b'\r' | b'\n', ..] => (Some(Key::Newline), 2),
            // Option with Backspace deletes a word.
            [0x7f | 0x08, ..] => (Some(Key::Ctrl('w')), 2),
            [] | [0x1b, ..] => (Some(Key::Esc), 1),
            // Option with another key does nothing here, but a letter that
            // Option made is text.
            [0x00..=b'~', ..] => (None, 2),
            _ => (None, 1),
        };
        keys.extend(key);
        &data[used..]
    }
}

/// The key of a control sequence; modifiers are not told apart, except that
/// a Return with one makes a new line.
fn control(params: &[u8], last: u8) -> Option<Key> {
    let mut parts = params.split(|byte| *byte == b';');
    let first = parts.next().unwrap_or_default();
    let modified = parts.next().is_some_and(|part| part != b"1");
    Some(match (last, first) {
        (b'A', _) => Key::Up,
        (b'B', _) => Key::Down,
        (b'C', _) => Key::Right,
        (b'D', _) => Key::Left,
        (b'H', _) | (b'~', b"1" | b"7") => Key::Home,
        (b'F', _) | (b'~', b"4" | b"8") => Key::End,
        (b'~', b"3") => Key::Delete,
        (b'u', b"13") if modified => Key::Newline,
        (b'u', b"13") => Key::Enter,
        (b'u', b"27") => Key::Esc,
        _ => return None,
    })
}

/// Where an unfinished last character of `bytes` starts.
fn unfinished(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().saturating_sub(4);
    let tail = bytes[last..].utf8_chunks().last()?.invalid();
    let open = !tail.is_empty()
        && std::str::from_utf8(tail).is_err_and(|error| error.error_len().is_none());
    open.then(|| bytes.len() - tail.len())
}
