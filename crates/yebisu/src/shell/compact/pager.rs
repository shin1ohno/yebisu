use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    board::{Navigation, Target, snapshot},
    core::Command,
    shell::style::{color, metric, text},
};
use gpui::{
    AnyElement, Context, DispatchPhase, HitboxBehavior, MouseButton, Role, TouchDragEvent,
    TouchPhase, WeakEntity, Window, canvas, div, prelude::*, px, rgb,
};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::TryLockError;
use yebisu_parity::gesture::PageTurn;

// PanePager.dc.html:122 and Compact.dc.html:35.
const PAGER_LABEL_GAP: f32 = 4.0;
const MAX_DOTS: usize = 3;

// bf7a14860, ipad_keys/band.rs:271 (points).
const SWIPE_MIN: f32 = 32.0;
const TAP_SLOP: f32 = 8.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    At(usize),
    Next,
    Previous,
}

impl Page {
    fn index(self, current: usize, count: usize) -> Option<usize> {
        if current >= count {
            return None;
        }
        let index = match self {
            Self::At(index) => index,
            Self::Next => (current + 1) % count,
            Self::Previous => current.checked_sub(1).unwrap_or(count - 1),
        };
        (index < count && index != current).then_some(index)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Panes {
    tab: String,
    ids: Vec<String>,
    focused: usize,
}

impl Panes {
    fn from_snapshot(snapshot: &ClientShellSnapshot) -> Option<Self> {
        let tab = snapshot.focused_tab_id.as_ref()?;
        let workspace = snapshot.focused_workspace_id.as_ref()?;
        let panes: Vec<_> = snapshot
            .panes
            .iter()
            .filter(|pane| &pane.tab_id == tab && &pane.workspace_id == workspace)
            .collect();
        let focused = panes.iter().position(|pane| {
            snapshot
                .focused_pane_id
                .as_ref()
                .map_or(pane.focused, |id| *id == pane.pane_id)
        })?;
        let ids = panes.into_iter().map(|pane| pane.pane_id.clone()).collect();
        Some(Self {
            tab: tab.clone(),
            ids,
            focused,
        })
    }

    fn label(&self, index: usize) -> String {
        format!("Pane {} of {}", index + 1, self.ids.len())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::shell) struct Pager {
    host: String,
    generation: u64,
    boot: String,
    core: bool,
    panes: Panes,
}

/// A pane change that met the reader thread's lock on the mailbox.
#[derive(Debug)]
pub(super) struct Waiting {
    shown: Pager,
    index: usize,
}

impl Smoke {
    pub(in crate::shell) fn pager_available_at(&self, window: &Window) -> bool {
        let viewport = window.viewport_size();
        let size = crate::layout::Size::new(viewport.width.into(), viewport.height.into());
        // The keyboard, not the band: with one pane there is no band, yet a
        // split made while the keyboard is up still shows one pane at a time.
        self.compact_window_at(window)
            || self.pager_keyboard_now(size, &self.platform_insets(window).ime)
    }

    /// Whether the focused tab has two or more panes to page through. The
    /// pager band above a docked keyboard is drawn only then (owner decision
    /// 2026-11-29): one pane would leave it an empty 52 pt strip. It reads
    /// the latest snapshot alone, not `pager`'s gates (popup, input modal,
    /// a frame not yet coherent), so the band, and the terminal's height
    /// with it, do not flicker while those come and go.
    pub(in crate::shell) fn pager_has_pages(&self) -> bool {
        self.terminal
            .live
            .snapshot
            .as_deref()
            .and_then(Panes::from_snapshot)
            .is_some_and(|panes| panes.ids.len() >= 2)
    }

    pub(in crate::shell) fn pager(&self) -> Option<Pager> {
        // The pane map only looks: the pager's row stays under it, or the
        // terminal would grow and be resized.
        let modal = self.input_modal() && !self.pane_map_open();
        if !self.terminal.live.connected || modal {
            return None;
        }
        let (snapshot, surface) = self.terminal.coherent_frame()?;
        if surface.popup.is_some() {
            return None;
        }
        let mut panes = Panes::from_snapshot(&snapshot)?;
        if panes.ids.len() < 2 {
            return None;
        }
        let core = self.terminal.core_mode;
        if core {
            // The wire-shaped client snapshot calls every Core tab "core".
            // Use the worker's actual tab ID to fence a delayed touch.
            let tab = self.core_tabs().into_iter().find(|tab| tab.active)?;
            if tab.panes != panes.ids || tab.focused_pane != panes.focused {
                return None;
            }
            panes.tab = tab.id;
        }
        Some(Pager {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            boot: snapshot.boot_id.clone(),
            core,
            panes,
        })
    }

    pub(in crate::shell) fn render_pane_pager(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.pager().map(|pager| pager.render(cx))
    }
}

impl Pager {
    /// How many panes the tab has.
    pub(in crate::shell) fn count(&self) -> usize {
        self.panes.ids.len()
    }

    pub(super) fn render(self, cx: &mut Context<Smoke>) -> AnyElement {
        let pager = self;
        let focused = pager.panes.focused;
        let count = pager.panes.ids.len();
        let owner = cx.weak_entity();
        let mut row = drag_target(
            div()
                .id("shell-pane-pager")
                .debug_selector(|| "shell-pane-pager".into())
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .min_w_0()
                .h(px(metric::TOUCH))
                .flex_none()
                .overflow_hidden(),
            owner.clone(),
            pager.clone(),
            None,
        )
        .child(
            div()
                .mr(px(PAGER_LABEL_GAP))
                .whitespace_nowrap()
                .text_points(text::SECONDARY)
                .child(pager.panes.label(focused)),
        );
        let first = focused
            .saturating_sub(1)
            .min(count.saturating_sub(MAX_DOTS));
        for index in first..count.min(first + MAX_DOTS) {
            let shown = pager.clone();
            let dot = div()
                .id(("shell-pane-dot", index))
                .debug_selector(move || format!("shell-pane-dot-{index}"))
                .role(Role::Button)
                .aria_label(pager.panes.label(index))
                .aria_selected(index == focused)
                .size(px(metric::TOUCH))
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(metric::SMALL_DOT))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(color::TEXT))
                        .when(index == focused, |dot| dot.bg(rgb(color::TEXT))),
                )
                .children(match index {
                    0 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_1, "Pane 1"),
                    1 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_2, "Pane 2"),
                    // N panes: the dots past the first two.
                    2 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_3, "Pane 3"),
                    3 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_4, "Pane 4"),
                    4 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_5, "Pane 5"),
                    5 => crate::qa_ax::mark(crate::qa_ax::ids::PAGER_PANE_6, "Pane 6"),
                    _ => None,
                })
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.turn_pane_page(&shown, Page::At(index), window, cx);
                }));
            row = row.child(drag_target(
                dot,
                owner.clone(),
                pager.clone(),
                Some(Page::At(index)),
            ));
        }
        row.into_any_element()
    }
}

impl Smoke {
    fn turn_pane_page(
        &mut self,
        shown: &Pager,
        page: Page,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.pager_available_at(window) {
            self.focus_page(shown, page, cx);
        }
    }

    /// Goes one pane on or back in the tab that `shown` was read from, in
    /// every layout: the header swipe's end.
    pub(in crate::shell) fn turn_header_page(
        &mut self,
        shown: &Pager,
        turn: PageTurn,
        cx: &mut Context<Self>,
    ) {
        let page = match turn {
            PageTurn::Next => Page::Next,
            PageTurn::Previous => Page::Previous,
        };
        self.focus_page(shown, page, cx);
    }

    /// Goes to the pane `id` of the drawn tab, as its dot does: a tap on it in
    /// a split. False when that pane is not there, has the focus already, or
    /// cannot take it now (a sheet, a popup, another pane on its way).
    pub(crate) fn focus_drawn_pane(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(shown) = self.pager().filter(|_| self.terminal.navigating.is_none()) else {
            return false;
        };
        let Some(index) = shown.panes.ids.iter().position(|pane| pane == id) else {
            return false;
        };
        self.focus_page(&shown, Page::At(index), cx)
    }

    fn focus_page(&mut self, shown: &Pager, page: Page, cx: &mut Context<Self>) -> bool {
        // Only the latest request counts.
        self.shell.single_pane.compact.waiting = None;
        if self.pager().as_ref() != Some(shown) {
            return false;
        }
        let Some(index) = page.index(shown.panes.focused, shown.panes.ids.len()) else {
            return false;
        };
        let pane = &shown.panes.ids[index];
        // An overlapping click while the peer acknowledges this focus is a no-op.
        if !shown.core
            && self.terminal.navigating.as_ref().is_some_and(|navigation| {
                navigation.boot == shown.boot
                    && matches!(&navigation.target, Target::Agent(id) if id == pane)
            })
        {
            return false;
        }
        let result = if shown.core {
            self.try_core_command(Command::FocusAddress(pane.clone()))
        } else {
            self.input_transition(|this| this.focus_herdr1_page(shown, index))
        };
        let sent = result.is_ok();
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
        sent
    }

    /// Asks again, once the current effects settle, for the pane change that
    /// met a busy mailbox. Called from every draw, as Find's own retry is
    /// (issue #160). A tab that changed meanwhile refuses it (`focus_page`),
    /// and it never drops text that is being composed.
    pub(crate) fn schedule_page_retry(&self, window: &Window, cx: &mut Context<Self>) {
        if self.shell.single_pane.compact.waiting.is_none() {
            return;
        }
        cx.defer_in(window, |this, _, cx| {
            let Some(Waiting { shown, index }) = this.shell.single_pane.compact.waiting.take()
            else {
                return;
            };
            if this.terminal.input.composition.marked.is_none() {
                this.focus_page(&shown, Page::At(index), cx);
            }
        });
    }

    fn focus_herdr1_page(&mut self, shown: &Pager, index: usize) -> crate::Result<()> {
        let unavailable = || crate::Error::Ssh("Pane unavailable; try again".into());
        let id = shown.panes.ids.get(index).ok_or_else(unavailable)?;
        let terminal = &mut self.terminal;
        let mut live = match terminal.link.inbox.try_lock() {
            Ok(live) => live,
            // The reader applies a publication. The UI thread never waits for
            // it, and a tap or a swipe is not lost to it.
            Err(TryLockError::WouldBlock) => {
                self.shell.single_pane.compact.waiting = Some(Waiting {
                    shown: shown.clone(),
                    index,
                });
                return Ok(());
            }
            Err(TryLockError::Poisoned(_)) => return Err(unavailable()),
        };
        let current = snapshot(&live).ok_or_else(unavailable)?;
        if !live.connected
            || live.version_mismatch.get().is_some()
            || live
                .surface
                .as_ref()
                .is_some_and(|surface| surface.popup.is_some())
            || terminal.navigating.is_some()
            || current.boot_id != shown.boot
            || Panes::from_snapshot(current).as_ref() != Some(&shown.panes)
        {
            return Err(unavailable());
        }
        let handle = terminal.link.handle.as_ref().ok_or_else(unavailable)?;
        let request = handle
            .focus_pane(&shown.boot, id)
            .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        terminal.navigating = Some(Navigation {
            boot: shown.boot.clone(),
            revision: current.revision,
            target: Target::Agent(id.clone()),
            request,
        });
        terminal.input.detach();
        live.begin_navigation(terminal.navigating.clone());
        Ok(())
    }
}

// A dot claims the finger gesture at its start and handles both tap and swipe.
// The dot's click handler is also needed for pointer input.
fn drag_target<E: ParentElement>(
    element: E,
    owner: WeakEntity<Smoke>,
    pager: Pager,
    tap: Option<Page>,
) -> E {
    element.child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || !hitbox.is_hovered_at(event.start_position, window)
                        || window.default_prevented()
                    {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    if let Some(page) = drag_page(event, tap) {
                        let _ = owner.update(cx, |this, cx| {
                            this.turn_pane_page(&pager, page, window, cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

fn drag_page(event: &TouchDragEvent, tap: Option<Page>) -> Option<Page> {
    if event.phase != TouchPhase::Ended {
        return None;
    }
    let delta = event.position - event.start_position;
    let x = f32::from(delta.x);
    let y = f32::from(delta.y);
    if x.abs() >= SWIPE_MIN && x.abs() > y.abs() {
        Some(if x < 0.0 { Page::Next } else { Page::Previous })
    } else if x.abs() <= TAP_SLOP && y.abs() <= TAP_SLOP {
        tap
    } else {
        None
    }
}

#[cfg(test)]
#[path = "pager_tests.rs"]
mod pager_tests;
