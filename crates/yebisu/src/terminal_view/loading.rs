//! What stands in for a pane whose content has not come. A new snapshot
//! drops the surface of the old one, so on a slow link the terminal is empty
//! while its status still says Connected. After a moment the view says what
//! it waits for, and after a few seconds it offers to dial the host again.
use super::{TerminalView, pane_names};
use crate::{
    app::Smoke,
    shell::{
        herdr2_frame::session::one_line,
        style::{color, metric, radius, text},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::time::{Duration, Instant};

/// Most switches are drawn sooner; a notice for each would only flash.
pub(super) const NOTICE_AFTER: Duration = Duration::from_millis(300);
pub(super) const RELOAD_AFTER: Duration = Duration::from_secs(5);
const RELOAD: &str = "Reload";
/// A pane's name is the host's text, of any length.
const NAME_WIDTH: f32 = 240.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Quiet,
    Notice,
    Reload,
}

/// The pane waited for, on which connection, and since when.
#[derive(Clone, Debug)]
pub(crate) struct Loading {
    generation: u64,
    pane: String,
    since: Instant,
    stage: Stage,
}

impl TerminalView {
    /// The focused pane of a connected view that has no frame to draw; empty
    /// while a Herdr 1 server has not said which panes it has. A Herdr 2 link
    /// without a snapshot has no tab to wait for.
    fn waiting_pane(&self) -> Option<&str> {
        if !self.open
            || !self.live.connected
            || self.live.version_mismatch.get().is_some()
            || self.coherent_frame().is_some()
        {
            return None;
        }
        match &self.live.snapshot {
            Some(snapshot) => snapshot.focused_pane_id.as_deref(),
            None => (!self.core_mode).then_some(""),
        }
    }

    /// The name the pane's border would show.
    pub(super) fn waiting_name(&self) -> Option<String> {
        let id = self.waiting_pane()?;
        let Some(snapshot) = self.live.snapshot.as_deref() else {
            return Some("terminal".into());
        };
        let tab = snapshot.focused_tab_id.as_ref();
        let index = snapshot
            .panes
            .iter()
            .filter(|pane| Some(&pane.tab_id) == tab)
            .position(|pane| pane.pane_id == id)
            .unwrap_or_default();
        let given = self.given_names();
        Some(one_line(&pane_names::given_name(
            &given, snapshot, id, index,
        )))
    }

    /// Follows the wait; true when the notice changed.
    fn follow_loading(&mut self, now: Instant) -> bool {
        let shown = self.loading.as_ref().map_or(Stage::Quiet, |l| l.stage);
        let Some(pane) = self.waiting_pane().map(str::to_owned) else {
            self.loading = None;
            return shown != Stage::Quiet;
        };
        let generation = self.link.generation;
        let loading = match self.loading.take() {
            Some(loading) if loading.generation == generation && loading.pane == pane => loading,
            _ => Loading {
                generation,
                pane,
                since: now,
                stage: Stage::Quiet,
            },
        };
        let waited = now.saturating_duration_since(loading.since);
        let stage = if waited >= RELOAD_AFTER {
            Stage::Reload
        } else if waited >= NOTICE_AFTER {
            Stage::Notice
        } else {
            Stage::Quiet
        };
        self.loading = Some(Loading { stage, ..loading });
        stage != shown
    }
}

impl Smoke {
    /// Called with every terminal poll: the wait needs no timer of its own.
    pub(super) fn poll_loading(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.terminal.follow_loading(now) {
            cx.notify();
        }
    }

    /// The notice over the terminal, inside its input element.
    pub(super) fn loading_notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let stage = self.terminal.loading.as_ref()?.stage;
        if stage == Stage::Quiet {
            return None;
        }
        let name = self.terminal.waiting_name()?;
        let label = if stage == Stage::Reload {
            "Still loading"
        } else {
            "Loading"
        };
        let notice = div()
            .id("terminal-loading")
            .debug_selector(|| "terminal-loading".into())
            .role(Role::Status)
            .aria_label(format!("{label} {name}"))
            .min_h(px(metric::TOUCH))
            .px(px(metric::GAP))
            .flex()
            .items_center()
            .gap(px(metric::TIGHT_GAP))
            .rounded(radius::of(radius::CONTROL))
            .bg(rgb(color::SURFACE))
            .border_1()
            .border_color(rgb(color::RAISED))
            .text_points(text::BASE)
            .text_color(rgb(color::MUTED))
            .child(label)
            .child(
                div()
                    .max_w(px(NAME_WIDTH))
                    .truncate()
                    .text_color(rgb(color::TEXT))
                    .child(name),
            )
            .when(stage == Stage::Reload, |notice| {
                notice.child(
                    div()
                        .id("terminal-reload")
                        .debug_selector(|| "terminal-reload".into())
                        .role(Role::Button)
                        .aria_label(RELOAD)
                        .min_h(px(metric::TOUCH))
                        .px(px(metric::GAP))
                        .flex()
                        .items_center()
                        .text_color(rgb(color::ACCENT))
                        .cursor_pointer()
                        .child(RELOAD)
                        .on_click(cx.listener(|this, _, _, cx| this.reload_terminal(cx))),
                )
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                // A front layer: a press on it never reaches the terminal.
                .child(crate::front_layer::front_layer(
                    notice.into_any_element(),
                    self.front_layers.clone(),
                ))
                .into_any_element(),
        )
    }

    /// Dials the shown host again; its programs go on.
    fn reload_terminal(&mut self, cx: &mut Context<Self>) {
        let target = self.terminal.reconnect.target.clone();
        self.start_host_connection(target, cx);
        cx.notify();
    }
}
