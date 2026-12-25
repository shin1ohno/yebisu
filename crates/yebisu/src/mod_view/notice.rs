//! The one line a refused publication leaves in its region, and the static
//! code it leaves in the diagnostics log.
use super::Error;
use crate::shell::{
    style::{color, metric, text},
    text_size::TextPoints as _,
};
use gpui::{AnyElement, Role, div, prelude::*, px, rgb};

/// The longest mod name and reason drawn, in characters.
pub(super) const NAME: usize = 24;
const REASON: usize = 120;

/// Every code [`code`] returns, for the diagnostics allowlist.
pub(crate) const CODES: &[&str] = &[
    // keep-sorted start
    "mod_refused_component",
    "mod_refused_fixture",
    "mod_refused_no_view",
    "mod_refused_op",
    "mod_refused_renderer",
    "mod_refused_rows",
    "mod_refused_style",
    "mod_refused_wire",
    "mod_skipped",
    // keep-sorted end
];

/// The refusal's static code: the log never takes a name from the wire.
pub(super) fn code(error: &Error) -> &'static str {
    match error {
        Error::Renderer(_) => "mod_refused_renderer",
        Error::Wire(_) => "mod_refused_wire",
        Error::NoView => "mod_refused_no_view",
        Error::UnsupportedComponent(_) => "mod_refused_component",
        Error::UnsupportedOp(_) => "mod_refused_op",
        Error::StyleArgument(_) => "mod_refused_style",
        Error::UnknownFixture(_) => "mod_refused_fixture",
        Error::TooManyRows(_) => "mod_refused_rows",
        // Made after a scene was adopted, or before one was read.
        Error::NoAction(_) => "mod_refused_op",
        Error::Skipped(_) | Error::Marker(_) => "mod_skipped",
    }
}

/// `error` for a person, after the name of the mod whose last scene is drawn.
pub(super) fn words(name: Option<&str>, error: &Error) -> String {
    let reason = reason(error);
    match name.map(|name| plain(name, NAME)) {
        Some(name) if !name.is_empty() => format!("{name}: {reason}"),
        _ => reason,
    }
}

/// Why, on one line.
pub(crate) fn reason(error: &Error) -> String {
    plain(&error.to_string(), REASON)
}

/// The name of a mod, on one line.
pub(crate) fn plain_name(name: &str) -> String {
    plain(name, NAME)
}

/// Untrusted `text` on one line of at most `limit` characters, without
/// control characters or marks that reorder or hide what is around them.
pub(super) fn plain(text: &str, limit: usize) -> String {
    let mut shown = text.chars().filter(|c| {
        !c.is_control()
            && !matches!(
                c,
                '\u{61c}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{feff}'
            )
    });
    let mut out: String = shown.by_ref().take(limit).collect();
    if shown.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

/// The line, over the bottom of the last scene (`over_scene`) so nothing in
/// it moves, or alone at the top of the region.
pub(super) fn line(words: String, over_scene: bool) -> AnyElement {
    div()
        .id("shell-mod-error")
        .debug_selector(|| "shell-mod-error".into())
        .role(Role::Status)
        .aria_label(words.clone())
        .absolute()
        .left_0()
        .right_0()
        .map(|line| {
            if over_scene {
                line.bottom_0()
            } else {
                line.top_0()
            }
        })
        .px(px(metric::INSET))
        .py(px(metric::SMALL_INSET))
        .bg(rgb(color::SURFACE))
        .text_color(rgb(color::MUTED))
        .text_points(text::SECONDARY)
        .flex()
        .child(
            div()
                .debug_selector(|| "shell-mod-error-words".into())
                .min_w_0()
                .truncate()
                .child(words),
        )
        .into_any_element()
}
