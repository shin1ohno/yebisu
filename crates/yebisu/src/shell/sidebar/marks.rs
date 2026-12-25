//! The small parts of the sidebar's rows: dots, badges, the second line and
//! a host row's QA mark.
use super::model::{HostLink, OfflineReason};
use crate::shell::{
    style::{color, metric, radius, text, weight},
    text_size::TextPoints as _,
};
use gpui::{AnyElement, div, prelude::*, px, rgb};

const NEEDS_BADGE_PADDING: f32 = metric::TIGHT_GAP;
const ERROR_BADGE_PADDING: f32 = 5.;

/// The QA accessibility mark of a host row (UI test redesign S6): only P15's
/// fixture hosts have one, labelled with the host name.
pub(super) fn host_mark(host: &str, name: &str) -> Option<AnyElement> {
    use crate::qa_ax::ids;
    match (host, name) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        (crate::p15_settings_view::ENTRY_ALPHA, _)
            if crate::p15_settings_view::entry_fixture_enabled() =>
        {
            crate::qa_ax::mark(ids::SIDEBAR_HOST_ENTRY_ALPHA, "alpha")
        }
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        (crate::p15_settings_view::ENTRY_BETA, _)
            if crate::p15_settings_view::entry_fixture_enabled() =>
        {
            crate::qa_ax::mark(ids::SIDEBAR_HOST_ENTRY_BETA, "beta")
        }
        ("qa-alpha", _) => crate::qa_ax::mark(ids::SIDEBAR_HOST_QA_ALPHA, "qa-alpha"),
        ("qa-beta", _) => crate::qa_ax::mark(ids::SIDEBAR_HOST_QA_BETA, "qa-beta"),
        // scripts/ios/forward-check.py saves its private sshd under this name.
        (_, "forward-qa") => crate::qa_ax::mark(ids::SIDEBAR_HOST_FORWARD_QA, "forward-qa"),
        _ => None,
    }
}

/// A row's second line.
pub(super) fn second_line(text: String) -> gpui::Div {
    div()
        .text_points(text::SECONDARY)
        .text_color(rgb(color::MUTED))
        .min_w_0()
        .truncate()
        .child(text)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct Dot {
    pub(super) color: u32,
    pub(super) stroke: f32,
}

impl Dot {
    pub(in crate::shell) fn filled(color: u32) -> Self {
        Self { color, stroke: 0. }
    }

    pub(in crate::shell) fn draw(self) -> gpui::Div {
        div()
            .size(px(metric::DOT))
            .flex_none()
            .rounded_full()
            .when(self.stroke == 0., |dot| dot.bg(rgb(self.color)))
            .when(self.stroke > 0., |mut dot| {
                let stroke = Some(px(self.stroke).into());
                let widths = &mut dot.style().border_widths;
                widths.top = stroke;
                widths.right = stroke;
                widths.bottom = stroke;
                widths.left = stroke;
                dot.border_color(rgb(self.color))
            })
    }
}

pub(super) fn host_dot(link: HostLink) -> Dot {
    match link {
        HostLink::Connected => Dot::filled(color::GREEN),
        HostLink::Connecting => Dot {
            color: color::YELLOW,
            stroke: metric::RING,
        },
        HostLink::Offline(OfflineReason::NotConnected | OfflineReason::NoAnswer) => Dot {
            color: color::MUTED,
            stroke: metric::RING,
        },
        HostLink::Offline(_) => Dot::filled(color::RED),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct Badge {
    pub(super) ink: u32,
    pub(super) fill: Option<u32>,
    pub(super) outline: bool,
}

impl Badge {
    pub(in crate::shell) fn for_tag(tag: &str) -> Self {
        if tag == "Error" {
            Self {
                ink: color::RED,
                fill: None,
                outline: true,
            }
        } else {
            Self {
                ink: color::BACKGROUND,
                fill: Some(color::YELLOW),
                outline: false,
            }
        }
    }

    pub(in crate::shell) fn draw(self, name: &'static str) -> gpui::Div {
        div()
            .flex_none()
            .rounded(radius::of(radius::BADGE))
            .text_points(text::SMALL)
            .font_weight(weight::BOLD)
            .text_color(rgb(self.ink))
            .when_some(self.fill, |tag, color| tag.bg(rgb(color)))
            .when(self.outline, |tag| {
                tag.px(px(ERROR_BADGE_PADDING))
                    .border_1()
                    .border_color(rgb(self.ink))
            })
            .when(!self.outline, |tag| {
                tag.px(px(NEEDS_BADGE_PADDING)).py(px(metric::LINE))
            })
            .child(name)
    }
}
