//! Whole texts that never were on a screen: imported session records.

use super::{
    clean::Clean,
    held::substitute,
    judge::{Verdict, judge},
    keys::Before,
    page::Page,
    rules::Rules,
    scan::Scanner,
    taint::Memory,
};
use std::ops::Range;

impl Rules {
    /// `text` with every secret covered, each character by one of the same
    /// width and length. Values that terminals showed are found in pieces too.
    /// What is found here is not remembered: a year of records would push out
    /// what the terminals of today have shown.
    pub fn mask_text(&self, text: &str) -> String {
        let mut page = Page::default();
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let shown = line.trim_end_matches(['\n', '\r']);
            if shown.contains('\x1b') {
                // Colours are no part of a value.
                page.push_line(shown, offset, true);
            } else {
                page.push_text(shown, offset);
            }
            offset += line.len() as u64;
        }
        let Verdict { finds, .. } = judge(
            &mut page,
            self,
            &Scanner::default(),
            &Before::default(),
            &mut Clean::default(),
        );
        if finds.is_empty() {
            return text.to_owned();
        }
        let mut own = Memory::new(b"");
        for find in &finds {
            for (value, public) in &find.lessons {
                own.learn(value, *public, find.key_line);
            }
        }
        let mut places: Vec<Range<usize>> =
            finds.into_iter().flat_map(|find| find.places).collect();
        own.find(&page.text, |place, _| places.push(place));
        let mut covered = text.as_bytes().to_vec();
        for stretch in places.into_iter().flat_map(|place| page.stretches(place)) {
            let mut at = stretch.origin as usize;
            for character in stretch.text.chars() {
                let len = character.len_utf8();
                if let Some(bytes) = covered.get_mut(at..at + len) {
                    bytes.copy_from_slice(substitute(Some(character), len));
                }
                at += len;
            }
        }
        // Characters are replaced whole, so this cannot fail; if it did, a text
        // of stars is the safe answer.
        String::from_utf8(covered).unwrap_or_else(|_| "*".repeat(text.len()))
    }
}

impl crate::import::Mask for Rules {
    fn mask(&self, text: &str) -> String {
        self.mask_text(text)
    }
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
