//! What the compose sheet draws: a panel above the keyboard, with the
//! terminal still readable over it.
use super::{
    LABEL,
    field::{MAX_ROWS, PADDING},
};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    shell::{
        style::{color, metric, radius, shadow, text, tint, weight},
        tab_row::icons::Icon,
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, MouseButton, Rgba, Role, Stateful, Toggled, Window, div, prelude::*,
    px, rgb,
};
use yebisu_parity::compose::{Attachment, AttachmentState, Dictating, Msg, Phase};

pub(super) const WIDTH: f32 = 720.;
pub(super) const SIDE_MARGIN: f32 = 32.;
/// Between the panel and the keyboard or the window's edge.
const BOTTOM_GAP: f32 = 8.;
/// The header, the tool row and the padding around the field.
const CHROME: f32 = 2. * metric::TOUCH + 4. * metric::SMALL_INSET + 2. * PADDING;
/// Room for the line that says why a message was not sent.
const NOTICE: f32 = 40.;
const ROW: f32 = 22.;
const HEADER_SIDE: f32 = 96.;
/// A photo's card, its longest side in it, and the cross on it.
pub(super) const CARD: f32 = 88.;
const PICTURE: f32 = 80.;
const CROSS: f32 = 22.;

/// The size of a photo in its card, in its own shape.
pub(super) fn thumbnail_size(width: u32, height: u32) -> (f32, f32) {
    let (width, height) = (width.max(1) as f32, height.max(1) as f32);
    let scale = PICTURE / width.max(height);
    (width * scale, height * scale)
}

/// The rows of text that fit in a window with `height` above the keyboard.
pub(super) fn rows_in(height: f32, below: f32) -> f32 {
    ((height - CHROME - below - BOTTOM_GAP) / ROW)
        .floor()
        .clamp(1., MAX_ROWS)
}

/// The panel's width in a window `width` wide.
pub(super) fn sheet_width(width: f32) -> f32 {
    WIDTH.min((width - SIDE_MARGIN).max(0.))
}

impl Smoke {
    pub(crate) fn render_compose(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.install_compose_key(window, cx);
        self.open_wanted_compose(window, cx);
        let field = self.compose_field()?;
        if std::mem::take(&mut self.shell.compose.refocus) {
            let focus = field.read(cx).focus_handle();
            focus.focus(window, cx);
            window.request_virtual_keyboard();
        }
        let available = window.fully_visible_bounds();
        let notice = self.compose_notice(cx);
        let below = if notice.is_some() { NOTICE } else { 0. };
        let photos = self.compose_photos(cx);
        let below = below
            + if photos.is_some() {
                CARD + metric::SMALL_INSET
            } else {
                0.
            };
        let rows = rows_in(available.size.height.into(), below);
        field.update(cx, |field, _| field.room = rows);
        let width = sheet_width(available.size.width.into());
        let bottom = window.viewport_size().height - available.bottom() + px(BOTTOM_GAP);
        let panel = div()
            .id("compose-sheet")
            .debug_selector(|| "compose-sheet".into())
            .absolute()
            .left(available.left() + (available.size.width - px(width)) / 2.)
            .bottom(bottom)
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(metric::SMALL_INSET))
            .p(px(metric::SMALL_INSET))
            .bg(rgb(color::SURFACE))
            .text_color(rgb(color::TEXT))
            .border_1()
            .border_color(rgb(color::RAISED))
            .rounded(radius::of(radius::SHEET))
            .shadow(vec![shadow::SHEET.box_shadow()])
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.compose_header(cx))
            .children(notice.map(|notice| {
                div()
                    .debug_selector(|| "compose-notice".into())
                    .px(px(metric::SMALL_INSET))
                    .text_color(rgb(color::YELLOW))
                    .child(notice)
            }))
            .children(photos)
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(field)
                    .children(qa_ax::mark(ids::COMPOSE_FIELD, "Message")),
            )
            .child(self.compose_tools(cx));
        Some(
            div()
                .id("compose-overlay")
                .debug_selector(|| "compose-overlay".into())
                .absolute()
                .inset_0()
                .occlude()
                .bg::<Rgba>(tint::COMPOSE_SCRIM.into())
                // A tap beside the sheet closes it; the draft stays.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_compose(window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }

    /// Why the last action or the last send did not work.
    fn compose_notice(&self, cx: &Context<Self>) -> Option<String> {
        let open = self.shell.compose.open.as_ref()?;
        let view = open.field.read(cx).composer().view();
        open.notice
            .clone()
            .or_else(|| view.notice.map(ToString::to_string))
            .or_else(|| view.failure.map(|failure| failure.to_string()))
    }

    /// The photos of the message, each with a cross.
    fn compose_photos(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let open = self.shell.compose.open.as_ref()?;
        let photos = open.field.read(cx).composer().view().photos.to_vec();
        if photos.is_empty() {
            return None;
        }
        let photos: Vec<_> = photos
            .iter()
            .enumerate()
            .map(|(index, photo)| self.compose_photo(index, photo, cx))
            .collect();
        Some(
            div()
                .id("compose-photos")
                .debug_selector(|| "compose-photos".into())
                .h(px(CARD))
                .flex()
                .flex_none()
                .overflow_x_scroll()
                .gap(px(metric::INLINE_GAP))
                .children(photos),
        )
    }

    fn compose_photo(
        &self,
        index: usize,
        photo: &Attachment,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = photo.id;
        let (ink, label) = match &photo.state {
            AttachmentState::Loading => (color::MUTED, "Loading…".to_owned()),
            AttachmentState::Ready { .. } => (color::MUTED, String::new()),
            AttachmentState::Failed(failure) => (color::RED, failure.to_string()),
        };
        let picture = self.shell.compose.photos.get(id).map(|ready| {
            let (width, height) = thumbnail_size(ready.width, ready.height);
            gpui::img(ready.thumbnail.clone())
                .debug_selector(move || format!("compose-thumbnail-{index}"))
                .w(px(width))
                .h(px(height))
                .object_fit(gpui::ObjectFit::Contain)
        });
        div()
            .id(("compose-photo", index))
            .debug_selector(move || format!("compose-photo-{index}"))
            .relative()
            .h(px(CARD))
            .min_w(px(CARD))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(radius::of(radius::CONTROL))
            .bg(rgb(color::BACKGROUND))
            .children(picture)
            .when(!label.is_empty(), |card| {
                card.child(
                    div()
                        .max_w(px(CARD * 2.))
                        .pl(px(metric::SMALL_INSET))
                        .pr(px(metric::TOUCH))
                        .text_points(text::SMALL)
                        .text_color(rgb(ink))
                        .child(label),
                )
            })
            .child(
                div()
                    .id(("compose-remove", index))
                    .debug_selector(move || format!("compose-remove-{index}"))
                    .absolute()
                    .top_0()
                    .right_0()
                    .size(px(metric::TOUCH))
                    .flex()
                    .justify_end()
                    .role(Role::Button)
                    .aria_label(format!("Remove {}", photo.name))
                    .child(
                        div()
                            .size(px(CROSS))
                            .m(px(metric::TIGHT_GAP))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(color::RAISED))
                            .child("✕"),
                    )
                    .when(index == 0, |cross| {
                        cross.children(qa_ax::mark(ids::COMPOSE_REMOVE, "Remove the photo"))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tell_compose(Msg::Remove(id), window, cx);
                        this.drop_unused_photos(cx);
                    })),
            )
    }

    fn compose_header(&self, cx: &mut Context<Self>) -> Div {
        let open = self.shell.compose.open.as_ref();
        let name = open.map_or_else(String::new, |open| open.name.clone());
        let discarding = open.is_some_and(|open| open.discarding);
        let written = open.is_some_and(|open| !open.field.read(cx).composer().draft().is_empty());
        let side = || div().w(px(HEADER_SIDE)).flex_none().flex();
        div()
            .h(px(metric::TOUCH))
            .flex()
            .items_center()
            .child(side().children(written.then(|| {
                let label = if discarding { "Discard?" } else { "Discard" };
                text_button("compose-discard", label)
                    .text_color(rgb(color::RED))
                    .children(qa_ax::mark(ids::COMPOSE_DISCARD, label))
                    .on_click(cx.listener(|this, _, window, cx| this.discard_compose(window, cx)))
            })))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(div().truncate().child(format!("Message to {name}"))),
            )
            .child(
                side().justify_end().child(
                    text_button("compose-close", "Close")
                        .text_color(rgb(color::ACCENT))
                        .children(qa_ax::mark(ids::COMPOSE_CLOSE, "Close"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_compose(window, cx)),
                        ),
                ),
            )
    }

    fn compose_tools(&self, cx: &mut Context<Self>) -> Div {
        let view = self
            .shell
            .compose
            .open
            .as_ref()
            .map(|open| open.field.read(cx).composer().view());
        let press_return = view.as_ref().is_some_and(|view| view.press_return);
        let (dictate, listens) = match view.as_ref().map(|view| view.dictating) {
            Some(Dictating::Listening(_)) => ("Stop dictation", true),
            Some(Dictating::Finishing(_)) => ("Finishing…", true),
            _ => ("Dictate", false),
        };
        let can_send = view
            .as_ref()
            .is_some_and(|view| view.can_send || view.send_again);
        let send = if view.is_some_and(|view| view.send_again) {
            "Send again"
        } else {
            "Send"
        };
        div()
            .min_h(px(metric::TOUCH))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .child(
                tool("compose-photo", "Photo")
                    .children(qa_ax::mark(ids::COMPOSE_PHOTO, "Photo"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tell_compose(Msg::PickPhotos, window, cx);
                    })),
            )
            .child(
                tool("compose-screenshot", "Screenshot")
                    .children(qa_ax::mark(ids::COMPOSE_SCREENSHOT, "Screenshot"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tell_compose(Msg::PickScreenshot, window, cx);
                    })),
            )
            .child(
                tool("compose-paste", "Paste")
                    .children(qa_ax::mark(ids::COMPOSE_PASTE, "Paste"))
                    .on_click(cx.listener(|this, _, window, cx| this.paste_in_compose(window, cx))),
            )
            .child(
                tool("compose-dictate", dictate)
                    .when(listens, |button| {
                        button
                            .bg(rgb(color::RED))
                            .text_color(rgb(color::BACKGROUND))
                    })
                    .children(qa_ax::mark(ids::COMPOSE_DICTATE, dictate))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tell_compose(Msg::DictateToggle, window, cx);
                    })),
            )
            .child(div().flex_1())
            .child(
                tool(
                    "compose-return",
                    if press_return {
                        "Return: On"
                    } else {
                        "Return: Off"
                    },
                )
                .role(Role::Switch)
                .aria_toggled(if press_return {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .when(press_return, |switch| {
                    switch
                        .bg(Rgba::from(tint::SELECTED))
                        .text_color(rgb(color::TEXT))
                })
                .children(qa_ax::mark(ids::COMPOSE_RETURN, "Return after the message"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tell_compose(Msg::SetReturn(!press_return), window, cx);
                })),
            )
            .child(
                tool("compose-send", send)
                    .px(px(metric::SIDE))
                    .font_weight(weight::SEMIBOLD)
                    .when(can_send, |button| {
                        button
                            .bg(rgb(color::ACCENT))
                            .text_color(rgb(color::BACKGROUND))
                    })
                    .when(!can_send, |button| button.text_color(rgb(color::DISABLED)))
                    .children(qa_ax::mark(ids::COMPOSE_SEND, send))
                    .on_click(cx.listener(|this, _, window, cx| {
                        // Also when it is not possible: the sheet says why.
                        if let Some(field) = this.compose_field() {
                            field.update(cx, |field, cx| field.send(window, cx));
                        }
                    })),
            )
    }

    /// Gives the open sheet a message of one of its buttons.
    pub(super) fn tell_compose(&mut self, msg: Msg, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.compose_field() {
            field.update(cx, |field, cx| field.update(msg, window, cx));
        }
    }

    /// The button that opens the sheet: in the status bar, or as an icon where
    /// there is no room for its name, as in a compact window.
    pub(crate) fn compose_button(&self, icon: bool, cx: &mut Context<Self>) -> AnyElement {
        let label = self.compose_label();
        let ink = if self.compose_has_draft() {
            color::ACCENT
        } else {
            color::MUTED
        };
        text_button("shell-compose", if icon { "" } else { label })
            .aria_label(label)
            .flex_none()
            .whitespace_nowrap()
            .text_color(rgb(ink))
            .when(icon, |button| {
                button
                    .w(px(metric::TOUCH))
                    .px_0()
                    .justify_center()
                    .child(Icon::Compose.element(ink))
            })
            .children(qa_ax::mark(ids::COMPOSE_OPEN, LABEL))
            .on_click(cx.listener(|this, _, window, cx| this.tap_compose(window, cx)))
            .into_any_element()
    }

    /// The label of the button in the status bar.
    pub(crate) fn compose_label(&self) -> &'static str {
        match self.compose_phase() {
            Some(Phase::Uploading) => "Cancel sending",
            _ if self.compose_has_draft() => "Compose · draft",
            _ => LABEL,
        }
    }

    /// The button in the status bar: opens the sheet, or stops an upload.
    pub(crate) fn tap_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compose_phase() == Some(Phase::Uploading) {
            self.shell.compose.desk.cancel();
            cx.notify();
        } else {
            self.open_compose(window, cx);
        }
    }
}

fn text_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .h(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .role(Role::Button)
        .aria_label(label)
        .child(label)
}

fn tool(id: &'static str, label: &'static str) -> Stateful<Div> {
    text_button(id, label)
        .px(px(metric::INSET))
        .flex_none()
        .rounded(radius::of(radius::CONTROL))
        .bg(rgb(color::RAISED))
        .text_color(rgb(color::MUTED))
        .text_points(text::BASE)
}
