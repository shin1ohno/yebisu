//! The rename's field over the name: what its keys do, what it says, and
//! where it is drawn. The input core edits it (`input_port`).
use super::{
    AUTOMATIC_NAME, DISCONNECTED, EMPTY_HINT, LENGTH_HINT, NOT_CONNECTED, Phase, RenameSession,
    normalize::{Decision, MAX_CHARS, decide},
    reconnect::Bound,
    slot::{self, Placed},
};
use crate::{
    app::Smoke,
    input_port::{InputField, Surface, field::Look, world::field},
    shell::{
        style::{color, radius},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Bounds, Context, Pixels, Role, SharedString, Window, canvas, deferred, div, point,
    prelude::*, px, rgb, size,
};
use yebisu_input::{Field, FieldEvent};

/// The name for the input core. It takes far more than a name has, so that
/// a long paste is cut to `MAX_CHARS` and not refused.
pub(crate) const NAME_FIELD: Field = Field::line(field::RENAME, 64 * 1024);

/// How far the field reaches past the name on each side, and its least
/// width: it grows to the right, so the text keeps the name's left edge.
const OUTSET_H: f32 = 4.;
const OUTSET_V: f32 = 2.;
const MIN_WIDTH: f32 = 120.;
/// The text's distance from the field's edge, border included: the text
/// stays where the name was.
const PADDING_H: f32 = 4.;
const HINT_GAP: f32 = 4.;
const HINT_SIZE: f32 = 12.;
/// Above the rail's menu, whose header the field can lie over.
const PRIORITY: usize = 2;

/// Why Return kept the field, or what a long name lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    Empty,
    Length,
}

impl RenameSession {
    /// The line under the field.
    pub(crate) fn says(&self) -> Option<&'static str> {
        match (self.phase, self.hint) {
            (Phase::Ended(reason), _) => Some(reason),
            (_, Some(Hint::Empty)) => Some(EMPTY_HINT),
            (_, Some(Hint::Length)) => Some(LENGTH_HINT),
            (_, None) => None,
        }
    }

    fn placeholder(&self) -> SharedString {
        if self.target.allows_empty() {
            AUTOMATIC_NAME.into()
        } else {
            self.initial.clone().into()
        }
    }
}

/// The field's rectangle over a name drawn at `name`.
pub(crate) fn field_bounds(name: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        name.origin - point(px(OUTSET_H), px(OUTSET_V)),
        size(
            (name.size.width + px(2. * OUTSET_H)).max(px(MIN_WIDTH)),
            name.size.height + px(2. * OUTSET_V),
        ),
    )
}

/// `field` moved into a window of `viewport`: the name it was over may be
/// gone, and the window may have another size since.
fn inside(field: Bounds<Pixels>, viewport: gpui::Size<Pixels>) -> Bounds<Pixels> {
    let origin = point(
        field
            .origin
            .x
            .min(viewport.width - field.size.width)
            .max(px(0.)),
        field
            .origin
            .y
            .min(viewport.height - field.size.height)
            .max(px(0.)),
    );
    Bounds::new(origin, field.size)
}

impl Smoke {
    /// The name the field opens with, selected, so that typing replaces it.
    pub(crate) fn rename_opens_with(&self) -> &str {
        let session = self.shell.rename.session.as_ref();
        session.map_or("", |session| &session.initial)
    }

    /// What a key did in the field.
    pub(crate) fn rename_field_event(
        &mut self,
        event: FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed => self.name_changed(cx),
            FieldEvent::Submit(_) => self.commit_rename(window, cx),
            FieldEvent::Cancel => self.close_rename(window, cx),
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Paste => {}
        }
    }

    /// A name longer than a name can be loses the end of what just went in.
    /// The input source owns its text until the composition is over.
    fn name_changed(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.input_port.core.field(field::RENAME) else {
            return;
        };
        if document.marked().is_some() {
            return;
        }
        let text = document.text();
        let count = text.chars().count();
        let empty = text.trim().is_empty();
        let mut hint = self.shell.rename.session.as_ref().and_then(|s| s.hint);
        if count > MAX_CHARS {
            let (before, after) = text.split_at(document.byte(document.selected().end));
            let room = MAX_CHARS.saturating_sub(after.chars().count());
            let before: String = before.chars().take(room).collect();
            let after: String = after.chars().take(MAX_CHARS).collect();
            let caret = before.encode_utf16().count();
            self.set_field_text(field::RENAME, &format!("{before}{after}"), cx);
            self.select_in_field(field::RENAME, caret..caret, cx);
            hint = Some(Hint::Length);
        } else if (hint == Some(Hint::Empty) && !empty)
            || (hint == Some(Hint::Length) && count < MAX_CHARS)
        {
            hint = None;
        }
        if let Some(session) = self.shell.rename.session.as_mut() {
            session.hint = hint;
        }
    }

    /// Return: sends a changed name once, and closes the field. An empty
    /// name that the object cannot have keeps it.
    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.shell.rename.session.as_ref() else {
            return;
        };
        let typed = self.field_text(field::RENAME).unwrap_or_default();
        let decision = match session.phase {
            Phase::Ended(_) => Decision::Unchanged,
            Phase::Measuring | Phase::Open => {
                decide(&session.initial, typed, session.target.allows_empty())
            }
        };
        match decision {
            Decision::Unchanged => {}
            Decision::Refuse => {
                if let Some(session) = self.shell.rename.session.as_mut() {
                    session.hint = Some(Hint::Empty);
                }
                cx.notify();
                return;
            }
            Decision::Send(name) => self.send_typed_name(&name, cx),
        }
        // After the request was handed over: what is typed next is not for
        // the field.
        self.close_rename(window, cx);
    }

    /// A Return right after coming back: the target is checked against the
    /// new connection before anything is sent (#270).
    fn send_typed_name(&mut self, name: &str, cx: &mut Context<Self>) {
        let host = self.shell.rename.session.as_ref().map(|s| &s.target.host);
        let refused = if host != Some(&self.terminal.reconnect.target) {
            Some(DISCONNECTED)
        } else {
            match self.rebind_rename() {
                Bound::Current | Bound::Rebound => None,
                Bound::Waiting => Some(NOT_CONNECTED),
                Bound::Gone(reason) => Some(reason),
            }
        };
        let target = self.shell.rename.session.as_ref().map(|s| s.target.clone());
        match (refused, target) {
            (Some(reason), _) => {
                self.terminal.live.status =
                    format!("Rename failed: {}", crate::Error::Ssh(reason.into()));
            }
            (None, Some(target)) => self.send_rename(&target, name, cx),
            (None, None) => {}
        }
    }

    /// The field over everything else, once the name's label was drawn. A
    /// tap beside it closes it and does nothing else.
    pub(crate) fn render_rename(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // A sheet over it (Settings) has the keys and the screen.
        if self.top_surface() != Some(Surface::Rename) {
            return None;
        }
        let session = self.shell.rename.session.as_ref()?;
        let placed = session.placed?;
        let ended = matches!(session.phase, Phase::Ended(_));
        let viewport = window.viewport_size();
        let (frame, shown) = if ended {
            let frame = inside(field_bounds(placed.frame), viewport);
            (frame, frame)
        } else {
            let frame = field_bounds(placed.frame);
            let clip = placed
                .clip
                .unwrap_or(Bounds::new(point(px(0.), px(0.)), viewport));
            // Outside the list's visible part the field hides and keeps
            // editing.
            (frame, frame.intersect(&clip))
        };
        let look = slot::look(session.anchor);
        let name = InputField::new(
            field::RENAME,
            "rename-field",
            Look {
                size: look.points,
                caret_inset: 1.,
                ..Look::default()
            },
        )
        .placeholder(session.placeholder())
        .render(cx)
        .role(Role::TextInput)
        .aria_label(session.accessibility_label.clone())
        .absolute()
        .left(frame.origin.x - shown.origin.x)
        .top(frame.origin.y - shown.origin.y)
        .w(frame.size.width)
        .h(frame.size.height)
        .px(px(PADDING_H - 1.))
        .border_1()
        .border_color(rgb(color::ACCENT))
        .rounded(px(radius::BADGE))
        .bg(rgb(color::BACKGROUND))
        .font_weight(look.weight)
        .children(crate::qa_ax::mark(
            crate::qa_ax::ids::RENAME_FIELD,
            session.accessibility_label.clone(),
        ));
        let empty = shown.size.width <= px(0.) || shown.size.height <= px(0.);
        let visible = (!empty).then(|| {
            div()
                .absolute()
                .left(shown.origin.x)
                .top(shown.origin.y)
                .w(shown.size.width)
                .h(shown.size.height)
                .overflow_hidden()
                // Once ended, a tap on it closes it too.
                .when(!ended, |field| field.occlude())
                .child(name)
        });
        let hint = session.says().filter(|_| !empty).map(|says| {
            div()
                .id("rename-hint")
                .debug_selector(|| "rename-hint".into())
                .absolute()
                .left(frame.origin.x)
                .top(shown.bottom() + px(HINT_GAP))
                .whitespace_nowrap()
                .text_points(HINT_SIZE)
                .text_color(rgb(color::RED))
                .child(says)
                .children(crate::qa_ax::mark(crate::qa_ax::ids::RENAME_HINT, says))
        });
        Some(
            deferred(
                div()
                    .id("rename-overlay")
                    .debug_selector(|| "rename-overlay".into())
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, window, cx| this.close_rename(window, cx)))
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::RENAME_OVERLAY,
                        "Close rename",
                    ))
                    .children((!ended).then(|| self.follow_name(session, placed)))
                    .children(visible)
                    .children(hint),
            )
            .with_priority(PRIORITY)
            .into_any_element(),
        )
    }

    /// Asks for one more frame when the name was drawn somewhere else in
    /// this one: the field takes its place from the frame before.
    fn follow_name(&self, session: &RenameSession, placed: Placed) -> impl IntoElement {
        let slots = self.shell.rename.slots.clone();
        let (anchor, object) = (session.anchor, session.target.object.clone());
        canvas(
            move |_, window, _| {
                if slots.last(anchor, &object).is_some_and(|now| now != placed) {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
    }
}
