//! Local selection and a bounded asynchronous paste barrier.
use crate::{
    handoff_view::{copy_mode::CopyMode, long_selection::Long, select_all::Reading},
    terminal_input::{Destination, GeneratedInput},
    terminal_painter::{Highlight, Tint},
};
use sheprd_client::{
    clipboard::ClipboardImageCancellation,
    protocol::{ClientPaneInputEvent, FrameData, PaneSurfaceFrame},
};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[path = "handoff_cells.rs"]
pub(crate) mod cells;
#[path = "handoff_image.rs"]
pub(crate) mod pictures;

pub(crate) const CORE_IMAGE_LIMIT: usize = 2 * 1024 * 1024;
pub(crate) const TEXT_LIMIT: usize = 2 * 1024 * 1024;
pub(crate) const IMAGE_LIMIT: usize = 128 * 1024 * 1024;
pub(crate) const PIXEL_LIMIT: u64 = 64 * 1024 * 1024;
pub(crate) const EVENT_LIMIT: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub selection: u64,
    pub destination: Destination,
}
#[derive(Default)]
pub(crate) struct Handoff {
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub qa_image_ready: bool,
    #[cfg(test)]
    pub clipboard_reads: usize,
    #[cfg(test)]
    pub publication_gate: Option<AsyncPublicationGate>,
    #[cfg(test)]
    pub clipboard_writes: usize,
    #[cfg(test)]
    pub completion_gate: Option<gpui::Task<()>>,
    pub touch_owner: Option<TouchOwner>,
    /// A finger held on a terminal cell that may still drag out a range
    /// (handoff_view/hold_selection.rs). Cleared by every `cancel`.
    pub hold: Option<Hold>,
    /// A press on a program that reads the mouse, until its release
    /// (terminal_tap.rs). Cleared by every `cancel`.
    pub click: Option<crate::terminal_tap::Click>,
    /// A scroll thumb being dragged (terminal_wheel/scrollbar.rs). Cleared by
    /// every `cancel`.
    pub thumb: Option<crate::terminal_wheel::scrollbar::ThumbDrag>,
    pub stamp: Option<Stamp>,
    pub selection: Option<Selection>,
    /// What `selection` is the part on screen of, when it is longer
    /// (handoff_view/long_selection.rs).
    pub long: Option<Long>,
    /// A cursor that keys move to select text (handoff_view/copy_mode.rs).
    pub copy_mode: Option<CopyMode>,
    /// The text Copy waits for after Select All.
    pub reading: Option<Arc<Reading>>,
    pub select_mode: bool,
    pub passive_highlight: bool,
    pub keep_highlight_on_key: bool,
    pub second_press: crate::terminal_view::second_press::SecondPress,
    /// The last terminal press may be a plain tap (no Select, one click).
    pub tap_to_type: bool,
    /// The cell of a press that hides the keyboard if released there
    /// (handoff_view/tap_keyboard.rs).
    pub keyboard_press: Option<(u16, u16)>,
    pub drag_select: bool,
    pub copy_on_select: bool,
    pub clear_after_copy: bool,
    /// Control-V in an agent is the program's, no paste.
    pub control_v_program: bool,
    pub serial: u64,
    pub preparing: bool,
    // Count workers even after cancellation, so repeated switching stays bounded.
    pub workers: usize,
    #[cfg(test)]
    pub core_timeout: Option<std::time::Duration>,
    #[cfg(test)]
    pub core_test: Option<Arc<crate::handoff_ticket::TestHooks>>,
    pub core_ticket: Option<crate::handoff_ticket::PasteTicket>,
    pub cancellation: Option<ClipboardImageCancellation>,
    /// Set when a paste of files to a Herdr 1 host ends early: its worker
    /// reads and uploads no more of them.
    pub stop: Option<Arc<AtomicBool>>,
    pub held: VecDeque<GeneratedInput>,
    pub refused_tail: bool,
    /// `preparing` is for a message of the compose sheet, which ends by its
    /// own rules (shell/compose_sheet/send.rs).
    pub message: bool,
}
impl Handoff {
    pub fn sync(&mut self, stamp: Option<Stamp>) {
        if self.stamp != stamp {
            self.cancel();
            self.selection = None;
            self.select_mode = false; // A selection belongs to one destination.
            self.passive_highlight = false;
            self.stamp = stamp;
        }
    }
    pub fn blocks_input(&self) -> bool {
        self.select_mode
            || self.copy_mode.is_some()
            || (self.selection.is_some() && !self.passive_highlight)
    }
    /// Only a fresh terminal-owned key exits selection; paste FIFO is untouched.
    pub fn resume_typing(&mut self) {
        self.second_press.forget();
        self.touch_owner = None;
        self.hold = None;
        self.copy_mode = None;
        self.select_mode = false;
        self.passive_highlight = self.keep_highlight_on_key;
        if self.keep_highlight_on_key {
            if let Some(selection) = &mut self.selection {
                selection.dragging = false;
            }
        } else {
            self.selection = None;
        }
    }
    pub fn cancel(&mut self) {
        self.touch_owner = None;
        self.hold = None;
        self.copy_mode = None;
        self.click = None;
        self.thumb = None;
        if let Some(ticket) = self.core_ticket.take() {
            ticket.cancel();
        }
        if let Some(c) = self.cancellation.take() {
            c.cancel();
        }
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Release);
        }
        self.serial = self.serial.wrapping_add(1);
        self.preparing = false;
        self.message = false;
        self.refused_tail = false;
        self.held.clear();
    }
    /// A tap or a selection takes the terminal: it ends a paste, but not a
    /// message of the compose sheet and the keys typed behind it.
    pub fn yield_to_touch(&mut self) {
        if self.message {
            self.touch_owner = None;
            self.hold = None;
            self.copy_mode = None;
        } else {
            self.cancel();
        }
    }
    pub fn hold(&mut self, event: GeneratedInput) -> bool {
        if self.refused_tail {
            return false;
        }
        let bytes = |input: &GeneratedInput| match &input.event {
            ClientPaneInputEvent::TextCommit(text) => text.len(),
            _ => 0,
        };
        let held: usize = self.held.iter().map(bytes).sum();
        if held > 0 && held + bytes(&event) > TEXT_LIMIT {
            self.cancel();
            return false;
        }
        if self.held.len() >= EVENT_LIMIT {
            self.join_held();
        }
        if self.held.len() >= EVENT_LIMIT {
            if self.message {
                // The message and what was typed first still go. Nothing after
                // a refused key does.
                self.refused_tail = true;
            } else {
                self.cancel();
            }
            return false;
        }
        self.held.push_back(event);
        true
    }

    /// Makes one event of each run of typed letters for one place. A full
    /// queue behind a slow paste is nearly always such a run.
    fn join_held(&mut self) {
        let mut joined: VecDeque<GeneratedInput> = VecDeque::new();
        for next in self.held.drain(..) {
            let taken = joined.back_mut().is_some_and(|last| {
                last.destination == next.destination
                    && crate::link::join_typed(&mut last.event, &next.event)
            });
            if !taken {
                joined.push_back(next);
            }
        }
        self.held = joined;
    }
}

/// A finger drag claimed in Select mode (handoff_view/touch_selection.rs):
/// the geometry its cells were mapped with, and the window-activation
/// subscription that drops it. Cleared by every `cancel`.
pub(crate) struct TouchOwner {
    pub geometry: crate::input_geometry::InputGeometry,
    pub _activation: gpui::Subscription,
}

/// A long press on the terminal that took the edit menu path: touch and
/// hold, then drag (handoff_view/hold_selection.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// The finger rests on `cell`; no range yet, the menu is up.
    Armed { cell: (u16, u16) },
    /// The finger left its cell: the range from there follows it.
    Selecting,
}

#[derive(Clone)]
pub(crate) struct Selection {
    pub frame: Arc<FrameData>,
    pub anchor: (u16, u16),
    pub end: (u16, u16),
    pub dragging: bool,
}
impl Selection {
    fn row(&self, row: u16) -> &[sheprd_client::protocol::CellData] {
        let start = usize::from(row) * usize::from(self.frame.width);
        self.frame
            .cells
            .get(start..start + usize::from(self.frame.width))
            .unwrap_or(&[])
    }

    pub fn spans(&self) -> Vec<(u16, Range<u16>)> {
        self.spans_in(0..self.frame.width)
    }

    /// The spans inside the pane or popup of `surface` the selection is in.
    pub fn surface_spans(&self, surface: &PaneSurfaceFrame) -> Vec<(u16, Range<u16>)> {
        self.spans_in(self.surface_columns(surface))
    }

    /// Whether `frame` still shows this selection, whose cells are `spans`:
    /// the same size, and the same cells in every span. Output elsewhere (a
    /// status line, a spinner, the cursor) does not move the text covered.
    pub fn shown_at(&self, frame: &FrameData, spans: Vec<(u16, Range<u16>)>) -> bool {
        if frame.width != self.frame.width || frame.height != self.frame.height {
            return false;
        }
        let width = usize::from(frame.width);
        spans.into_iter().all(|(row, columns)| {
            let start = usize::from(row) * width;
            let cells = start + usize::from(columns.start)..start + usize::from(columns.end);
            match (frame.cells.get(cells.clone()), self.frame.cells.get(cells)) {
                (Some(now), Some(then)) => now == then,
                _ => false,
            }
        })
    }

    #[cfg(test)]
    pub fn shown_in(&self, frame: &FrameData) -> bool {
        self.shown_at(frame, self.spans())
    }

    fn spans_in(&self, columns: Range<u16>) -> Vec<(u16, Range<u16>)> {
        let (mut a, mut b) = if (self.anchor.1, self.anchor.0) <= (self.end.1, self.end.0) {
            (self.anchor, self.end)
        } else {
            (self.end, self.anchor)
        };
        let start = cells::continuations(self.row(a.1));
        let end = cells::continuations(self.row(b.1));
        while a.0 > columns.start && start.get(usize::from(a.0)).copied().unwrap_or(false) {
            a.0 -= 1;
        }
        while b.0.saturating_add(1) < columns.end
            && end.get(usize::from(b.0 + 1)).copied().unwrap_or(false)
        {
            b.0 += 1;
        }
        (a.1..=b.1)
            .map(|row| {
                let left = if row == a.1 { a.0 } else { columns.start };
                let right = if row == b.1 {
                    b.0.saturating_add(1)
                } else {
                    columns.end
                };
                (row, left..right)
            })
            .collect()
    }

    fn surface_columns(&self, surface: &PaneSurfaceFrame) -> Range<u16> {
        if surface.popup.is_none()
            && let Some(rect) = surface
                .panes
                .iter()
                .map(|pane| pane.inner_rect)
                .find(|rect| {
                    [self.anchor, self.end]
                        .into_iter()
                        .all(|(x, y)| crate::terminal::in_rect(*rect, x, y))
                })
        {
            return rect.x..rect.x.saturating_add(rect.width);
        }
        0..self.frame.width
    }

    pub fn surface_text(&self, surface: &PaneSurfaceFrame, join_wrapped: bool) -> Option<String> {
        let columns = self.surface_columns(surface);
        if join_wrapped {
            self.text_as_one_line(columns)
        } else if columns == (0..self.frame.width) {
            self.text()
        } else {
            self.text_in(self.spans_in(columns))
        }
    }

    /// The text of a frame that is one pane and nothing else.
    pub fn whole_text(&self, join_wrapped: bool) -> Option<String> {
        if join_wrapped {
            self.text_as_one_line(0..self.frame.width)
        } else {
            self.text()
        }
    }

    pub fn text(&self) -> Option<String> {
        self.text_in(self.spans())
    }

    fn text_in(&self, spans: Vec<(u16, Range<u16>)>) -> Option<String> {
        let mut text = String::new();
        for (row, cols) in spans {
            if !text.is_empty() {
                text.push('\n');
            }
            for (col, _, cell) in cells::graphemes(self.row(row)) {
                if !cols.contains(&(col as u16)) {
                    continue;
                }
                if text.len().saturating_add(cell.symbol.len()) > TEXT_LIMIT {
                    return None;
                }
                text.push_str(&cell.symbol);
            }
        }
        Some(text)
    }
    /// Match the fork's right-edge test. The cell wire format does not carry
    /// the emulator's wrap flag, so a glyph filling the edge implies wrapping.
    fn text_as_one_line(&self, columns: Range<u16>) -> Option<String> {
        let mut text = String::new();
        let mut previous_filled = false;
        let left = usize::from(columns.start);
        let edge = usize::from(columns.end);
        for (index, (row, selected)) in self.spans_in(columns).into_iter().enumerate() {
            if index > 0 && !previous_filled {
                text.push('\n');
            }
            let start = usize::from(selected.start).max(left);
            let end = usize::from(selected.end).min(edge);
            let cells = self.row(row).get(left..end)?;
            let line_start = text.len();
            previous_filled = false;
            for (col, width, cell) in cells::graphemes(cells) {
                if col + left < start {
                    continue;
                }
                if text.len().saturating_add(cell.symbol.len()) > TEXT_LIMIT {
                    return None;
                }
                previous_filled =
                    end == edge && col + left + width == edge && !cell.symbol.trim().is_empty();
                text.push_str(&cell.symbol);
            }
            if end == edge {
                text.truncate(line_start + text[line_start..].trim_end().len());
            }
        }
        (text.len() <= TEXT_LIMIT).then_some(text)
    }
    #[cfg(test)]
    pub fn highlights(&self) -> Vec<Highlight> {
        self.highlights_in(0..self.frame.width)
    }

    pub fn surface_highlights(&self, surface: &PaneSurfaceFrame) -> Vec<Highlight> {
        self.highlights_in(self.surface_columns(surface))
    }

    fn highlights_in(&self, columns: Range<u16>) -> Vec<Highlight> {
        self.spans_in(columns)
            .into_iter()
            .map(|(row, columns)| Highlight {
                row,
                columns,
                tint: Tint::Selection,
            })
            .collect()
    }
}

pub(crate) enum Payload {
    Text(String),
    Image(Vec<u8>),
}
pub(crate) enum Prepared {
    Text(String),
    Image(Vec<u8>),
}
pub(crate) fn prepare(payload: Payload, limit: usize) -> crate::Result<Prepared> {
    let fail = |s: &str| crate::Error::Ssh(format!("Paste refused: {s}"));
    match payload {
        Payload::Text(text) if text.len() <= TEXT_LIMIT => Ok(Prepared::Text(text)),
        Payload::Text(_) => Err(fail("text exceeds 2 MiB")),
        Payload::Image(bytes) => pictures::png(bytes, limit)
            .map(Prepared::Image)
            .map_err(fail),
    }
}
impl Prepared {
    pub fn publish(
        self,
        upload: sheprd_client::clipboard::ClipboardImageUpload,
    ) -> sheprd_client::Result<()> {
        match self {
            Self::Text(text) => upload.complete_input(ClientPaneInputEvent::Paste(text)),
            Self::Image(bytes) => upload.complete("png", bytes),
        }
    }
}
#[cfg(test)]
#[path = "handoff_orientation_tests.rs"]
mod orientation_tests;
#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;

// Test-only scheduling seam in the real publication worker, never the UI thread.
#[cfg(test)]
pub(crate) struct PublicationGate {
    pub entered: std::sync::mpsc::SyncSender<()>,
    pub release: std::sync::mpsc::Receiver<()>,
}
#[cfg(test)]
impl PublicationGate {
    pub fn wait(self) -> crate::Result<()> {
        self.entered.send(()).map_err(|_| crate::Error::CoreQueue)?;
        self.release
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| crate::Error::CoreQueue)
    }
}

#[cfg(test)]
#[derive(Default)]
struct GateState {
    entered: bool,
    released: bool,
    waker: Option<std::task::Waker>,
}
#[cfg(test)]
pub(crate) struct AsyncPublicationGate(Arc<std::sync::Mutex<GateState>>);
#[cfg(test)]
pub(crate) struct PublicationControl(Arc<std::sync::Mutex<GateState>>);
#[cfg(test)]
impl AsyncPublicationGate {
    pub fn new() -> (Self, PublicationControl) {
        let state = Arc::new(std::sync::Mutex::new(GateState::default()));
        (Self(state.clone()), PublicationControl(state))
    }
}
#[cfg(test)]
impl Future for AsyncPublicationGate {
    type Output = ();
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.entered = true;
        if state.released {
            std::task::Poll::Ready(())
        } else {
            state.waker = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}
#[cfg(test)]
impl PublicationControl {
    pub fn entered(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).entered
    }
    pub fn release(self) {
        let wake = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            state.released = true;
            state.waker.take()
        };
        if let Some(waker) = wake {
            waker.wake();
        }
    }
}
