//! The text of a field or a composition, and what each field of 2c5fd08 does
//! with an edit. Ranges are UTF-16, as UIKit gives them.
use std::ops::Range;

/// input.rs:8-66, unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Input {
    pub text: String,
    pub marked: Option<Range<usize>>,
    pub selected: Range<usize>,
}

impl Input {
    pub fn byte(&self, utf16: usize) -> usize {
        let mut count = 0;
        for (index, ch) in self.text.char_indices() {
            if count >= utf16 {
                return index;
            }
            count += ch.len_utf16();
        }
        self.text.len()
    }
    pub fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let start = self.byte(range.start);
        let end = self.byte(range.end.max(range.start));
        self.text.replace_range(start..end, text);
        let start = self.text[..start].encode_utf16().count();
        let len = text.encode_utf16().count();
        self.marked = (marked && len > 0).then_some(start..start + len);
        self.selected = selected
            .map(|r| start + r.start.min(len)..start + r.end.max(r.start).min(len))
            .unwrap_or(start + len..start + len);
        self.selected = self.text[..self.byte(self.selected.start)]
            .encode_utf16()
            .count()
            ..self.text[..self.byte(self.selected.end)]
                .encode_utf16()
                .count();
    }

    pub fn marked_text(&self) -> String {
        self.marked
            .as_ref()
            .map(|marked| self.text[self.byte(marked.start)..self.byte(marked.end)].to_owned())
            .unwrap_or_default()
    }

    /// `Field::replace` of Find and the palette (find/field.rs:73-131,
    /// palette/field.rs:96-186). The callers check `retired`, `live`,
    /// `native_ready` and the focus. Left out: the query's byte limit, which
    /// no run of the lab reaches, and the palette's refusal of line breaks,
    /// which never arrive as text here.
    pub fn edit_query(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
    ) {
        let chosen = range
            .clone()
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        // UIKit uses ordinary replacement for selection deletion inside marked
        // text. Keep the surrounding uncommitted clause, including its offset.
        let retained_mark = self.marked.clone().filter(|span| {
            !marked
                && range.as_ref().is_some_and(|range| {
                    range.start <= range.end
                        && span.start <= range.start
                        && range.end <= span.end
                        && range != span
                })
        });
        let removed_utf16 = self.text
            [self.byte(chosen.start)..self.byte(chosen.end.max(chosen.start))]
            .encode_utf16()
            .count();
        self.replace(range, text, marked, selected);
        if let Some(span) = retained_mark {
            let end = span
                .end
                .saturating_sub(removed_utf16)
                .saturating_add(text.encode_utf16().count());
            self.marked = (span.start < end).then_some(span.start..end);
        }
    }

    /// `NameField::edit` (shell/hosts_sheet/name_field.rs:59-83) and
    /// `PathField::edit` (p15_settings_view/field.rs:110-158) without their
    /// byte limits.
    pub fn edit_line(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
    ) {
        if text.chars().any(char::is_control) {
            return;
        }
        self.replace(range, text, marked, selected);
    }

    /// `PortField::edit` (shell/forward_sheet/field.rs:71-101): ASCII digits,
    /// at most five, and nothing stays marked.
    pub fn edit_port(&mut self, range: Option<Range<usize>>, text: &str) {
        const MAX_DIGITS: usize = 5;
        let chosen = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let start = self.byte(chosen.start);
        let end = self.byte(chosen.end.max(chosen.start));
        let admits = text.bytes().all(|byte| byte.is_ascii_digit())
            && self.text.len() - (end - start) + text.len() <= MAX_DIGITS;
        if !admits {
            return;
        }
        self.replace(Some(chosen), text, false, None);
        self.marked = None;
    }

    /// What Backspace takes out: the selection, or the character before the
    /// caret (find/field.rs:213-221, name_field.rs:113-134 and the others,
    /// which agree).
    pub fn before_caret(&self) -> Range<usize> {
        let mut range = self.selected.clone();
        if range.is_empty() {
            let byte = self.byte(range.start);
            if let Some(ch) = self.text[..byte].chars().next_back() {
                range.start = range.start.saturating_sub(ch.len_utf16());
            }
        }
        range
    }

    /// Left arrow, where a field handles it itself.
    pub fn caret_left(&mut self) {
        let range = self.before_caret();
        self.selected = range.start..range.start;
    }
}
