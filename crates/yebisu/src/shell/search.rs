//! Sidebar search (R24, issue #138): the panel the magnifier opens. Its
//! field is one of the input core's; its rows are the ones the sidebar list
//! shows for the query (`results`), which is the sidebar's filter and stays
//! after the panel closed. `view` draws it.
use super::filter;
use crate::{app::Smoke, input_port::world::field};
use gpui::{Bounds, Context, Pixels, ScrollHandle, Window, px, size};
use std::{cell::Cell, rc::Rc};
use yebisu_input::FieldEvent;

pub(crate) mod results;
pub(crate) mod view;

pub(crate) const TITLE: &str = "Search spaces and agents";
pub(crate) const CANCEL: &str = "Cancel";
pub(crate) const CANCEL_LABEL: &str = "Cancel search";
pub(crate) const PLACEHOLDER: &str = "Name or host";
pub(crate) const HINT: &str = "Type a space, agent or host name.";
pub(crate) const UNAVAILABLE: &str = "This space is no longer available.";
/// The magnifier's touch size, the anchor before it was first painted.
const ANCHOR_FALLBACK: f32 = 44.;

/// How the panel appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presentation {
    /// Over the magnifier.
    Popover,
    /// As wide as a compact window.
    Sheet,
}

/// What the person did to close the panel; nothing else closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dismissal {
    // keep-sorted start
    Cancel,
    Escape,
    OutsideTap,
    Return,
    Selected,
    // keep-sorted end
}

#[derive(Debug)]
pub(crate) struct SearchSession {
    pub(crate) presentation: Presentation,
    /// Where the panel opens while the magnifier is not painted.
    anchor: Bounds<Pixels>,
    /// Why the row tapped last did not open, until the query changes.
    pub(crate) message: Option<&'static str>,
    scroll: ScrollHandle,
}

#[derive(Debug, Default)]
pub(crate) struct SearchState {
    pub(crate) session: Option<SearchSession>,
    /// The magnifier's painted bounds, the popover's anchor.
    pub(crate) anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// The magnifier's spoken name: with the filter it keeps after closing.
pub(crate) fn search_label(query: &str) -> String {
    if query.trim().is_empty() {
        filter::SEARCH_LABEL.to_owned()
    } else {
        format!("{}, filtered by {query}", filter::SEARCH_LABEL)
    }
}

impl Smoke {
    pub(crate) fn search_open(&self) -> bool {
        self.shell.search.session.is_some()
    }

    /// The magnifier's painted bounds, or a touch-sized square at `at`.
    pub(crate) fn search_anchor(&self, at: gpui::Point<Pixels>) -> Bounds<Pixels> {
        self.shell
            .search
            .anchor
            .get()
            .unwrap_or_else(|| Bounds::new(at, size(px(ANCHOR_FALLBACK), px(ANCHOR_FALLBACK))))
    }

    pub(crate) fn open_sidebar_search(
        &mut self,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_modal() {
            self.terminal.live.status = "Close the sheet first".into();
            cx.notify();
            return;
        }
        if self.find_asked() {
            self.terminal.live.status = "Close Find first".into();
            cx.notify();
            return;
        }
        if self.search_open() || self.rename_open() {
            return;
        }
        self.actions.palette.retire();
        self.shell.search.session = Some(SearchSession {
            presentation: self.search_presentation(window),
            anchor,
            message: None,
            scroll: ScrollHandle::new(),
        });
        self.record_search("Opened");
        self.handoff.sync(None);
        self.handoff.select_mode = false;
        self.focus_field(field::SEARCH, window, cx);
    }

    /// A sheet below 352 pt usable width; a Simulator QA build may force it
    /// (`YEBISU_QA_SEARCH_COMPACT`).
    fn search_presentation(&self, window: &Window) -> Presentation {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        let compact =
            super::search_qa::forced_compact().unwrap_or_else(|| self.compact_window_at(window));
        #[cfg(not(all(target_os = "ios", target_abi = "sim", feature = "test-support")))]
        let compact = self.compact_window_at(window);
        if compact {
            Presentation::Sheet
        } else {
            Presentation::Popover
        }
    }

    /// A key or a text in the panel's field.
    pub(crate) fn search_field_event(
        &mut self,
        event: FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed => self.filter_by_typed_query(),
            FieldEvent::Submit(_) => self.close_search(Dismissal::Return, window, cx),
            FieldEvent::Cancel => self.close_search(Dismissal::Escape, window, cx),
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Paste => return,
        }
        cx.notify();
    }

    /// The list behind the panel narrows with it, but not to a word that is
    /// still being composed.
    fn filter_by_typed_query(&mut self) {
        let Some(typed) = self.input_port.core.field(field::SEARCH) else {
            return;
        };
        if typed.marked().is_some() {
            return;
        }
        let query = typed.text().to_owned();
        if query != self.sidebar_filter() {
            self.set_sidebar_filter(&query);
            self.record_search("QueryChanged");
        }
        self.note_in_search(None);
    }

    fn note_in_search(&mut self, message: Option<&'static str>) {
        if let Some(session) = self.shell.search.session.as_mut() {
            session.message = message;
        }
    }

    pub(crate) fn close_search(
        &mut self,
        how: Dismissal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search_open() {
            return;
        }
        if how == Dismissal::Escape {
            self.clear_sidebar_filter();
        } else if let Some(typed) = self.field_text(field::SEARCH).map(str::to_owned) {
            // With a word the input source still held: leaving commits it.
            self.set_sidebar_filter(&typed);
        }
        self.shell.search.session = None;
        self.record_search(&format!("Dismissed({how:?})"));
        self.sync_input(Some(window), cx);
        cx.notify();
    }

    /// "Clear filter" of the empty results and the field's own ×: the panel
    /// stays, to search again.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_port.core.set_text(field::SEARCH, "");
        self.clear_sidebar_filter();
        self.note_in_search(None);
        self.record_search("ClearRequested");
        self.focus_field(field::SEARCH, window, cx);
    }

    /// Opens a row as the sidebar would and closes the panel; a row that is
    /// gone, or was drawn before a reconnect, keeps it up with a message.
    pub(crate) fn open_search_row(
        &mut self,
        target: &results::RowTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = match target {
            results::RowTarget::Herdr1(tap) => self.sidebar_tap(tap.clone()),
            results::RowTarget::Herdr2 {
                host,
                boot,
                generation,
                row,
            } => self.open_herdr2_row(host, boot, *generation, row.core(), cx),
        };
        match opened {
            Ok(()) => self.close_search(Dismissal::Selected, window, cx),
            Err(error) => {
                tracing::warn!(%error, "search row did not open");
                self.note_in_search(Some(UNAVAILABLE));
                cx.notify();
            }
        }
    }

    /// Simulator QA: the panel's events in order (`search_qa`).
    fn record_search(&self, event: &str) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        super::search_qa::event(event);
        #[cfg(not(all(target_os = "ios", target_abi = "sim", feature = "test-support")))]
        let _ = event;
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
pub(crate) mod tests;
