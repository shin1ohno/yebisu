//! The one rule for the letters in a text of the host. The person decides from
//! such texts, so nothing in them may hide, and none may turn what stands around
//! it. Names of files, commands, addresses and sentences all ask here, so a letter
//! that is known in one of them is known in all.
use unicode_width::UnicodeWidthChar as _;

/// What stands for a letter that nobody would see, or that moves others.
pub(crate) const MARK: char = '\u{fffd}';
/// Makes one sign of two.
const JOINER: char = '\u{200d}';
/// Asks for the colours of a sign.
const COLOURS: char = '\u{fe0f}';
/// The frame around a figure.
const KEYCAP: char = '\u{20e3}';
/// Takes no place, and what stands beside it follows the line from left to right.
const LEFT_TO_RIGHT: char = '\u{200e}';
/// Letters without a width on one that has some. Written languages need up to
/// four; a heap of them covers the lines around it, and has no end for a list
/// that goes by width.
const MOST_PILED: usize = 5;

/// Turns the letters around it: `gnp.exe` can look like `exe.png`.
const fn reorders(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// What Unicode asks programs to show nothing for (`Default_Ignorable_Code_Point`),
/// other signs for programs only, and numbers that are no letters.
const fn is_ignored(c: char) -> bool {
    let is_listed = matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fdd0}'..='\u{fdef}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{13430}'..='\u{1343f}'
        | '\u{16fe4}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}');
    is_listed || c as u32 & 0xfffe == 0xfffe
}

/// Looks like a space and is none. The wide one of Japanese is seen as what it is.
fn is_odd_space(c: char) -> bool {
    c == '\u{2800}' || (c.is_whitespace() && !matches!(c, ' ' | '\u{3000}'))
}

/// Nobody sees it, or not where it stands.
pub(crate) fn is_hidden(c: char) -> bool {
    c.is_control() || reorders(c) || is_ignored(c) || is_odd_space(c)
}

/// A sign that can have colours and be joined with others.
const fn is_sign(c: char) -> bool {
    matches!(c, '©' | '®' | '‼' | '⁉' | '™' | '\u{2190}'..='\u{27ff}' | '\u{2900}'..='\u{2bff}'
        | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1fbff}')
}

/// The text with a mark for every letter that hides, turns others or is one too
/// many on a heap. What holds a sign of several together stays, where it does.
pub(crate) fn marked(text: &str) -> String {
    #[derive(PartialEq)]
    enum Before {
        Sign,
        Coloured,
        Other,
    }
    let mut out = String::with_capacity(text.len());
    let (mut before, mut piled) = (Before::Other, 0);
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let next = letters.peek().copied();
        let is_used = match letter {
            JOINER => before != Before::Other && next.is_some_and(is_sign),
            COLOURS => before == Before::Sign || next == Some(KEYCAP),
            _ => false,
        };
        piled = if letter.width() == Some(0) {
            piled + 1
        } else {
            0
        };
        let is_odd = is_hidden(letter) && !is_used || piled > MOST_PILED;
        if is_odd {
            piled = 0;
        }
        out.push(if is_odd { MARK } else { letter });
        before = match letter {
            COLOURS if is_used => Before::Coloured,
            _ if is_sign(letter) => Before::Sign,
            _ => Before::Other,
        };
    }
    out
}

/// The same for a line of a text, whose tabs are no fault.
pub(crate) fn marked_line(line: &str) -> String {
    let mut parts = line.split('\t').map(marked);
    let first = parts.next().unwrap_or_default();
    parts.fold(first, |line, part| line + "\t" + &part)
}

/// A letter of a script that runs from right to left, or a figure of one.
const fn turns(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// A command, a path or a name that is read from its first letter to its last,
/// whatever is in it. The system takes the direction of a line from its first
/// letter and lets what has none follow its neighbours, so what runs could stand
/// behind the `#` of a comment. Words of a script from right to left are turned in
/// themselves only.
///
/// For the screen: it has letters that the text has not.
pub(crate) fn in_order(line: &str) -> String {
    if !line.contains(turns) {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() * 2);
    out.push(LEFT_TO_RIGHT);
    let mut is_inside = false;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        // Two words of it are one piece, and a point stays on its letter.
        let goes_on = letter.width() == Some(0)
            || letter == ' ' && letters.peek().is_some_and(|next| turns(*next));
        let was_inside = is_inside;
        is_inside = turns(letter) || is_inside && goes_on;
        if was_inside && !is_inside {
            out.push(LEFT_TO_RIGHT);
        }
        out.push(letter);
    }
    if is_inside {
        out.push(LEFT_TO_RIGHT);
    }
    out
}

#[cfg(test)]
#[path = "letters_tests.rs"]
mod tests;
