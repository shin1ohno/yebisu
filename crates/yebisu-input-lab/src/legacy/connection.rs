//! The terminal's destination and what it is sent: the link, switches, the
//! paste barrier, the way from a generated input to the wire.
use std::collections::VecDeque;

use yebisu_input::Item;

use super::{
    Focus, Legacy, World, host,
    terminal::{Destination, GeneratedInput, hold},
};
use crate::{
    app::{App, Link},
    machine::Out,
    step::Step,
};

/// handoff.rs:21-25.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Stamp {
    pub selection: u16,
    pub destination: Destination,
}

/// `Handoff` (handoff.rs:27-116): the paste barrier. A selection exists here
/// only as the one-cell highlight a tap leaves, which blocks nothing, so it
/// is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Handoff {
    pub stamp: Option<Stamp>,
    preparing: bool,
    /// `workers`: a preparation runs, cancelled or not.
    working: bool,
    /// The paste that prepares is still the current one (`serial`).
    current: bool,
    refused_tail: bool,
    held: VecDeque<GeneratedInput>,
}

impl Handoff {
    /// handoff.rs:64-73.
    pub fn sync(&mut self, stamp: Option<Stamp>) {
        if self.stamp != stamp {
            self.cancel();
            self.stamp = stamp;
        }
    }
    /// handoff.rs:91-104.
    pub fn cancel(&mut self) {
        self.current = false;
        self.preparing = false;
        self.refused_tail = false;
        self.held.clear();
    }
    /// handoff.rs:105-115.
    fn hold(&mut self, event: GeneratedInput) -> bool {
        const EVENT_LIMIT: usize = 256;
        if self.refused_tail {
            return false;
        }
        if self.held.len() >= EVENT_LIMIT {
            self.cancel();
            return false;
        }
        self.held.push_back(event);
        true
    }
    pub fn waiting(&self) -> usize {
        self.held.len()
    }
    pub fn preparing(&self) -> bool {
        self.preparing
    }
    pub fn holds(&self, all: &mut String) {
        for event in &self.held {
            hold(&event.event, all);
        }
    }
}

impl Legacy {
    /// Something the person or the host did.
    pub(super) fn change(&mut self, step: Step, w: &mut World<'_>) {
        self.resized = w.app.waiting && (self.resized || step == Step::Resize);
        // `Sim::fit` also says `Frame`, for a layout and not for the host.
        if step != Step::Frame || !w.app.waiting {
            self.hear(step);
        }
        match step {
            Step::TapOpen(surface) => self.open_surface(surface, w),
            Step::TapClose => self.close_surface(w),
            Step::SwitchTab(_) => self.focus_tab(w),
            Step::SwitchHost => self.select_host(w),
            Step::Redial => self.start_connection(w),
            Step::Background => self.leave_front(w),
            Step::Return => self.return_front(w),
            Step::Resize => self.view_mut().asked = false,
            // No menu of 2c5fd08 owns the keyboard (menus take no focus).
            Step::Menu | Step::MenuGone => {}
            _ => {}
        }
        self.publish(w.app);
        self.poll(w);
        if std::mem::replace(&mut self.small, w.app.small) != w.app.small {
            // The window was laid out again after the step's frames.
            self.frames(w);
        }
    }

    /// Whether the pane that the host named last has its surface.
    fn hear(&mut self, step: Step) {
        let view = self.view_mut();
        match step {
            Step::AnswerEarly => view.unframed = true,
            Step::Answer
            | Step::RemoteFocus(_)
            | Step::Popup
            | Step::PopupGone
            | Step::Frame
            | Step::Drop
            | Step::Redial => view.unframed = false,
            _ => {}
        }
    }

    /// The reader's side (live.rs:61-200): the epoch moves whenever the
    /// destination it names changes, also to none and back.
    pub(super) fn publish(&mut self, app: &App) {
        let front = self.front(app);
        let view = self.view_mut();
        if view.published != front {
            view.published = front;
            view.epoch = view.epoch.saturating_add(1);
        }
        view.dirty = true;
    }

    /// terminal_input.rs:173-179: whether the frame has the size asked for.
    fn sync_view(&mut self, app: &App) {
        let next = self.destination(app);
        let sized = !(self.view().sized && self.view().asked && self.resized);
        // Live::keyboard_report_all, cleared by a disconnect (live.rs:151).
        let report_all = app.report_all && app.link == Link::Up;
        self.input_mut().sync(next, sized, report_all);
    }

    /// The draw's own sync (terminal_view.rs:365), whatever is open, after it
    /// asked for the window's size.
    pub(super) fn paint_sync(&mut self, app: &App) {
        if app.small {
            return; // Its canvas is not drawn.
        }
        if app.link != Link::Down && !self.view().navigating {
            self.view_mut().sized = true;
            self.view_mut().asked = true;
        }
        self.sync_view(app);
    }

    /// terminal_controls.rs:191-215.
    pub(super) fn refresh_terminal_input(&mut self, app: &App) {
        if self.input_modal()
            || self.find.is_some()
            || self.view().navigating
            || self.palette.is_open()
        {
            self.input_mut().detach();
            return;
        }
        self.sync_view(app);
    }

    /// handoff_view.rs:16-39.
    pub(super) fn sync_handoff(&mut self, app: &App) {
        let free = !self.input_modal()
            && self.find.is_none()
            && !self.find_handoff.paused
            && !self.view().navigating
            && !self.native_field_open();
        let stamp = if free {
            self.destination(app).map(|destination| Stamp {
                selection: self.selection,
                destination,
            })
        } else {
            None
        };
        self.handoff.sync(stamp);
    }

    /// terminal_controls.rs:216-245.
    pub(super) fn send_terminal(&mut self, event: GeneratedInput, w: &mut World<'_>) {
        if self.find.is_some() || self.find_handoff.paused {
            return;
        }
        self.refresh_terminal_input(w.app);
        self.sync_handoff(w.app);
        if self.handoff.preparing {
            // `hold_for_paste`.
            if !self.handoff.hold(event) {
                w.status("input refused behind paste");
            }
            return;
        }
        if !self.input_mut().queue(event) {
            w.status("input refused: disconnected or queue full");
            return;
        }
        self.flush_terminal(w);
    }

    /// terminal_controls.rs:246-272. The link takes what it is given: the
    /// reader and the app never disagree here.
    fn flush_terminal(&mut self, w: &mut World<'_>) {
        if self.find.is_some() || self.find_handoff.paused {
            return;
        }
        if self.input_modal() || self.view().navigating || self.palette.is_open() {
            self.input_mut().detach();
            return;
        }
        while let Some(event) = self.input_mut().next() {
            let Some(target) = self.input().destination else {
                break;
            };
            w.out.push(Out::Send(target.term, event));
        }
    }

    /// `poll_terminal` (terminal_view.rs:234-310) and `poll_find`, every
    /// 33 ms (app.rs:166-196).
    pub(super) fn poll(&mut self, w: &mut World<'_>) {
        self.poll_find(w);
        self.sync_handoff(w.app);
        if std::mem::take(&mut self.view_mut().dirty) {
            self.sync_view(w.app);
            self.finish_navigation(w.app);
            self.flush_terminal(w);
        }
    }

    /// board.rs:140-175: the answer, a refusal or a lost link ends it.
    fn finish_navigation(&mut self, app: &App) {
        if self.view().navigating && app.asked.is_none() {
            let view = self.view_mut();
            view.navigating = false;
            view.restore_keys = true;
        }
    }

    /// action_view.rs:42-90, a tap on a tab.
    fn focus_tab(&mut self, w: &mut World<'_>) {
        if w.app.link != Link::Up || w.app.popup || self.view().navigating {
            w.status("tab unavailable");
            w.out.push(Out::NotAsked);
            return;
        }
        self.view_mut().navigating = true;
        self.input_mut().detach();
        self.retire_palette();
    }

    /// board.rs:216-290 `select_host_kind_inner`: the other host's view,
    /// whose link stayed up, takes the place of this one.
    fn select_host(&mut self, w: &mut World<'_>) {
        self.transition(w, |this, w| {
            this.handoff.cancel();
            this.input_mut().detach();
            let discarded = this.input().requires_gesture();
            this.at = host(w.app.shown);
            this.input_mut().retain_discard(discarded);
            this.input_mut().detach();
            let view = this.view_mut();
            view.sized = false;
            // The lab comes back to the first tab, with its frame.
            view.unframed = false;
            view.needs_focus = true;
            view.restore_keys = true;
            this.selection = this.selection.saturating_add(1);
        });
    }

    /// terminal_view.rs:147-188 `start_herdr1_connection`.
    fn start_connection(&mut self, w: &mut World<'_>) {
        self.transition(w, |this, _| {
            let view = this.view_mut();
            view.generation = view.generation.saturating_add(1);
            view.input.discard();
            view.input.sync(None, true, false);
            view.navigating = false;
            view.sized = false;
            view.needs_focus = true;
        });
    }

    /// An iPad's Background inside its grace: the links stay, and the scene
    /// is inactive (app.rs:281-303, background_grace.rs:74-100,
    /// reconnect.rs:223-238).
    fn leave_front(&mut self, w: &mut World<'_>) {
        self.suspend_host_entry(true);
        self.transition(w, |_, _| {});
        self.active = false;
        // app.rs:327-338: the observer of the window's activation.
        self.drop_closing_press();
    }

    fn return_front(&mut self, w: &mut World<'_>) {
        self.suspend_host_entry(false);
        self.transition(w, |_, _| {});
        self.active = true;
    }

    /// handoff_view.rs:249-306 and 342-370: a finger tap is a press and a
    /// release on one cell. With Start: Drag, the default, the press starts
    /// a selection, which the release turns into a tap.
    pub(super) fn selection_tap(&mut self, w: &mut World<'_>) {
        if self.find.is_some() {
            // terminal_view.rs:581; GPUI focuses the terminal all the same.
            self.focus = Focus::Terminal;
            return;
        }
        if w.app.small {
            // shell/fit.rs:301: the note in its place only takes the focus.
            self.focus = Focus::Terminal;
            return;
        }
        self.transition(w, |this, w| {
            this.sync_handoff(w.app);
            this.focus = Focus::Terminal;
            if this.handoff.stamp.is_some() {
                this.handoff.cancel();
                this.input_mut().detach();
            } else if !this.find_handoff.paused {
                this.input_mut().fresh_gesture();
            }
        });
        if !self.find_handoff.paused {
            self.input_mut().fresh_gesture();
        }
        w.keyboard();
    }

    // Paste.

    /// handoff_view.rs:86-160 `start_paste`, Herdr 1.
    pub(super) fn start_paste(&mut self, w: &mut World<'_>) {
        self.transition(w, |this, w| {
            this.refresh_terminal_input(w.app);
            this.sync_handoff(w.app);
            if this.handoff.stamp.is_none() {
                return;
            }
            if this.handoff.working || !this.input().ready {
                w.status("paste refused: preparation busy or frame pending");
                this.handoff.refused_tail = this.handoff.preparing;
                return;
            }
            this.input_mut().discard();
            // Explicit Paste resumes input (docs/p8-contract.md, settled P8).
            this.input_mut().fresh_gesture();
            this.flush_terminal(w);
            this.handoff.preparing = true;
            this.handoff.working = true;
            this.handoff.current = true;
            w.out.push(Out::Paste);
        });
    }

    /// handoff_view.rs:160-233: the clipboard was read and prepared, or not.
    pub(super) fn paste_prepared(&mut self, ok: bool, w: &mut World<'_>) {
        self.sync_handoff(w.app);
        // The upload publishes into the slot it reserved, if its target is
        // still the same.
        let target = self
            .handoff
            .stamp
            .filter(|_| self.handoff.current && ok)
            .map(|stamp| stamp.destination.term);
        self.handoff.working = false;
        if !self.handoff.current {
            return;
        }
        self.handoff.preparing = false;
        self.handoff.refused_tail = false;
        let Some(term) = target else {
            self.handoff.cancel();
            w.status("paste failed");
            return;
        };
        w.out.push(Out::Send(term, Item::Paste(1)));
        for event in std::mem::take(&mut self.handoff.held) {
            self.send_terminal(event, w);
        }
    }

    pub(super) fn settle_handoff(&mut self) {
        let (epoch, selection) = (self.view().epoch, self.selection);
        if let Some(stamp) = &mut self.handoff.stamp {
            stamp.selection = u16::from(stamp.selection == selection);
            stamp.destination.settle(epoch);
        }
        for event in &mut self.handoff.held {
            event.destination.settle(epoch);
        }
    }
}
