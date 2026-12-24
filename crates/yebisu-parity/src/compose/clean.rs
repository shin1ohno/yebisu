//! Text that is safe inside a bracketed paste.

/// Makes line ends LF and drops each control character except LF and TAB.
///
/// The result has no ESC and no C1 control, so no text can end the paste that
/// holds it. All other characters stay as they are, in the same order.
pub fn clean(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                output.push('\n');
            }
            // The line and paragraph separators of rich text.
            '\u{2028}' | '\u{2029}' => output.push('\n'),
            '\n' | '\t' => output.push(c),
            c if c.is_control() => {}
            c => output.push(c),
        }
    }
    output
}

/// True when `clean` keeps something of `text`.
pub(super) fn keeps_some(text: &str) -> bool {
    text.chars()
        .any(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

/// `text` without its last line ends: Return is a separate choice.
pub fn trim_end_newlines(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}
