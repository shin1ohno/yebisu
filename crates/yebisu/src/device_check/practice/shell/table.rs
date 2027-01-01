//! `returns`: a line reader that shows what Return and its relatives arrive as.
//! It asks for the kitty flags 1 and 4, as the written steps do with
//! `CSI > 5 u`: Return alone stays one byte, and with a modifier it is a
//! sequence of its own.
use super::super::line::shown;
use yebisu_check::event::Received;

pub(super) const ENTER: &str = "\x1b[>5u届いた形を表示します。Ctrl-C で終わります。\r\n> ";

/// What was typed since the last Return.
#[derive(Default)]
pub(super) struct Table {
    line: String,
}

impl Table {
    /// Shows one input; `true` once the reader ended.
    pub(super) fn input(
        &mut self,
        what: &Received,
        bytes: Option<&[u8]>,
        out: &mut String,
    ) -> bool {
        let chord = match what {
            Received::Text(text) => {
                self.line.push_str(text);
                out.push_str(&text.chars().map(shown).collect::<String>());
                return false;
            }
            Received::Key { chord, .. } => chord.as_str(),
            _ => "",
        };
        if chord == "ctrl-c" {
            out.push_str(super::REPORT_KEYS_OFF);
            out.push_str("\r\n");
            return true;
        }
        // Herdr 1 hands keys over by name; its daemon makes the bytes.
        let came = bytes.map_or_else(|| chord.to_owned(), spelled);
        out.push_str(&format!("\x1b[7m{came}\x1b[0m"));
        if chord == "enter" {
            let line = std::mem::take(&mut self.line);
            out.push_str(&format!("\r\n[{line}]\r\n> "));
        }
        false
    }
}

/// Bytes as the written steps spell them: `ESC [13;5u`, `\r`.
fn spelled(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut found = String::new();
    for c in text.chars() {
        match c {
            '\u{1b}' => found.push_str("ESC "),
            '\r' => found.push_str("\\r"),
            '\n' => found.push_str("\\n"),
            '\t' => found.push_str("\\t"),
            c => found.push_str(&shown(c)),
        }
    }
    found.trim_end().to_owned()
}
