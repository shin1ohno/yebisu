//! P13 adapter over the real Link reader mailbox and coherent terminal painter.
//! The query is text of the input core, read from it and never kept here.
use crate::{
    app::Smoke,
    find::{Search, State, adapter},
    input_port::{InputField, field::Look, world::field},
    live::Live,
    shell::style::text,
};
use gpui::{prelude::*, *};
use sheprd_client::{
    Method,
    protocol::PaneSurfacePane,
    scrollback::{SearchDirection, TextPoint},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use yebisu_input::FieldEvent;

const FIELD_FONT: &str = "SauceCodePro Nerd Font Mono";
/// The field's box inside the bar; a tap anywhere in the bar's height is one
/// in the field.
const FIELD_HEIGHT: f32 = 28.;

pub(crate) struct FindBar {
    pub search: Search,
    inbox: Arc<Mutex<Live>>,
    /// The last switch of terminal the person had asked for when it opened.
    switch: Option<u64>,
}

impl FindBar {
    /// Its terminal is gone. It stays open, so that a query being typed does
    /// not go on in a shell, and says so until Return, Escape or a tap.
    pub(crate) fn ended(&self) -> bool {
        self.search.state == State::Closed
    }
    /// Identity checks refuse a late answer as well, so a busy reader never
    /// holds this up.
    fn end(&mut self) {
        self.search.close();
        if let Ok(mut live) = self.inbox.try_lock() {
            live.search.clear();
        }
    }
}

/// Where a refused Find request was aimed. The retry runs only while the
/// host, its link generation and the board selection are unchanged, so a
/// request never opens search on a destination the owner did not ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenRetry {
    host: String,
    generation: u64,
    selection: u64,
}
pub(crate) fn available(terminal: &crate::terminal_view::TerminalView) -> bool {
    terminal.open
        && !terminal.core_mode
        && terminal.core.is_none()
        && !terminal.reconnect.suspended
        && terminal.navigating.is_none()
        && adapter::capable(&terminal.live)
        && adapter::scope(
            &terminal.live,
            &terminal.reconnect.target,
            terminal.link.generation,
        )
        .is_some()
}
fn pane<'a>(live: &'a Live, id: &str) -> Option<&'a PaneSurfacePane> {
    live.surface
        .as_ref()?
        .panes
        .iter()
        .find(|p| p.pane_id == id)
}
fn viewport_top(pane: &PaneSurfacePane) -> u32 {
    pane.scroll.map_or(0, |s| {
        u32::try_from(
            s.max_offset_from_bottom
                .saturating_sub(s.offset_from_bottom),
        )
        .unwrap_or(u32::MAX)
    })
}
impl Smoke {
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.as_ref().is_some_and(|bar| !bar.ended()) {
            self.focus_field(field::FIND, window, cx);
            return;
        }
        // An ended bar makes way for a search of the terminal shown now; its
        // query stays in the field.
        self.retire_find();
        // Every attempt consumes a pending retry; only a busy mailbox re-arms it.
        self.find_open_retry = None;
        if !available(&self.terminal) {
            self.terminal.live.status = State::Unsupported.label().into();
            cx.notify();
            return;
        }
        let inbox = self.terminal.link.inbox.clone();
        let Ok(live) = inbox.try_lock() else {
            // The reader thread holds the mailbox while it applies a
            // publication (link.rs). The UI thread never waits on it: keep
            // the request and submit it again from the next draw, so a busy
            // reader cannot drop the owner's Find (#160).
            self.find_open_retry = Some(self.find_open_target());
            cx.notify();
            return;
        };
        if !adapter::capable(&live) {
            return;
        }
        let Some(scope) = adapter::scope(
            &live,
            &self.terminal.reconnect.target,
            self.terminal.link.generation,
        ) else {
            return;
        };
        drop(live);
        self.handoff.cancel();
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.actions.palette.retire();
        self.find = Some(FindBar {
            search: Search::new(scope, true),
            inbox,
            switch: self.terminal.switch.newest(),
        });
        self.focus_field(field::FIND, window, cx);
        // Typed while the request waited for the mailbox.
        self.search_typed_query();
    }

    /// From the moment the person asks for the search: what they type next
    /// is for it, also while a busy reader keeps the bar from opening.
    pub(crate) fn find_asked(&self) -> bool {
        self.find.is_some() || self.find_open_retry.is_some()
    }

    /// A key or a text in the search field.
    pub(crate) fn find_field_event(
        &mut self,
        event: FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed => self.search_typed_query(),
            FieldEvent::Submit(backward) => {
                let direction = if backward {
                    SearchDirection::Backward
                } else {
                    SearchDirection::Forward
                };
                return self.step_find(direction, window, cx);
            }
            FieldEvent::Cancel => return self.close_find(window, cx),
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Paste => return,
        }
        self.poll_find(cx);
        cx.notify();
    }

    /// A composition is not a query before it is committed.
    fn search_typed_query(&mut self) {
        if let (Some(bar), Some(typed)) = (&mut self.find, self.input_port.core.field(field::FIND))
            && typed.marked().is_none()
        {
            bar.search.set_query(typed.text());
        }
    }

    fn step_find(
        &mut self,
        direction: SearchDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close_ended_find(window, cx) {
            return;
        }
        if let Some(bar) = &mut self.find {
            bar.search.step(direction);
        }
        self.poll_find(cx);
        cx.notify();
    }

    /// Return, Escape or a tap after the bar said that its terminal is gone.
    pub(crate) fn close_ended_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ended = self.find.as_ref().is_some_and(FindBar::ended);
        if ended {
            self.close_find(window, cx);
        }
        ended
    }

    fn retire_find(&mut self) -> bool {
        let Some(mut bar) = self.find.take() else {
            return false;
        };
        bar.end();
        true
    }
    pub(crate) fn find_open_target(&self) -> OpenRetry {
        OpenRetry {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            selection: self.board.selection,
        }
    }
    /// Called from every draw: submits a Find the busy mailbox refused once
    /// the current effects settle (outside `render`), for the same target.
    pub(crate) fn schedule_find_open_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.find_open_retry.take() else {
            return;
        };
        if self.find.is_some() || request != self.find_open_target() || self.top_surface().is_some()
        {
            return;
        }
        self.find_open_retry = Some(request.clone());
        cx.defer_in(window, move |this, window, cx| {
            if this.find_open_retry.as_ref() == Some(&request) {
                this.open_find(window, cx);
            }
        });
    }
    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Closing also withdraws a Find still waiting for the mailbox.
        let waited = self.find_open_retry.take().is_some();
        if !self.retire_find() && !waited {
            return;
        }
        self.sync_input(Some(window), cx);
        // Select can be chosen in the same turn.
        self.sync_handoff();
        cx.notify();
    }
    pub(crate) fn poll_find(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = self.find.as_mut() else {
            return;
        };
        let view = &self.terminal;
        // Every request that moves the person asks for a switch; closing
        // another tab or a zoom leaves the searched terminal where it is.
        if !view.open
            || view.reconnect.target != bar.search.scope.host
            || view.switch.newest() != bar.switch
        {
            // The person went to another terminal and left the search there.
            self.retire_find();
            self.sync_input(None, cx);
            cx.notify();
            return;
        }
        if bar.ended() {
            return;
        }
        if view.core_mode || view.reconnect.suspended || !Arc::ptr_eq(&bar.inbox, &view.link.inbox)
        {
            bar.end();
            cx.notify();
            return;
        }
        let now = Instant::now();
        let Ok(mut live) = bar.inbox.try_lock() else {
            return;
        };
        // Under the same lock as the enqueue and the registration below.
        match adapter::sight(&live, &bar.search.scope, view.link.generation) {
            adapter::Sight::Shown(scope) if scope == bar.search.scope => {}
            adapter::Sight::Shown(scope) => {
                live.search.clear();
                bar.search.restart(scope);
                cx.notify();
            }
            adapter::Sight::Coming => return,
            adapter::Sight::Gone => {
                live.search.clear();
                bar.search.close();
                cx.notify();
                return;
            }
        }
        if bar.search.expire(now) {
            live.search.clear();
            cx.notify();
        }
        if let Some((scope, id)) = live.search.ticket.clone()
            && let Some(answer) = live.search.answer.take()
        {
            let applied = bar.search.answer(&scope, &id, answer);
            live.search.clear();
            if applied {
                if let Some(result) = &bar.search.result
                    && let Some(current) = result.current_match()
                    && let Some(pane) = pane(&live, &result.pane_id)
                    && pane.content_revision == result.content_revision
                    && let Some(scroll) = pane.scroll
                    && Method::PaneScroll.advertised_in(&live.methods)
                    && (current.start.row < viewport_top(pane)
                        || current.end.row
                            >= viewport_top(pane).saturating_add(u32::from(pane.inner_rect.height)))
                    && let Some(handle) = &self.terminal.link.handle
                {
                    let top = current
                        .start
                        .row
                        .saturating_sub(u32::from(pane.inner_rect.height) / 2);
                    let offset = scroll.max_offset_from_bottom.saturating_sub(u64::from(top));
                    if let Err(error) = handle.request(
                        &scope.boot,
                        Method::PaneScroll,
                        serde_json::json!({"pane_id":scope.pane,"offset_from_bottom":offset}),
                    ) {
                        self.observation.record(serde_json::json!({"kind":"p13-search-send-failed", "method":"PaneScroll", "error":format!("{error:?}")}));
                        bar.search.state = State::SendFailed;
                    }
                }
                cx.notify();
            }
        }
        let Some(pane) = pane(&live, &bar.search.scope.pane) else {
            return;
        };
        let cursor = TextPoint {
            row: viewport_top(pane).saturating_add(u32::from(pane.inner_rect.height)),
            col: 0,
        };
        if let Some(params) = bar.search.next(pane.content_revision, cursor) {
            let Some(handle) = &self.terminal.link.handle else {
                bar.search.send_failed();
                cx.notify();
                return;
            };
            // ClientHandle uses monotonic IDs within one connection. Reopen
            // shares that allocator; reconnect gets an entirely different inbox.
            match handle.copy_search(&bar.search.scope.boot, &params) {
                Ok(id) => {
                    live.search.ticket = Some((bar.search.scope.clone(), id.clone()));
                    live.search.answer = None;
                    bar.search.sent(id, &params, now);
                }
                Err(error) => {
                    self.observation.record(serde_json::json!({"kind":"p13-search-send-failed", "method":"CopySearch", "error":format!("{error:?}")}));
                    bar.search.send_failed();
                }
            }
            cx.notify();
        }
    }
    /// The open find bar: one 44 pt row at the top of the terminal column,
    /// directly under the tab row (q8). `None` while closed.
    pub(crate) fn render_find_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = self.find.as_ref()?;
        let label = bar
            .search
            .result
            .as_ref()
            .filter(|_| bar.search.state == State::Matches)
            .map(|r| {
                format!(
                    "{} / {}",
                    r.current_global.unwrap_or(0).saturating_add(1),
                    r.total
                )
            })
            .unwrap_or_else(|| bar.search.state.label().into());
        let look = Look {
            placeholder: State::Empty.label(),
            size: text::NAME,
            caret_inset: 12.,
        };
        let field = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px((crate::layout::FIND_BAR_HEIGHT - FIELD_HEIGHT) / 2.))
                    .h(px(FIELD_HEIGHT))
                    .bg(rgb(0x3b4252)),
            )
            .child(
                InputField::new(field::FIND, "terminal-search-field", look)
                    .render(cx)
                    .font_family(FIELD_FONT)
                    .size_full(),
            );
        let bar = div()
            .id("terminal-search")
            .flex_none()
            .w_full()
            .h(px(crate::layout::FIND_BAR_HEIGHT))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .child(field)
            .child(div().flex_none().whitespace_nowrap().child(label))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_3()
                    .child(
                        div()
                            .id("search-previous")
                            .child("Previous")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.step_find(SearchDirection::Backward, window, cx);
                            })),
                    )
                    .child(div().id("search-next").child("Next").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.step_find(SearchDirection::Forward, window, cx);
                        },
                    )))
                    .child(
                        div()
                            .id("search-close")
                            .child("Close")
                            .on_click(cx.listener(Self::close_find_click)),
                    ),
            )
            .into_any_element();
        Some(bar)
    }
    fn close_find_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close_find(window, cx);
    }
    pub(crate) fn p13_qa_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        {
            self.p13_qa(cx)
        }
        #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
        {
            let _ = cx;
            None
        }
    }
    pub(crate) fn find_highlights(&self) -> Vec<crate::terminal_painter::Highlight> {
        let mut out = Vec::new();
        let Some(bar) = &self.find else {
            return out;
        };
        let Some(result) = &bar.search.result else {
            return out;
        };
        let Ok(authoritative) = bar.inbox.try_lock() else {
            return out;
        };
        if !Arc::ptr_eq(&bar.inbox, &self.terminal.link.inbox)
            || adapter::scope(
                &authoritative,
                &self.terminal.reconnect.target,
                self.terminal.link.generation,
            )
            .as_ref()
                != Some(&bar.search.scope)
        {
            return out;
        }
        drop(authoritative);
        if adapter::scope(
            &self.terminal.live,
            &self.terminal.reconnect.target,
            self.terminal.link.generation,
        )
        .as_ref()
            != Some(&bar.search.scope)
        {
            return out;
        }
        let Some(pane) = pane(&self.terminal.live, &result.pane_id) else {
            return out;
        };
        if pane.content_revision != result.content_revision {
            return out;
        }
        if pane.inner_rect.width == 0 || pane.inner_rect.height == 0 {
            return out;
        }
        let top = viewport_top(pane);
        let bottom = top.saturating_add(u32::from(pane.inner_rect.height));
        for (index, range) in result.matches.iter().enumerate() {
            for row in range.start.row.max(top)..=range.end.row.min(bottom.saturating_sub(1)) {
                let start = if row == range.start.row {
                    range.start.col
                } else {
                    0
                };
                let end = if row == range.end.row {
                    range.end.col.saturating_add(1)
                } else {
                    pane.inner_rect.width
                }
                .min(pane.inner_rect.width);
                if start >= end {
                    continue;
                }
                if let Ok(y) = u16::try_from(row - top) {
                    if out.len() == 4096 {
                        return out;
                    }
                    out.push(crate::terminal_painter::Highlight {
                        row: pane.inner_rect.y.saturating_add(y),
                        columns: pane.inner_rect.x.saturating_add(start)
                            ..pane.inner_rect.x.saturating_add(end),
                        tint: if result.current == u32::try_from(index).ok() {
                            crate::terminal_painter::Tint::CurrentMatch
                        } else {
                            crate::terminal_painter::Tint::Match
                        },
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "find/adapter_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "find/regression_tests.rs"]
mod regression_tests;

#[cfg(test)]
#[path = "find/document_tests.rs"]
mod document_tests;

#[cfg(test)]
#[path = "find/edit_policy_tests.rs"]
mod edit_policy_tests;

#[cfg(test)]
#[path = "find/busy_open_tests.rs"]
mod busy_open_tests;

#[cfg(test)]
#[path = "find/peer_tests.rs"]
mod peer_tests;

#[cfg(test)]
#[path = "find/surface_tests.rs"]
mod surface_tests;
