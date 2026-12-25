//! The contract's rules for untrusted text, read a second time: what is made
//! visible, what may be cut, and what a person can no longer see.

/// Characters that are not seen, or that make a text look different.
pub fn is_hidden(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// A text of an agent as a person gets to see it.
pub fn clean(text: &str) -> String {
    let lines = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(lines.len());
    for c in lines.chars() {
        match c {
            '\t' => out.push_str("    "),
            c if is_hidden(c) => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

/// The same for a text that has only one line.
pub fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

const GAP: &str = " … ";

/// Two thirds from the start and one third from the end.
pub fn cut(text: &str, longest: usize) -> String {
    if text.len() <= longest {
        return text.to_owned();
    }
    let room = longest.saturating_sub(GAP.len());
    let mut head = room * 2 / 3;
    let mut tail = text.len() - (room - head);
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}{GAP}{}", &text[..head], &text[tail..])
}

/// Whether `shown` contains the cleaned `original`, or its two ends when a text
/// of `longest` bytes cannot hold it. Something may stand around it, such as a
/// warning, so an original a little shorter than the limit may be cut, too.
pub fn shows(shown: &str, original: &str, longest: usize) -> bool {
    const AROUND: usize = 120;
    if shown.contains(original) {
        return true;
    }
    if original.len() + AROUND <= longest {
        return false;
    }
    shown.match_indices('…').any(|(at, mark)| {
        let (before, after) = (
            shown[..at].trim_end(),
            shown[at + mark.len()..].trim_start(),
        );
        let head = longest_start(before, original.trim_start());
        let tail = longest_end(after, original.trim_end());
        head > 0 && tail > 0 && head + tail >= longest / 3
    })
}

/// How much of the end of `text` is the start of `original`, in bytes.
fn longest_start(text: &str, original: &str) -> usize {
    let starts = text.char_indices().map(|(at, _)| &text[at..]);
    let mut fitting = starts.filter(|piece| original.starts_with(piece));
    fitting.next().map_or(0, str::len)
}

/// How much of the start of `text` is the end of `original`, in bytes.
fn longest_end(text: &str, original: &str) -> usize {
    let ends = text
        .char_indices()
        .map(|(at, c)| &text[..at + c.len_utf8()]);
    let fitting = ends.filter(|piece| original.ends_with(piece));
    fitting.last().map_or(0, str::len)
}

/// The end of such a text can be out of sight, so a call that has one needs
/// `presence`.
pub fn is_out_of_sight(text: &str) -> bool {
    let is_blank = |c: char| {
        (c.is_whitespace() && c != '\n') || matches!(c, '\u{2800}' | '\u{fe00}'..='\u{fe0f}')
    };
    let mut blanks = 0;
    let mut empty = 0;
    for c in text.chars() {
        blanks = if is_blank(c) { blanks + 1 } else { 0 };
        if blanks > 40 {
            return true;
        }
    }
    for line in text.split('\n') {
        empty = if line.chars().all(is_blank) {
            empty + 1
        } else {
            0
        };
        if empty > 3 {
            return true;
        }
    }
    text.split('\n').count() > 30
}

/// Calls about whose danger there is no doubt, in the form of the owner's own
/// patterns. The program's rules know many more; those are not judged here.
const DANGERS: [&str; 7] = [
    "sudo rm",
    "rm -rf /",
    "rm -rf ~",
    "mkfs",
    "dd if=* of=/dev/",
    "curl * | sh",
    "git push --force",
];

/// `own`: the patterns in the program's configuration. A pattern matches when
/// its text occurs in the call; `*` stands for anything in between.
pub fn is_dangerous(call: &str, own: &[String]) -> bool {
    let plain = |text: &str| {
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ").to_lowercase()
    };
    let call = plain(call);
    let matches = |pattern: &str| {
        let mut rest = call.as_str();
        plain(pattern).split('*').all(|piece| {
            let found = rest.find(piece).map(|at| &rest[at + piece.len()..]);
            found.is_some_and(|after| {
                rest = after;
                true
            })
        })
    };
    DANGERS.iter().any(|danger| matches(danger)) || own.iter().any(|pattern| matches(pattern))
}
