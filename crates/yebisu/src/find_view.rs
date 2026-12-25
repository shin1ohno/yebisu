//! P13 adapter over the real Link reader mailbox and coherent terminal painter.
use crate::{
    app::Smoke,
    find::{
        Search, State, adapter,
        closing_press::ClosingPress,
        core_find::{self, CoreFind},
        everywhere::Everywhere,
        field::{Event, Field},
    },
    live::Live,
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

pub(crate) struct FindBar {
    pub field: Entity<Field>,
    /// The field's handle, readable without an App context while publishing
    /// the window's native Edit policy.
    focus: FocusHandle,
    pub search: Search,
    pub inbox: Arc<Mutex<Live>>,
    /// The search of a Herdr 2 terminal; `None` over Herdr 1, whose daemon
    /// searches.
    pub core: Option<CoreFind>,
    /// The matches in every terminal, once asked for.
    pub everywhere: Option<Everywhere>,
    _changed: Subscription,
}

impl FindBar {
    /// The field's focus handle: the Hosts sheet gives the keys back to it
    /// when it closes over an open bar (Integration 2, review 87cd S1).
    pub(crate) fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }
}
impl FindBar {
    pub(crate) fn set_everywhere(&mut self, list: Option<Everywhere>, cx: &mut App) {
        let open = list.is_some();
        self.field.update(cx, |field, _| field.list = open);
        self.everywhere = list;
    }

    /// True while the search field, not the terminal, is UIKit's editing target.
    pub(crate) fn owns_text_editing(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }
}
/// An arrow alone is a small mark: it is pressed anywhere in a finger's room.
fn arrow_target(arrow: Stateful<Div>) -> Stateful<Div> {
    arrow
        .flex()
        .items_center()
        .justify_center()
        .size(px(crate::shell::style::metric::TOUCH))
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
        && terminal.core_mode == terminal.core.is_some()
        && !terminal.reconnect.suspended
        && terminal.navigating.is_none()
        && (terminal.core_mode || adapter::capable(&terminal.live))
        && adapter::scope(
            &terminal.live,
            &terminal.reconnect.target,
            terminal.link.generation,
        )
        .is_some()
}
pub(crate) fn pane<'a>(live: &'a Live, id: &str) -> Option<&'a PaneSurfacePane> {
    live.surface
        .as_ref()?
        .panes
        .iter()
        .find(|p| p.pane_id == id)
}
pub(crate) fn viewport_top(pane: &PaneSurfacePane) -> u32 {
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
        if self.find.is_some() {
            if let Some(bar) = &self.find {
                let focus = bar.field.read(cx).focus.clone();
                focus.focus(window, cx);
                window.request_virtual_keyboard();
            }
            return;
        }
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
        let core = self.terminal.core_mode.then(CoreFind::default);
        if core.is_none() && !adapter::capable(&live) {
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
        self.keep_selection();
        self.handoff.cancel();
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.actions.palette.retire();
        self.terminal.typing_pulse.clear();
        self.terminal.input.detach();
        let field = cx.new(Field::new);
        let changed = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            match event {
                Event::OwnEscape => {
                    this.actions.consumed.insert("escape".into());
                }
                Event::Close => {
                    // The closing press belongs to the UI through its release.
                    this.actions.consumed.insert("escape".into());
                    this.find_handoff.closing_press =
                        Some(ClosingPress::new("escape", window.window_handle()));
                    this.close_find(window, cx);
                    return;
                }
                Event::Changed => {
                    if let Some(bar) = &mut this.find {
                        let field = field.read(cx);
                        if field.input.marked.is_none() {
                            if let Some(query) = field.query() {
                                bar.search.set_query(query);
                            } else {
                                bar.search.set_query("");
                                bar.search.state = State::Oversized;
                            }
                        }
                    }
                }
                Event::Move(down) => {
                    if let Some(list) = this.find.as_mut().and_then(|b| b.everywhere.as_mut()) {
                        list.step(*down);
                    }
                }
                Event::Next(_) if this.find.as_ref().is_some_and(|b| b.everywhere.is_some()) => {
                    // The press belongs to the UI through its release.
                    this.actions.consumed.insert("enter".into());
                    this.open_found(None, window, cx);
                    return;
                }
                Event::Next(backward) => {
                    if let Some(bar) = &mut this.find {
                        bar.search.step(if *backward {
                            SearchDirection::Backward
                        } else {
                            SearchDirection::Forward
                        });
                    }
                }
            }
            this.poll_find(cx);
            cx.notify();
        });
        let focus = field.read(cx).focus.clone();
        focus.focus(window, cx);
        window.request_virtual_keyboard();
        let mut search = Search::new(scope, true);
        if core.is_some() {
            search.patience = core_find::PATIENCE;
        }
        self.find = Some(FindBar {
            field,
            focus,
            search,
            inbox,
            core,
            everywhere: None,
            _changed: changed,
        });
        window.notify_text_input_changed(&self.terminal_focus);
        cx.notify();
    }
    /// Ends Find without a word to UIKit: the terminal asks for its keyboard
    /// when it has the keys again (`find_handoff.needs_request`).
    pub(crate) fn retire_find(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut bar) = self.find.take() else {
            return false;
        };
        let successor = cx.entity().downgrade();
        let frame = self.find_handoff.frames;
        bar.field
            .update(cx, |field, _| field.retire(successor, frame));
        bar.search.close();
        // Invalidation is also enforced by dropped owner and identity checks;
        // a busy reader cannot hold UI teardown hostage.
        if let Ok(mut live) = bar.inbox.try_lock() {
            live.search.clear();
        }
        self.terminal.input.detach();
        self.fence_find_handoff();
        true
    }
    fn find_open_target(&self) -> OpenRetry {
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
        if self.find.is_some() || request != self.find_open_target() {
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
        self.find_open_retry = None;
        if !self.retire_find(cx) {
            return;
        }
        self.refresh_terminal_input();
        if self.terminal.open {
            self.terminal_focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        window.notify_text_input_changed(self.active_focus());
        self.request_find_retirement(window, cx);
        cx.notify();
    }
    pub(crate) fn poll_find(&mut self, cx: &mut Context<Self>) {
        self.poll_find_everywhere(cx);
        if self.find.as_ref().is_some_and(|bar| bar.core.is_some()) {
            return self.poll_core_find(cx);
        }
        let Some(bar) = self.find.as_mut() else {
            return;
        };
        let identity = self.terminal.open
            && !self.terminal.core_mode
            && self.terminal.navigating.is_none()
            && !self.terminal.reconnect.suspended
            && Arc::ptr_eq(&bar.inbox, &self.terminal.link.inbox)
            && bar.search.scope.host == self.terminal.reconnect.target;
        let valid = if identity {
            bar.inbox.try_lock().ok().map(|live| {
                adapter::capable(&live)
                    && adapter::scope(
                        &live,
                        &self.terminal.reconnect.target,
                        self.terminal.link.generation,
                    )
                    .as_ref()
                        == Some(&bar.search.scope)
            })
        } else {
            Some(false)
        };
        if valid == Some(false) {
            self.retire_find(cx);
            self.terminal.needs_focus = true;
            cx.notify();
            return;
        }
        if valid.is_none() {
            return;
        }
        let now = Instant::now();
        let Ok(mut live) = bar.inbox.try_lock() else {
            return;
        };
        // Recheck under the same lock used for enqueue and registration.
        if adapter::scope(
            &live,
            &self.terminal.reconnect.target,
            self.terminal.link.generation,
        )
        .as_ref()
            != Some(&bar.search.scope)
        {
            return;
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
    pub(crate) fn render_find_bar(
        &mut self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Arrows leave the field room in a narrow window.
        let (previous, next) = if compact {
            ("↑", "↓")
        } else {
            ("Previous", "Next")
        };
        let list = self.render_everywhere(cx);
        let bar = self.find.as_ref()?;
        let everywhere = !bar.search.query.is_empty() && self.can_find_everywhere();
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
        let bar = div()
            .id("terminal-search")
            .flex_none()
            .w_full()
            .h(px(crate::layout::FIND_BAR_HEIGHT))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .when(compact, |bar| bar.px_2().gap_1())
            .child(div().flex_1().min_w_0().child(bar.field.clone()))
            .child(div().flex_none().whitespace_nowrap().child(label))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_3()
                    .when(compact, |controls| controls.gap_1())
                    .child(
                        div()
                            .id("search-previous")
                            .debug_selector(|| "search-previous".into())
                            .aria_label("Previous")
                            .when(compact, arrow_target)
                            .child(previous)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(bar) = &mut this.find {
                                    bar.search.step(SearchDirection::Backward);
                                }
                                this.poll_find(cx);
                            })),
                    )
                    .child(
                        div()
                            .id("search-next")
                            .aria_label("Next")
                            .when(compact, arrow_target)
                            .child(next)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(bar) = &mut this.find {
                                    bar.search.step(SearchDirection::Forward);
                                }
                                this.poll_find(cx);
                            })),
                    )
                    .when(everywhere, |controls| {
                        controls.child(
                            div()
                                .id("search-everywhere")
                                .debug_selector(|| "search-everywhere".into())
                                .aria_label("Find in every terminal")
                                .child("All")
                                .on_click(cx.listener(|this, _, _, cx| this.find_everywhere(cx))),
                        )
                    })
                    .child(
                        div()
                            .id("search-close")
                            .debug_selector(|| "search-close".into())
                            .child("Close")
                            .on_click(cx.listener(Self::close_find_click)),
                    ),
            )
            .relative()
            .children(list)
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
        let (matches, current) = match (&bar.core, &self.terminal.live.surface) {
            (Some(core), Some(surface)) => core_find::drawn(surface, pane, &bar.search, core),
            _ if pane.content_revision != result.content_revision => return out,
            _ => (
                result.matches.clone(),
                result.current.and_then(|index| usize::try_from(index).ok()),
            ),
        };
        if pane.inner_rect.width == 0 || pane.inner_rect.height == 0 {
            return out;
        }
        let top = viewport_top(pane);
        let bottom = top.saturating_add(u32::from(pane.inner_rect.height));
        for (index, range) in matches.iter().enumerate() {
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
                        tint: if current == Some(index) {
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
#[path = "find/retirement_owner_tests.rs"]
mod retirement_owner_tests;

#[cfg(test)]
#[path = "find/retired_forward_tests.rs"]
mod retired_forward_tests;

#[cfg(test)]
#[path = "find/settle_tests.rs"]
mod settle_tests;

#[cfg(test)]
#[path = "find/closing_press_tests.rs"]
mod closing_press_tests;

#[cfg(test)]
#[path = "find/busy_open_tests.rs"]
mod busy_open_tests;
