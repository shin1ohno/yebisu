//! A printed text as the cells of a pane.

/// One character as the terminal draws it, in its columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::checks) struct Glyph {
    pub(in crate::checks) text: String,
    pub(in crate::checks) column: u16,
    pub(in crate::checks) width: u16,
}

impl Glyph {
    pub(in crate::checks) fn last(&self) -> u16 {
        self.column + self.width.saturating_sub(1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::checks) struct Row {
    pub(in crate::checks) glyphs: Vec<Glyph>,
    /// The line goes on in the next row.
    pub(in crate::checks) wrapped: bool,
}

/// Lays `block` out in a pane that is `columns` wide.
pub(in crate::checks) fn rows(block: &str, columns: u16) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in block.trim_end_matches('\n').split('\n') {
        let mut row = Row::default();
        let mut column = 0;
        for (text, width) in clusters(line) {
            if column + width > columns && column > 0 {
                row.wrapped = true;
                rows.push(std::mem::take(&mut row));
                column = 0;
            }
            row.glyphs.push(Glyph {
                text,
                column,
                width,
            });
            column += width;
        }
        rows.push(row);
    }
    rows
}

/// The characters of `line` with what belongs to them, and their columns. A
/// terminal counts each part of a joined emoji by itself (`👩` and `💻` take two
/// columns each), and no sign after a character makes it wider.
fn clusters(line: &str) -> Vec<(String, u16)> {
    let mut all: Vec<(String, u16)> = Vec::new();
    let mut joined = false;
    let mut flag = false;
    for char in line.chars() {
        let half_flag = matches!(char, '\u{1f1e6}'..='\u{1f1ff}');
        let second_half = flag && half_flag;
        let belongs = joined || joins(char) || second_half;
        let width = if is_wide(char) { 2 } else { 1 };
        match all.last_mut().filter(|_| belongs) {
            Some((text, columns)) => {
                text.push(char);
                let tone = matches!(char, '\u{1f3fb}'..='\u{1f3ff}');
                if tone || joined && !joins(char) {
                    *columns += width;
                }
            }
            None => all.push((char.to_string(), width)),
        }
        joined = char == '\u{200d}';
        flag = half_flag && !flag;
    }
    all
}

/// Belongs to the character before it.
fn joins(char: char) -> bool {
    matches!(char,
        '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{300}'..='\u{36f}' | '\u{3099}'..='\u{309a}'
        | '\u{1f3fb}'..='\u{1f3ff}' | '\u{20d0}'..='\u{20ff}' | '\u{e0020}'..='\u{e007f}')
}

/// East Asian Wide and the emoji that are emoji by themselves.
fn is_wide(char: char) -> bool {
    matches!(char,
        '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{303e}' | '\u{3041}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{a4cf}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}' | '\u{ff01}'..='\u{ff60}'
        | '\u{ffe0}'..='\u{ffe6}' | '\u{1f1e6}'..='\u{1f1ff}' | '\u{1f300}'..='\u{1f64f}'
        | '\u{1f680}'..='\u{1f6ff}' | '\u{1f7e0}'..='\u{1f7eb}' | '\u{1f900}'..='\u{1faff}'
        | '\u{20000}'..='\u{3fffd}'
        | '⌚'..='⌛' | '⏩'..='⏬' | '⏰' | '⏳' | '◽'..='◾' | '☔'..='☕' | '♈'..='♓' | '♿' | '⚓'
        | '⚡' | '⚪'..='⚫' | '⚽'..='⚾' | '⛄'..='⛅' | '⛎' | '⛔' | '⛪' | '⛲'..='⛳' | '⛵' | '⛺'
        | '⛽' | '✅' | '✊'..='✋' | '✨' | '❌' | '❎' | '❓'..='❕' | '❗' | '➕'..='➗' | '➰' | '➿'
        | '⬛'..='⬜' | '⭐' | '⭕')
}
