//! Values that another row names: below a label, in the column of a table,
//! after the command that made them, in a Secret of Kubernetes.

use super::{
    boxes::cells,
    clean::{self, Clean, Question},
    page::Page,
    shape,
    t1::{is_mixed, is_no_remark},
};
use std::ops::Range;

/// Rows with one of these are looked at.
pub(super) const ANCHORS: &[&str] = &[
    // keep-sorted start
    "/dev/random",
    "/dev/urandom",
    "access key",
    "access_key",
    "akia",
    "api key",
    "api-key",
    "api_key",
    "apikey",
    "asia",
    "data:",
    "genkey",
    "genpsk",
    "openssl rand",
    "passphrase",
    "passw",
    "private key",
    "pwgen",
    "secret",
    "token",
    "キー",
    "トークン",
    "パスフレーズ",
    "パスワード",
    "合言葉",
    "秘密鍵",
    // keep-sorted end
];

/// How a row ends that names the value below it.
const LABELS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "secret",
    "token",
    "api key",
    "api-key",
    "api_key",
    "apikey",
    "access key",
    "access_key",
    "accesskey",
    "secret key",
    "secret_key",
    "private key",
    "private_key",
    "privatekey",
    "auth key",
    "パスワード",
    "パスフレーズ",
    "合言葉",
    "キー",
    "トークン",
    "秘密鍵",
];

/// Programs that print nothing but secrets.
const MAKERS: &[&str] = &[
    "openssl rand",
    "pwgen",
    "wg genkey",
    "wg genpsk",
    "/dev/urandom",
    "/dev/random",
    "token_hex",
    "token_urlsafe",
];

/// Rows of a table, a list or a Secret that are followed.
const MAX_ROWS: usize = 64;

struct Rows<'a> {
    page: &'a Page,
    found: &'a mut Vec<Range<usize>>,
}

/// Adds the values that the rows `named`, which have an anchor, give away.
pub(super) fn find(page: &Page, named: &[usize], clean: &mut Clean, found: &mut Vec<Range<usize>>) {
    let mut rows = Rows { page, found };
    let mut done = 0;
    for row in named {
        // Rows inside the last table are its values.
        if *row < done {
            continue;
        }
        let key = page.key_of(&(*row..*row + 1));
        let key = key.map(|key| clean::key(Question::Names, key, 0));
        if key.is_some_and(|key| clean.has(key)) {
            continue;
        }
        if !names_anything(rows.text(*row)) {
            if let Some(key) = key {
                clean.add(key);
            }
            continue;
        }
        rows.below_label(*row);
        rows.after_maker(*row);
        rows.after_id(*row);
        done = rows.secret_of_kubernetes(*row).max(rows.column(*row));
    }
}

/// Whether one of the ways below finds a reason in `text`, the row itself, to
/// look at other rows.
fn names_anything(text: &str) -> bool {
    let cells = cells(text);
    let mut cells = cells.iter().map(|cell| &text[cell.bytes.clone()]);
    cells.any(|cell| names_what_follows(cell) || is_label(cell))
        || MAKERS.iter().any(|maker| text.contains(maker))
        || ["AKIA", "ASIA"].iter().any(|id| text.contains(id))
        || matches!(text.trim(), "data:" | "stringData:")
}

fn is_label(text: &str) -> bool {
    let text = text.trim_matches(['"', '\'', '`', '*', ' ', '　']);
    let lower = text.to_lowercase();
    text.chars().count() <= 48 && LABELS.iter().any(|label| lower.ends_with(label))
}

/// `Your new password is:`, `password: |`, `パスワードは次の通り：`.
fn names_what_follows(text: &str) -> bool {
    let text = text.trim_end();
    let text = text
        .strip_suffix(['|', '>'])
        .or_else(|| text.strip_suffix("|-"))
        .map_or(text, str::trim_end);
    let Some(text) = text.strip_suffix([':', '：', '=']) else {
        return false;
    };
    let text = text
        .trim_end()
        .trim_end_matches(" is")
        .trim_end_matches(" is as follows");
    let start = text.len() - text.len().min(60);
    let text = &text[text.ceil_char_boundary(start)..];
    let japanese = [
        "パスワード",
        "パスフレーズ",
        "合言葉",
        "トークン",
        "APIキー",
        "秘密鍵",
    ];
    is_label(
        text.rsplit(['　', ',', '.', '、', '。'])
            .next()
            .unwrap_or(text),
    ) || japanese.iter().any(|label| {
        let rest = text.rfind(label).map(|at| &text[at + label.len()..]);
        rest.is_some_and(|rest| rest.chars().count() <= 14 && !rest.contains(' '))
    })
}

impl Rows<'_> {
    fn text(&self, row: usize) -> &str {
        self.page
            .rows
            .get(row)
            .map_or("", |row| &self.page.text[row.range()])
    }

    fn start(&self, row: usize) -> usize {
        self.page.rows.get(row).map_or(0, |row| row.start)
    }

    /// Takes the only word in `part` of the text of `row` if it looks like a
    /// value.
    fn take(&mut self, row: usize, part: Range<usize>) -> bool {
        let text = self.text(row);
        let quotes = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '「' | '」');
        let value = text[part.clone()].trim_start_matches(quotes);
        let start = part.end - value.len();
        let value = value.trim_end_matches(quotes);
        let range = start..start + value.len();
        // `DB_PASSWORD` in a table of secrets is the name of one.
        let is_name = value.contains('_')
            && value
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
        if is_name
            || value.contains(char::is_whitespace)
            || value.ends_with(':')
            || !is_no_remark(text, &range)
            || !is_mixed(text, &range)
        {
            return false;
        }
        let shift = self.start(row);
        self.found.push(shift + range.start..shift + range.end);
        true
    }

    fn below_label(&mut self, row: usize) {
        for cell in cells(self.text(row)) {
            if !names_what_follows(&self.text(row)[cell.bytes.clone()]) {
                continue;
            }
            // A blank row can lie between them.
            for below in [row + 1, row + 2] {
                let under = cells(self.text(below));
                if under.is_empty() {
                    continue;
                }
                let near = under
                    .into_iter()
                    .find(|under| under.start < cell.end && cell.start < under.end + 8);
                if let Some(under) = near {
                    self.take(below, under.bytes);
                }
                break;
            }
        }
    }

    /// The column below a head that is a label. The answer is the first row
    /// that is no part of the table.
    fn column(&mut self, row: usize) -> usize {
        let heads = cells(self.text(row));
        let framed = self.text(row).contains(['|', '│', '┃', '║']);
        if heads.len() < 2 && !framed {
            return 0;
        }
        let mut end = row + 1;
        for (index, head) in heads.iter().enumerate() {
            if !is_label(&self.text(row)[head.bytes.clone()]) {
                continue;
            }
            let from = index.checked_sub(1).map_or(0, |before| heads[before].end);
            let to = heads.get(index + 1).map_or(usize::MAX, |next| next.start);
            for below in row + 1..(row + MAX_ROWS).min(self.page.rows.len()) {
                let under = cells(self.text(below));
                if under.is_empty() {
                    break;
                }
                let inside = under
                    .into_iter()
                    .find(|cell| cell.start >= from && cell.start < to);
                if let Some(cell) = inside
                    && self.take(below, cell.bytes)
                {
                    end = end.max(below + 1);
                }
            }
        }
        end
    }

    /// What `openssl rand` and `pwgen` print is a secret whatever it looks
    /// like: every word until something else comes.
    fn after_maker(&mut self, row: usize) {
        let command = self.text(row);
        if !MAKERS.iter().any(|maker| command.contains(maker)) || command.contains([';', '>']) {
            return;
        }
        for below in row + 1..(row + MAX_ROWS).min(self.page.rows.len()) {
            let text = self.text(below).trim_end();
            let whole = |word: &str| {
                word.len() >= 8
                    && word.bytes().all(|byte| byte.is_ascii_graphic())
                    && !word.contains("://")
                    && !word.starts_with(['/', '-', '#'])
                    && word.bytes().any(|byte| !byte.is_ascii_lowercase())
            };
            let ends = |word: &str| word.ends_with('=') && word.len() >= 2;
            let mut words = text.split_ascii_whitespace();
            if text.is_empty() || !words.all(|word| whole(word) || ends(word)) {
                break;
            }
            let start = self.start(below);
            let end = start + text.len();
            let blanks = text.len() - text.trim_start().len();
            self.found.push(start + blanks..end);
        }
    }

    /// The secret half of an AWS key alone on the next row.
    fn after_id(&mut self, row: usize) {
        let id = self.text(row).trim();
        let id = id
            .rsplit([' ', '=', ':', '"'])
            .find(|part| !part.is_empty());
        let is_id = id
            .is_some_and(|id| id.len() == 20 && (id.starts_with("AKIA") || id.starts_with("ASIA")));
        let text = self.text(row + 1);
        let key = text.trim();
        if is_id
            && key.len() == 40
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+/".contains(&byte))
        {
            let start = self.start(row + 1) + text.len() - text.trim_start().len();
            self.found.push(start..start + 40);
        }
    }

    /// Values below `data:` that are base64 of something, and all values below
    /// `stringData:`. The answer is the first row after them.
    fn secret_of_kubernetes(&mut self, row: usize) -> usize {
        let indent = |text: &str| text.len() - text.trim_start().len();
        let head = self.text(row);
        let (margin, name) = (indent(head), head.trim());
        let plain = name == "stringData:";
        if !plain && name != "data:" {
            return 0;
        }
        for below in row + 1..(row + MAX_ROWS).min(self.page.rows.len()) {
            let text = self.text(below).trim_end();
            let (Some((_, value)), true) = (text.split_once(": "), indent(text) > margin) else {
                return below;
            };
            let value = value.trim_matches([' ', '"', '\'']);
            let is_secret = value.len() >= 4
                && (plain || shape::decoded(value).is_some() || shape::is_random(value));
            if is_secret && let Some(at) = text.rfind(value) {
                let start = self.start(below) + at;
                self.found.push(start..start + value.len());
            }
        }
        row + 1
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
