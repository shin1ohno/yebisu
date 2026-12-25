//! TEMPORARY (`input_port::foreign`): the text buffer of the entity fields,
//! in UTF-16 offsets. A field of the input core has a `Document`.
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Input {
    pub(crate) text: String,
    pub(crate) marked: Option<Range<usize>>,
    pub(crate) selected: Range<usize>,
}

impl Input {
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub(crate) fn set_text(&mut self, text: String) {
        let end = text.encode_utf16().count();
        self.text = text;
        self.marked = None;
        self.selected = end..end;
    }

    pub(crate) fn byte(&self, utf16: usize) -> usize {
        let mut count = 0;
        for (index, ch) in self.text.char_indices() {
            if count >= utf16 {
                return index;
            }
            count += ch.len_utf16();
        }
        self.text.len()
    }
    pub(crate) fn replace(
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
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
