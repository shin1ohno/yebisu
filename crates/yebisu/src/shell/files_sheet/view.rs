//! The files sheet's frame: Back, the name and path, Refresh and Close, the
//! page, and the address of a tapped link.
use super::{Content, Page, document, folder, lines};
use crate::{
    app::Smoke,
    host_files::{
        picture::{Picture, Refused},
        preview::Preview,
        text as host_text,
    },
    qa_ax::ids,
    shell::{
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Bounds, Context, Corners, Div, MouseButton, Rgba, Role, Stateful, Window, canvas,
    div, prelude::*, px, rgb, size,
};

const WIDTH: f32 = 980.;
/// The sheet is never wider than the window less this.
const SIDE_MARGIN: f32 = 32.;
const BUTTON_WIDTH: f32 = 72.;

impl Smoke {
    /// The open sheet over everything, or `None` while it is closed.
    pub(crate) fn render_files_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        for texture in std::mem::take(&mut self.shell.files_sheet.retired) {
            let _ = window.drop_image(texture);
        }
        let sheet = self.shell.files_sheet.sheet.as_ref()?;
        let page = sheet.pages.last()?;
        let available = window.fully_visible_bounds();
        let compact = crate::layout::compact_window(f32::from(window.viewport_size().width));
        let margin = if compact { 0. } else { SIDE_MARGIN };
        let width = WIDTH.min((f32::from(available.size.width) - margin).max(0.));
        let height = (f32::from(available.size.height) - margin).max(0.);
        let host = self.setup.host_name(sheet.reader.owner().host.as_str());
        let body = self.files_body(page, cx);
        let panel =
            div()
                .id("files-sheet")
                .debug_selector(|| "files-sheet".into())
                .role(Role::Dialog)
                .aria_label("Files")
                .track_focus(&sheet.focus)
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    this.files_key(event, window, cx);
                    cx.stop_propagation();
                }))
                .absolute()
                .left(available.origin.x + px((f32::from(available.size.width) - width) / 2.))
                .top(available.origin.y + px(margin / 2.))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .bg(rgb(color::SURFACE))
                .text_color(rgb(color::TEXT))
                .border_1()
                .border_color(rgb(color::RAISED))
                .rounded(radius::of(radius::SHEET))
                .shadow(vec![shadow::SHEET.box_shadow()])
                .overflow_hidden()
                .child(files_header(page, sheet.pages.len() > 1, cx))
                .child(
                    div()
                        .flex_none()
                        .px(px(metric::SIDE))
                        .py(px(metric::TIGHT_GAP))
                        .truncate()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(format!(
                            "{} on {}",
                            host_text::name(page.path().as_str()),
                            host.display()
                        )),
                )
                .children(page.error.as_ref().map(|error| {
                    note("files-error", error.to_string()).text_color(rgb(color::RED))
                }))
                .child(div().flex_1().min_h_0().child(body))
                .children(
                    page.selection
                        .map(|selection| selection_bar(selection.count(), cx)),
                )
                .children(sheet.link.as_ref().map(|url| link_bar(url, cx)));
        Some(
            div()
                .id("files-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg::<Rgba>(tint::SHEET_SCRIM.into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }

    fn files_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key == "escape" && !key.modifiers.modified() {
            // The key's repeats and release are not the terminal's.
            self.actions.consumed.insert("escape".into());
            self.files_back(window, cx);
        } else if key.key == "r" && key.modifiers.platform {
            self.files_refresh(cx);
        } else if key.key == "c" && key.modifiers.platform {
            self.files_copy(cx);
        } else if !key.modifiers.modified()
            && let Some(sheet) = &mut self.shell.files_sheet.sheet
            && let Some(page) = sheet.pages.last_mut()
            && page.scroll(&key.key)
        {
            cx.notify();
        }
    }

    fn files_body(&self, page: &Page, cx: &mut Context<Self>) -> AnyElement {
        let family = self.terminal.font.family.as_str();
        match &page.content {
            Content::Loading if page.error.is_some() => div().into_any_element(),
            Content::Loading => note("files-loading", "Reading…".into()).into_any_element(),
            Content::Folder(listing) => folder::rows(page, listing, cx),
            Content::File(Preview::Markdown { document, source }) => {
                let shown = if page.source {
                    lines::source(page, source, family, cx)
                } else {
                    document::formatted(page, document, family, cx)
                };
                cut(document.cut, shown)
            }
            Content::File(Preview::Text(source)) if source.lines.is_empty() => {
                note("files-empty", "No text came from this file".into()).into_any_element()
            }
            Content::File(Preview::Text(source)) => {
                cut(source.cut, lines::source(page, source, family, cx))
            }
            Content::File(Preview::Picture(shown)) => picture(page, shown),
            Content::File(Preview::NoPicture(refused)) => {
                let words = match refused {
                    Refused::TooLarge { width, height } => {
                        format!("This picture is too large to show ({width} × {height})")
                    }
                    Refused::Damaged => "This picture is damaged or not complete".into(),
                };
                note("files-no-picture", words).into_any_element()
            }
            Content::File(Preview::Pdf(bytes)) => {
                let words = format!(
                    "PDF · {} · yebisu cannot draw PDF pages yet",
                    file_size(*bytes)
                );
                note("files-pdf", words).into_any_element()
            }
            Content::File(Preview::Binary(bytes)) => note(
                "files-binary",
                format!("No preview · {}", file_size(*bytes)),
            )
            .into_any_element(),
        }
    }
}

/// The whole picture in the middle of the page, as large as it fits.
fn picture(page: &Page, picture: &Picture) -> AnyElement {
    let shown = picture.clone();
    let label = host_text::name(page.path().name());
    div()
        .id("files-picture")
        .debug_selector(|| "files-picture".into())
        .role(Role::Image)
        .aria_label(format!("{label}, {} × {}", picture.width, picture.height))
        .size_full()
        .p(px(metric::SIDE))
        .child(
            canvas(
                |_, _, _| (),
                move |area, _, window, _| {
                    let (width, height) =
                        shown.fitted((f32::from(area.size.width), f32::from(area.size.height)));
                    let bounds = Bounds::centered_at(area.center(), size(px(width), px(height)));
                    let corners = Corners::default();
                    // A texture that does not upload is only not drawn.
                    let _ = window.paint_image(bounds, bounds, corners, shown.image, 0, false);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// `body`, under a line that says there is more when it was cut.
fn cut(cut: bool, body: AnyElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .children(cut.then(|| note("files-cut", "Only the first part is shown".into())))
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

fn file_size(bytes: usize) -> String {
    match bytes {
        0..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{} KB", bytes / 1000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

pub(super) fn note(id: &'static str, words: String) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex_none()
        .px(px(metric::SIDE))
        .py(px(metric::INLINE_GAP))
        .text_color(rgb(color::MUTED))
        .child(words)
}

/// A header or bar button; the caller adds its mark and its press.
fn button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .flex_none()
        .min_w(px(BUTTON_WIDTH))
        .h(px(metric::TOUCH))
        .px(px(metric::INLINE_GAP))
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(color::ACCENT))
        .child(label)
}

fn files_header(page: &Page, back: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let markdown = matches!(page.content, Content::File(Preview::Markdown { .. }));
    let view = |source: bool, cx: &mut Context<Smoke>| {
        let (id, label) = if source {
            ("files-source", "Source")
        } else {
            ("files-formatted", "Formatted")
        };
        let chosen = page.source == source;
        button(id, label)
            .aria_selected(chosen)
            .rounded(radius::of(radius::CONTROL))
            .when(chosen, |button| {
                button
                    .bg::<Rgba>(tint::SELECTED.into())
                    .font_weight(weight::SEMIBOLD)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let sheet = this.shell.files_sheet.sheet.as_mut();
                if let Some(page) = sheet.and_then(|sheet| sheet.pages.last_mut()) {
                    page.source = source;
                    page.selection = None;
                    cx.notify();
                }
            }))
    };
    let views = markdown.then(|| {
        div()
            .flex()
            .flex_none()
            .child(view(false, cx).children(crate::qa_ax::mark(ids::FILES_FORMATTED, "Formatted")))
            .child(view(true, cx).children(crate::qa_ax::mark(ids::FILES_SOURCE, "Source")))
    });
    let back = back.then(|| {
        button("files-back", "Back")
            .on_click(cx.listener(|this, _, window, cx| this.files_back(window, cx)))
            .children(crate::qa_ax::mark(ids::FILES_BACK, "Back"))
    });
    div()
        .min_h(px(metric::SHEET_HEADER))
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .px(px(metric::SMALL_INSET))
        .border_b_1()
        .border_color(rgb(color::RAISED))
        .children(back)
        .child(
            div()
                .flex_1()
                .min_w(px(BUTTON_WIDTH))
                .px(px(metric::INLINE_GAP))
                .truncate()
                .text_points(text::SHEET_TITLE)
                .font_weight(weight::SEMIBOLD)
                .child(host_text::name(page.path().name())),
        )
        .children(views)
        .child(
            button("files-refresh", "Refresh")
                .on_click(cx.listener(|this, _, _, cx| this.files_refresh(cx)))
                .children(crate::qa_ax::mark(ids::FILES_REFRESH, "Refresh")),
        )
        .child(
            button("files-close", "Close")
                .on_click(cx.listener(|this, _, window, cx| this.close_files_sheet(window, cx)))
                .children(crate::qa_ax::mark(ids::FILES_CLOSE, "Close")),
        )
        .into_any_element()
}

/// What to do with the selected lines.
fn selection_bar(count: usize, cx: &mut Context<Smoke>) -> AnyElement {
    let lines = if count == 1 { "line" } else { "lines" };
    div()
        .flex_none()
        .flex()
        .items_center()
        .px(px(metric::SIDE))
        .border_t_1()
        .border_color(rgb(color::RAISED))
        .child(
            div()
                .flex_1()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(format!(
                    "{count} {lines} selected · tap another line to extend"
                )),
        )
        .child(
            button("files-deselect", "Clear").on_click(cx.listener(|this, _, _, cx| {
                let sheet = this.shell.files_sheet.sheet.as_mut();
                if let Some(page) = sheet.and_then(|sheet| sheet.pages.last_mut()) {
                    page.selection = None;
                    cx.notify();
                }
            })),
        )
        .child(
            button("files-copy", "Copy")
                .on_click(cx.listener(|this, _, _, cx| this.files_copy(cx)))
                .children(crate::qa_ax::mark(ids::FILES_COPY, "Copy")),
        )
        .into_any_element()
}

/// The whole address of a tapped link and the only button that opens it.
fn link_bar(url: &str, cx: &mut Context<Smoke>) -> AnyElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .px(px(metric::SIDE))
        .border_t_1()
        .border_color(rgb(color::RAISED))
        .child(
            div()
                .id("files-link")
                .debug_selector(|| "files-link".into())
                .flex_1()
                .min_w_0()
                .max_h(px(metric::TOUCH * 2.))
                .overflow_y_scroll()
                .text_points(text::SECONDARY)
                .child(host_text::line(url, 8192)),
        )
        .child(
            button("files-link-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                if let Some(sheet) = &mut this.shell.files_sheet.sheet {
                    sheet.link = None;
                    cx.notify();
                }
            })),
        )
        .child(
            button("files-link-open", "Open in Browser")
                .on_click(cx.listener(|this, _, _, cx| this.files_open_link(cx))),
        )
        .into_any_element()
}
