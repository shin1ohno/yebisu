//! The find bar over a Herdr 2 terminal (issue 89). The core has no search:
//! the connection's worker reads the terminal's history (`core/find.rs`) and
//! this asks it, scrolls the terminal to the match and marks the rows drawn.
use super::{Search, adapter, rows::Matcher};
use crate::{
    app::Smoke,
    core::{
        Command,
        find::{Answers, Ask, Found},
    },
    terminal_view::TerminalView,
};
use gpui::Context;
use sheprd_backend::Size;
use sheprd_client::{
    protocol::{
        ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, PaneSurfaceFrame,
        PaneSurfacePane,
    },
    scrollback::{CopySearchResult, TextPoint, TextRange},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// The history travels before the first answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(12);
/// The reader's rows do not change under an answer, as Herdr 1's do.
const REVISION: u64 = 0;

/// A Herdr 2 find bar's side of the search.
#[derive(Default)]
pub(crate) struct CoreFind {
    /// The reader ends when this is dropped with the bar.
    answers: Arc<Answers>,
    asked: u64,
    /// The rows searched for the answer shown.
    searched: u64,
}

/// The rows of `pane`, history and screen.
fn all_rows(pane: &PaneSurfacePane) -> u64 {
    let height = u64::from(pane.inner_rect.height);
    height + pane.scroll.map_or(0, |s| s.max_offset_from_bottom)
}

/// `row` of a reader that searched `searched` rows, as a row of a pane with
/// `rows`: both end at the same line, and the longer one starts earlier.
fn shifted(row: u32, searched: u64, rows: u64) -> Option<u32> {
    let from_end = searched.checked_sub(u64::from(row))?;
    u32::try_from(rows.checked_sub(from_end)?).ok()
}

/// The wheel turn that shows `row` in the middle of `pane`, when it is
/// outside. A program that reads the wheel would take it: none for it.
fn wheel_to(pane: &PaneSurfacePane, row: u32) -> Option<ClientPaneInputEvent> {
    let scroll = pane.scroll.filter(|_| !pane.mouse_reporting)?;
    let (row, height) = (u64::from(row), u64::from(pane.inner_rect.height));
    let top = scroll
        .max_offset_from_bottom
        .saturating_sub(scroll.offset_from_bottom);
    if (top..top + height).contains(&row) {
        return None;
    }
    let middle = row.saturating_sub(height / 2);
    let offset = scroll.max_offset_from_bottom.saturating_sub(middle);
    let (kind, lines) = if offset > scroll.offset_from_bottom {
        (
            ClientMouseKind::ScrollUp,
            offset - scroll.offset_from_bottom,
        )
    } else {
        (
            ClientMouseKind::ScrollDown,
            scroll.offset_from_bottom - offset,
        )
    };
    (lines > 0).then(|| ClientPaneInputEvent::Mouse {
        kind,
        position: ClientMousePosition::Cell { column: 0, row: 0 },
        geometry: None,
        modifiers: 0,
        lines: u16::try_from(lines).unwrap_or(u16::MAX),
    })
}

/// The answer as the bar keeps it: only the current match, by the pane's id.
fn result(pane: String, found: &Found) -> CopySearchResult {
    let current = found.current;
    CopySearchResult {
        pane_id: pane,
        content_revision: REVISION,
        matches: current.iter().map(|(_, range)| *range).collect(),
        total: current.map_or(0, |_| found.total),
        current: current.map(|_| 0),
        current_global: current.map(|(index, _)| index),
    }
}

/// The matches in the rows drawn of `pane`, in the pane's rows, with the
/// number of the current one.
pub(crate) fn drawn(
    surface: &PaneSurfaceFrame,
    pane: &PaneSurfacePane,
    search: &Search,
    core: &CoreFind,
) -> (Vec<TextRange>, Option<usize>) {
    let mut matcher = Matcher::new(&search.query);
    let rect = pane.inner_rect;
    let width = usize::from(surface.frame.width).max(1);
    let top = crate::find_view::viewport_top(pane);
    for row in 0..rect.height {
        let start = usize::from(rect.y + row) * width + usize::from(rect.x);
        let cells = surface
            .frame
            .cells
            .get(start..start + usize::from(rect.width));
        matcher.row(top + u32::from(row), cells.unwrap_or_default());
    }
    let found = matcher.finish();
    let at = search.result.as_ref().and_then(|r| r.current_match());
    let at = at.and_then(|at| {
        Some(TextPoint {
            row: shifted(at.start.row, core.searched, all_rows(pane))?,
            ..at.start
        })
    });
    let current = found.iter().position(|range| Some(range.start) == at);
    (found, current)
}

impl CoreFind {
    fn ask(
        &mut self,
        terminal: &TerminalView,
        pane: &PaneSurfacePane,
        search: &mut Search,
    ) -> bool {
        let rows = all_rows(pane);
        let shown = crate::find_view::viewport_top(pane) + u32::from(pane.inner_rect.height);
        let cursor = TextPoint { row: shown, col: 0 };
        let Some(params) = search.next(REVISION, cursor) else {
            return false;
        };
        let sent = Size::new(pane.inner_rect.width, pane.inner_rect.height)
            .ok()
            .zip(terminal.core.as_ref())
            .and_then(|(size, core)| {
                self.asked += 1;
                let id = format!("core-find-{}", self.asked);
                let ask = Ask {
                    id: id.clone(),
                    pane: params.pane_id.clone(),
                    query: params.query.clone(),
                    direction: params.direction,
                    previous: params.previous,
                    above_end: u32::try_from(rows.saturating_sub(u64::from(shown))).ok()?,
                    rows,
                    size,
                    answers: Arc::downgrade(&self.answers),
                };
                core.send(Command::Find(ask)).ok().map(|()| id)
            });
        match sent {
            Some(id) => search.sent(id, &params, Instant::now()),
            None => search.send_failed(),
        }
        true
    }
}

impl Smoke {
    /// `poll_find` for a Herdr 2 terminal: the same bar and the same states.
    pub(crate) fn poll_core_find(&mut self, cx: &mut Context<Self>) {
        let terminal = &self.terminal;
        let Some(bar) = self.find.as_mut() else {
            return;
        };
        let target = &terminal.reconnect.target;
        let scope = adapter::scope(&terminal.live, target, terminal.link.generation);
        let valid = crate::find_view::available(terminal)
            && Arc::ptr_eq(&bar.inbox, &terminal.link.inbox)
            && scope.as_ref() == Some(&bar.search.scope);
        let (true, Some(core)) = (valid, bar.core.as_mut()) else {
            self.retire_find(cx);
            self.terminal.needs_focus = true;
            cx.notify();
            return;
        };
        let id = &bar.search.scope.pane;
        let Some(pane) = crate::find_view::pane(&terminal.live, id).cloned() else {
            return;
        };
        if bar.search.expire(Instant::now()) {
            cx.notify();
        }
        if let Some((id, answer)) = core.answers.take() {
            let scope = bar.search.scope.clone();
            let found = answer.as_ref().ok().copied();
            let answer = answer.map(|found| result(scope.pane.clone(), &found));
            if bar.search.answer(&scope, &id, answer) {
                if let Some((found, (_, at))) = found.and_then(|f| Some((f, f.current?))) {
                    core.searched = found.rows;
                    let wheel = shifted(at.start.row, found.rows, all_rows(&pane))
                        .and_then(|row| wheel_to(&pane, row));
                    let destination = crate::terminal_input::destination(
                        &terminal.live,
                        terminal.link.generation,
                    );
                    if let (Some(event), Some(destination), Some(session)) =
                        (wheel, destination, &terminal.core)
                        && session
                            .send(Command::Wheel {
                                destination,
                                pane: scope.pane,
                                event,
                            })
                            .is_err()
                    {
                        bar.search.state = super::State::SendFailed;
                    }
                }
                cx.notify();
            }
        }
        if core.ask(terminal, &pane, &mut bar.search) {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "core_find_tests.rs"]
pub(crate) mod tests;
