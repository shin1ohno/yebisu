//! Herdr 2's N-pane controls over the terminal column: Close Pane's
//! confirmation and Resize mode.
//!
//! Close Pane always asks first (owner choice, 2026-12-01): a pane's
//! terminal ends, and the neighbours take its room. The question is bound to
//! the host, the connection and the pane it was asked for; anything else
//! changing meanwhile makes Close refuse rather than end another terminal.
//!
//! Resize mode shows a handle on every line between panes. A pointer or a
//! finger drags one line (one `MoveDivider` when it is let go); the bar's
//! arrow buttons step the focused pane's line, as Resize Left/Right/Up/Down
//! do from the keyboard. Normal terminal scroll, selection and link presses
//! are untouched outside Resize mode. Resize mode ends on Done, or when the
//! host, the connection or the tab changes.
use super::style::{color, metric, radius, shadow, text};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    core::{
        Command as CoreCommand, TabInfo,
        pane_tree::{self, Axis, Direction, Divider},
    },
};
use gpui::{
    AnyElement, Context, DispatchPhase, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, TouchDragEvent, TouchPhase, WeakEntity,
    Window, anchored, canvas, deferred, div, point, prelude::*, px, rgb,
};

const CONFIRM_WIDTH: f32 = 300.;
/// The hit width of a line's handle in Resize mode (the touch target).
const HANDLE: f32 = metric::TOUCH;
/// Why a confirmation shown for a pane that changed is refused.
pub(crate) const CLOSE_TARGET_CHANGED: &str = "This pane changed; choose Close pane again";

/// Who a question or a mode belongs to: the host, the connection and the
/// tab it was opened for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    host: String,
    generation: u64,
    tab: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseAsk {
    owner: Owner,
    pub(crate) pane: String,
    /// 1-based, as the menu names panes.
    pub(crate) number: usize,
}

/// A line being dragged: where it is now, in frame cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drag {
    pub(crate) path: Vec<usize>,
    pub(crate) index: usize,
    pub(crate) axis: Axis,
    pub(crate) at: u16,
}

#[derive(Debug, Default)]
pub(crate) struct PaneControlsState {
    pub(crate) close: Option<CloseAsk>,
    pub(crate) resize: Option<Owner>,
    pub(crate) drag: Option<Drag>,
    /// The pane held by the top edge of its frame.
    pub(crate) grip: Option<super::pane_grip::Grip>,
    /// Settings › Display: a flat shadow under each pane of a split.
    pub(crate) shadow: bool,
}

impl Smoke {
    fn pane_owner(&self) -> Option<(Owner, TabInfo)> {
        let tab = self.core_tabs().into_iter().find(|tab| tab.active)?;
        Some((
            Owner {
                host: self.terminal.reconnect.target.clone(),
                generation: self.terminal.link.generation,
                tab: tab.id.clone(),
            },
            tab,
        ))
    }

    /// Close Pane was chosen for `pane`: ask before its terminal ends.
    pub(crate) fn ask_close_pane(&mut self, pane: String) {
        let Some((owner, tab)) = self.pane_owner() else {
            return;
        };
        // The last drawn pane: the tab closes, with what it hides.
        if let Some(tab) = self.hiding_tab_of(&pane) {
            if let Err(error) = self.ask_close_tab(self.close_shown(), &tab, None) {
                self.terminal.live.status = error.to_string();
            }
            return;
        }
        let number = tab.panes.iter().position(|id| *id == pane).unwrap_or(0) + 1;
        self.shell.panes.resize = None;
        self.shell.panes.close = Some(CloseAsk {
            owner,
            pane,
            number,
        });
    }

    /// The confirmation's Close: the pane it asked about, if it is still
    /// the same pane of the same tab on the same connection.
    pub(crate) fn confirm_close_pane(&mut self) -> crate::Result<()> {
        let Some(ask) = self.shell.panes.close.take() else {
            return Ok(());
        };
        let current = self.pane_owner();
        let same = current.as_ref().is_some_and(|(owner, tab)| {
            *owner == ask.owner && tab.panes.contains(&ask.pane) && !tab.protected
        });
        if !same || !self.terminal.live.connected {
            return Err(crate::Error::Ssh(CLOSE_TARGET_CHANGED.into()));
        }
        self.try_core_command(CoreCommand::ClosePane(ask.pane))
    }

    /// Resize mode on, or off when it is on.
    pub(crate) fn toggle_resize_mode(&mut self) {
        self.shell.panes.drag = None;
        if self.shell.panes.resize.take().is_some() {
            return;
        }
        self.shell.panes.close = None;
        self.shell.panes.resize = self.pane_owner().map(|(owner, _)| owner);
        // The lines are moved where this iPad draws them.
        if self.terminal.live.watching
            && let Err(error) = self.try_core_command(CoreCommand::TakeSize)
        {
            self.terminal.live.status = error.to_string();
        }
    }

    /// Ends a question or Resize mode whose host, connection or tab is gone.
    pub(crate) fn settle_pane_controls(&mut self) -> Option<TabInfo> {
        let current = self.pane_owner();
        let owner = current.as_ref().map(|(owner, _)| owner);
        let held = self.shell.panes.grip.as_ref().map(|grip| &grip.pane);
        if held.is_some_and(|held| {
            let tab = current.as_ref().map(|(_, tab)| tab);
            tab.is_none_or(|tab| !tab.panes.contains(held))
        }) {
            self.shell.panes.grip = None;
        }
        if self
            .shell
            .panes
            .close
            .as_ref()
            .is_some_and(|ask| Some(&ask.owner) != owner)
        {
            self.shell.panes.close = None;
        }
        let tab = current.as_ref().map(|(_, tab)| tab);
        if self.shell.panes.resize.as_ref().is_some_and(|mode| {
            Some(mode) != owner
                || crate::actions::availability::one_pane_shown(&self.terminal)
                || tab.is_none_or(|tab| tab.panes.len() < 2 || tab.protected || tab.zoomed)
        }) {
            self.shell.panes.resize = None;
            self.shell.panes.drag = None;
        }
        current.map(|(_, tab)| tab)
    }

    /// The lines of the drawn tab in its frame, as the worker lays it out.
    fn drawn_dividers(&self, tab: &TabInfo) -> Option<((u16, u16), Vec<Divider>)> {
        let (_, surface) = self.terminal.coherent_frame()?;
        if surface.panes.len() < 2 {
            return None;
        }
        let frame = (surface.frame.width, surface.frame.height);
        let geometry = self.terminal.geometry;
        let laid = pane_tree::layout(
            &tab.layout()?,
            frame.0,
            frame.1,
            Some((geometry.cell_width, geometry.cell_height)),
        );
        laid.fits.then_some((frame, laid.dividers))
    }

    /// The line a press at `position` grabs: the nearest within a handle's
    /// reach, across its length.
    pub(crate) fn divider_at(&self, position: Point<Pixels>) -> Option<Drag> {
        let tab = self.core_tabs().into_iter().find(|tab| tab.active)?;
        let (frame, dividers) = self.drawn_dividers(&tab)?;
        let geometry = self.terminal.geometry;
        dividers
            .iter()
            .filter_map(|divider| {
                let (start, end) = line_points(&geometry, frame, divider);
                let (along, across, low, high) = match divider.axis {
                    Axis::Row => (position.y, position.x, start.y, end.y),
                    Axis::Column => (position.x, position.y, start.x, end.x),
                };
                let line = match divider.axis {
                    Axis::Row => start.x,
                    Axis::Column => start.y,
                };
                let distance = f32::from((across - line).abs());
                (along >= low && along <= high && distance <= HANDLE / 2.).then_some((
                    distance,
                    Drag {
                        path: divider.path.clone(),
                        index: divider.index,
                        axis: divider.axis,
                        at: divider.at,
                    },
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, drag)| drag)
    }

    /// The frame cell along `axis` under `position`.
    fn cell_along(&self, axis: Axis, position: Point<Pixels>) -> Option<u16> {
        let (_, surface) = self.terminal.coherent_frame()?;
        let frame = (surface.frame.width, surface.frame.height);
        let (x, y) = self.terminal.geometry.frame_cell(frame, position);
        let cell = match axis {
            Axis::Row => x,
            Axis::Column => y,
        };
        Some(cell.floor().clamp(0., f32::from(u16::MAX)) as u16)
    }

    pub(crate) fn resize_press(&mut self, position: Point<Pixels>) -> bool {
        if self.shell.panes.resize.is_none() {
            return false;
        }
        self.shell.panes.drag = self.divider_at(position);
        self.shell.panes.drag.is_some()
    }

    pub(crate) fn resize_move(&mut self, position: Point<Pixels>) {
        let Some(axis) = self.shell.panes.drag.as_ref().map(|drag| drag.axis) else {
            return;
        };
        if let (Some(at), Some(drag)) =
            (self.cell_along(axis, position), &mut self.shell.panes.drag)
        {
            drag.at = at;
        }
    }

    /// Lets go of a line: one move for the worker, which keeps every pane
    /// at its minimum.
    pub(crate) fn resize_release(&mut self, position: Point<Pixels>) -> crate::Result<()> {
        self.resize_move(position);
        let Some(drag) = self.shell.panes.drag.take() else {
            return Ok(());
        };
        self.try_core_command(CoreCommand::MoveDivider {
            path: drag.path,
            index: drag.index,
            at: drag.at,
        })
    }

    /// A finger on the layer (UIKit sends a finger's drag as touch phases,
    /// not as a pointer): the same grab, move and release as a pointer.
    pub(crate) fn resize_touch(&mut self, event: &TouchDragEvent) {
        match event.phase {
            TouchPhase::Started => {
                self.resize_press(event.start_position);
            }
            TouchPhase::Moved => {
                if self.shell.panes.drag.is_none() {
                    self.resize_press(event.start_position);
                }
                self.resize_move(event.position);
            }
            TouchPhase::Ended => {
                if self.shell.panes.drag.is_none() {
                    self.resize_press(event.start_position);
                }
                if let Err(error) = self.resize_release(event.position) {
                    self.terminal.live.status = error.to_string();
                }
            }
            TouchPhase::Cancelled => self.shell.panes.drag = None,
        }
    }

    fn step_focused(&mut self, direction: Direction) {
        if let Err(error) = self.try_core_command(CoreCommand::ResizePane(direction)) {
            self.terminal.live.status = error.to_string();
        }
    }

    /// Resize mode's bar and handles. The question is drawn over the whole
    /// window (`render_close_question`), also when no terminal fits in it.
    pub(crate) fn render_pane_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self.settle_pane_controls();
        self.shell.panes.resize.as_ref()?;
        let tab = tab?;
        Some(self.render_resize_mode(&tab, window, cx))
    }

    pub(crate) fn render_pane_close_ask(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.shell.panes.close.as_ref()?;
        let grid = self.terminal.geometry.grid;
        let at = point(
            grid.center().x - px(CONFIRM_WIDTH / 2.),
            grid.origin.y + px(metric::SIDE),
        );
        let card = div()
            .id("pane-close")
            .debug_selector(|| "pane-close".into())
            .role(Role::Dialog)
            .aria_label(format!("Close pane {}?", ask.number))
            .w(px(CONFIRM_WIDTH))
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.panes.close = None;
                cx.notify();
            }))
            .child(
                div()
                    .px(px(metric::SIDE))
                    .py(px(metric::MENU_PADDING))
                    .child(format!("Close pane {}?", ask.number))
                    .child(
                        div()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child("Its terminal ends, with anything running in it."),
                    ),
            )
            .child(
                button("pane-close-cancel", "Cancel", color::TEXT)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::PANE_CLOSE_CANCEL,
                        "Cancel close pane",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.panes.close = None;
                        cx.notify();
                    })),
            )
            .child(
                button("pane-close-confirm", "Close pane", color::RED)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::PANE_CLOSE_CONFIRM,
                        "Close pane",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Err(error) = this.confirm_close_pane() {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    })),
            );
        let layer =
            crate::front_layer::front_layer(card.into_any_element(), self.front_layers.clone());
        Some(
            deferred(anchored().position(at).snap_to_window().child(layer))
                .with_priority(2)
                .into_any_element(),
        )
    }

    fn render_resize_mode(
        &self,
        tab: &TabInfo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geometry = self.terminal.geometry;
        let mut layer = div()
            .id("pane-resize")
            .debug_selector(|| "pane-resize".into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.resize_press(event.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        // A finger's drag: claimed here, never the terminal's scroll.
        let front_layers = self.front_layers.clone();
        let owner = cx.entity().downgrade();
        layer = layer.child(
            canvas(
                move |bounds, window, _| {
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    front_layers.push(hitbox.clone());
                    hitbox
                },
                move |_, hitbox, window, _| {
                    follow_pointer(&owner, window);
                    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || !hitbox.is_hovered_at(event.start_position, window)
                        {
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        let _ = owner.update(cx, |this, cx| {
                            this.resize_touch(event);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
        // Handles in window points: this layer's children are anchored.
        if let Some((frame, dividers)) = self.drawn_dividers(tab) {
            for divider in &dividers {
                let dragged = self
                    .shell
                    .panes
                    .drag
                    .as_ref()
                    .filter(|drag| drag.path == divider.path && drag.index == divider.index);
                let mut shown = divider.clone();
                if let Some(drag) = dragged {
                    shown.at = drag.at;
                }
                let (start, end) = line_points(&geometry, frame, &shown);
                let (origin, size) = match divider.axis {
                    Axis::Row => (
                        point(start.x - px(HANDLE / 2.), start.y),
                        gpui::size(px(HANDLE), end.y - start.y),
                    ),
                    Axis::Column => (
                        point(start.x, start.y - px(HANDLE / 2.)),
                        gpui::size(end.x - start.x, px(HANDLE)),
                    ),
                };
                let ink = if dragged.is_some() {
                    color::ACCENT
                } else {
                    color::SLATE
                };
                let bar = match divider.axis {
                    Axis::Row => div().w(px(3.)).h_full(),
                    Axis::Column => div().h(px(3.)).w_full(),
                };
                layer = layer.child(deferred(
                    anchored().position(origin).child(
                        div()
                            .w(size.width)
                            .h(size.height)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(bar.bg(rgb(ink)).rounded(px(2.))),
                    ),
                ));
            }
        }
        let steps = [
            (
                "pane-resize-left",
                "◀",
                Direction::Left,
                crate::qa_ax::mark(crate::qa_ax::ids::RESIZE_LEFT, "Resize left"),
            ),
            (
                "pane-resize-right",
                "▶",
                Direction::Right,
                crate::qa_ax::mark(crate::qa_ax::ids::RESIZE_RIGHT, "Resize right"),
            ),
            (
                "pane-resize-up",
                "▲",
                Direction::Up,
                crate::qa_ax::mark(crate::qa_ax::ids::RESIZE_UP, "Resize up"),
            ),
            (
                "pane-resize-down",
                "▼",
                Direction::Down,
                crate::qa_ax::mark(crate::qa_ax::ids::RESIZE_DOWN, "Resize down"),
            ),
        ];
        let mut bar = div()
            .id("pane-resize-bar")
            .absolute()
            .top(px(metric::SMALL_INSET))
            .left(px(metric::SMALL_INSET))
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .px(px(metric::SIDE))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_points(text::SECONDARY).child("Resize panes"));
        for (id, glyph, direction, qa) in steps {
            bar = bar.child(
                button(id, glyph, color::TEXT)
                    .w(px(metric::TOUCH))
                    .justify_center()
                    .children(qa)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step_focused(direction);
                        cx.notify();
                    })),
            );
        }
        bar = bar.child(
            button("pane-resize-done", "Done", color::ACCENT)
                .children(crate::qa_ax::mark(crate::qa_ax::ids::RESIZE_DONE, "Done"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shell.panes.resize = None;
                    this.shell.panes.drag = None;
                    cx.notify();
                })),
        );
        layer.child(bar).into_any_element()
    }
}

/// A held line follows the pointer anywhere in the window and is let go
/// wherever the button is (#1820): the bar over the layer, the sidebar and
/// other blocking elements are not the layer's to hover.
fn follow_pointer(owner: &WeakEntity<Smoke>, window: &mut Window) {
    // A line still held at a new press lost its release (the pointer left
    // the window): that press grabs its own line, or none.
    let presser = owner.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
            return;
        }
        let _ = presser.update(cx, |this, cx| {
            if this.shell.panes.drag.take().is_some() {
                cx.notify();
            }
        });
    });
    let mover = owner.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let _ = mover.update(cx, |this, cx| {
            if this.shell.panes.drag.is_some() {
                this.resize_move(event.position);
                cx.notify();
            }
        });
    });
    let owner = owner.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
            return;
        }
        let _ = owner.update(cx, |this, cx| {
            if this.shell.panes.drag.is_some() {
                if let Err(error) = this.resize_release(event.position) {
                    this.terminal.live.status = error.to_string();
                }
                cx.notify();
            }
        });
    });
}

/// A line's two ends in window points.
fn line_points(
    geometry: &crate::input_geometry::InputGeometry,
    frame: (u16, u16),
    divider: &Divider,
) -> (Point<Pixels>, Point<Pixels>) {
    let at = f32::from(divider.at) + 0.5;
    let (from, to) = (
        f32::from(divider.from),
        f32::from(divider.from) + f32::from(divider.len),
    );
    match divider.axis {
        Axis::Row => (
            geometry.frame_point(frame, at, from),
            geometry.frame_point(frame, at, to),
        ),
        Axis::Column => (
            geometry.frame_point(frame, from, at),
            geometry.frame_point(frame, to, at),
        ),
    }
}

fn button(id: &'static str, label: &'static str, ink: u32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .flex()
        .items_center()
        .h(px(metric::MENU_ITEM.max(metric::TOUCH)))
        .px(px(metric::SIDE))
        .text_color(rgb(ink))
        .child(label)
}

#[cfg(test)]
#[path = "pane_controls_tests.rs"]
mod tests;
