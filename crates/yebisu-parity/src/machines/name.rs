//! Names from other computers, made safe to draw and to save.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The longest name yebisu saves for a host, in bytes.
const MAX_NAME_BYTES: usize = 128;

/// `text` without invisible characters, cut between two characters as a
/// person sees them; `fallback` when nothing visible is left.
pub(super) fn display(text: &str, fallback: &str) -> String {
    let visible: String = text
        .trim()
        .chars()
        .filter(|&c| !invisible(c))
        // Enough for any name that fits, so a huge one is not copied.
        .take(MAX_NAME_BYTES + 1)
        .collect();
    let mut name = String::new();
    for cluster in visible.trim().graphemes(true) {
        if name.len() + cluster.len() > MAX_NAME_BYTES {
            break;
        }
        name.push_str(cluster);
    }
    let name = name.trim_end();
    if name.width() == 0 {
        fallback.to_owned()
    } else {
        name.to_owned()
    }
}

/// Characters that draw nothing or turn the text around them. The joiner of
/// emoji (U+200D) and the emoji and text selectors stay.
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}
