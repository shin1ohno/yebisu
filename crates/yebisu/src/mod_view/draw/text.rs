//! Text nodes: one element for a line, however many colours it has.
use crate::mod_view::scene::Run;
use gpui::{AnyElement, HighlightStyle, StyledText, prelude::*, rgba};

/// `text` in the colours of `runs`, or in the inherited one.
pub(super) fn line(text: &str, runs: &[Run]) -> AnyElement {
    if runs.is_empty() {
        return text.to_owned().into_any_element();
    }
    let mut end = 0;
    let parts = runs.iter().map(|run| {
        let start = end;
        end += run.len;
        let style = HighlightStyle {
            color: run.color.map(|color| rgba(color).into()),
            background_color: run.background.map(|color| rgba(color).into()),
            ..HighlightStyle::default()
        };
        (start..end, style)
    });
    StyledText::new(text.to_owned())
        .with_highlights(parts.collect::<Vec<_>>())
        .into_any_element()
}
