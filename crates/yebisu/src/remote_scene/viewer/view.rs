//! The sheet that shows one file of the host.
use super::{
    lines::wrapped,
    reading::{Kind, MAX_FILE, MAX_TEXT, Part, Reading, Trouble},
};
use crate::{
    remote_scene::{
        Around, files,
        notice::shortened,
        sent, share,
        sheet::{
            self,
            look::Look,
            parts::{self, Tone},
            picture,
        },
    },
    shell::{
        scroll_indicator::ScrollIndicator,
        style::{metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, ImageSource, KeyDownEvent,
    ObjectFit, Render, RenderImage, Role, SharedString, StyledImage as _, Task,
    UniformListScrollHandle, Window, div, img, prelude::*, px, rgb, uniform_list,
};
use std::{ops::Range, rc::Rc, sync::Arc};
use yebisu_scene_client::Uplink;

const FONT: &str = "SauceCodePro Nerd Font Mono";
/// Of a line of text, and of one letter in it.
const LINE: f32 = 18.0;
const LETTER: f32 = text::SECONDARY * 0.62;
const SHARE: &str = "Share";

pub(in crate::remote_scene) enum ViewerEvent {
    Close,
    /// A sentence for the note.
    Say(String),
}

/// What is made of the bytes for the screen.
enum Shown {
    Nothing,
    Text {
        text: Arc<str>,
        /// How wide the lines were made.
        columns: usize,
        lines: Rc<Vec<String>>,
        is_cut: bool,
    },
    Picture(Arc<RenderImage>),
    /// It begins like a picture and is none that can be shown.
    Broken,
}

pub(in crate::remote_scene) struct Viewer {
    host: SharedString,
    /// As it may be shown.
    name: String,
    reading: Reading,
    /// The next question's number.
    id: u32,
    shown: Shown,
    /// Unpacks a picture, makes lines, or writes the file for the system.
    work: Option<Task<()>>,
    is_sharing: bool,
    uplink: Uplink,
    focus: FocusHandle,
    rows: UniformListScrollHandle,
    thumb: ScrollIndicator,
    around: Around,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Viewer {
    pub(in crate::remote_scene) fn new(
        host: SharedString,
        path: String,
        id: u32,
        uplink: Uplink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rows = UniformListScrollHandle::new();
        let mut thumb = ScrollIndicator::default();
        thumb.share(&rows.0.borrow().base_handle);
        let mut this = Self {
            host,
            name: files::shown(files::last(&path)),
            reading: Reading::new(path),
            id,
            shown: Shown::Nothing,
            work: None,
            is_sharing: false,
            uplink,
            focus: cx.focus_handle(),
            rows,
            thumb,
            around: Around::default(),
        };
        this.ask();
        this.focus.focus(window, cx);
        this
    }

    fn ask(&mut self) {
        if let Some(question) = self.reading.next(self.id.wrapping_add(1)) {
            self.id = self.id.wrapping_add(1);
            sent(self.uplink.send(question));
        }
    }

    /// The link is another one, or the same.
    pub(in crate::remote_scene) fn follow(
        &mut self,
        uplink: Option<Uplink>,
        cx: &mut Context<Self>,
    ) {
        if let Some(uplink) = uplink
            && uplink.connection() != self.uplink.connection()
        {
            self.uplink = uplink;
            self.reading.ask_again();
            self.ask();
        }
        cx.notify();
    }

    /// Takes a part. False if it is not for this file.
    pub(in crate::remote_scene) fn hear(
        &mut self,
        id: u32,
        part: &Part<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.reading.is_asked(id) {
            return false;
        }
        self.reading.put(part);
        self.ask();
        if self.reading.trouble().is_some() {
            self.is_sharing = false;
        } else if self.reading.is_done() {
            if self.is_sharing {
                self.hand_on(window, cx);
            } else {
                self.unpack(window, cx);
            }
        }
        cx.notify();
        true
    }

    /// Makes what is shown, on a worker.
    fn unpack(&mut self, window: &Window, cx: &mut Context<Self>) {
        match self.reading.kind() {
            Some(Kind::Text) => {
                let end = self.reading.bytes().len().min(MAX_TEXT as usize);
                let start = self.reading.bytes().get(..end).unwrap_or_default();
                self.shown = Shown::Text {
                    text: String::from_utf8_lossy(start).into(),
                    columns: 0,
                    lines: Rc::default(),
                    is_cut: false,
                };
                self.wrap(window, cx);
            }
            Some(Kind::Picture) if self.reading.is_whole() => {
                let bytes = self.reading.bytes().to_vec();
                let work = cx
                    .background_executor()
                    .spawn(async move { picture::unpack(&bytes) });
                self.work = Some(cx.spawn(async move |weak, cx| {
                    let pixels = work.await;
                    let _closed = weak.update(cx, |this, cx| {
                        this.shown = match pixels {
                            Some(pixels) => Shown::Picture(picture::texture(pixels)),
                            None => Shown::Broken,
                        };
                        cx.notify();
                    });
                }));
            }
            _ => {}
        }
    }

    fn columns(&self, window: &Window) -> usize {
        let width = f32::from(sheet::place(window, &self.around).bounds.size.width);
        ((width - 2.0 * metric::SIDE) / (LETTER * window.rem_size().as_f32() / 16.0)) as usize
    }

    /// Makes the lines of a text for the width that the sheet has now.
    fn wrap(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wanted = self.columns(window);
        let Shown::Text { text, columns, .. } = &mut self.shown else {
            return;
        };
        if *columns == wanted {
            return;
        }
        *columns = wanted;
        let text = text.clone();
        let work = cx
            .background_executor()
            .spawn(async move { wrapped(&text, wanted) });
        self.work = Some(cx.spawn(async move |weak, cx| {
            let (made, was_cut) = work.await;
            let _closed = weak.update(cx, |this, cx| {
                if let Shown::Text { lines, is_cut, .. } = &mut this.shown {
                    *lines = Rc::new(made);
                    *is_cut = was_cut;
                }
                cx.notify();
            });
        }));
    }

    /// The person wants another app to have it.
    fn share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sharing {
            return;
        }
        self.is_sharing = true;
        self.reading.want_all();
        if self.reading.is_whole() {
            self.hand_on(window, cx);
        } else {
            self.ask();
        }
        cx.notify();
    }

    fn hand_on(&mut self, window: &Window, cx: &mut Context<Self>) {
        let name = files::file_name(self.reading.path());
        let bytes = self.reading.bytes().to_vec();
        let work = cx
            .background_executor()
            .spawn(async move { share::write(&name, &bytes) });
        self.work = Some(cx.spawn_in(window, async move |weak, cx| {
            let written = work.await;
            let _closed = weak.update_in(cx, |this, window, cx| {
                this.is_sharing = false;
                let is_shown = written.is_ok_and(|path| share::offer(&path, window));
                if !is_shown {
                    let words = format!("{} could not be handed on.", this.name);
                    cx.emit(ViewerEvent::Say(words));
                }
                // A text may have waited for it.
                if matches!(this.shown, Shown::Nothing) {
                    this.unpack(window, cx);
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::remote_scene) fn set_around(&mut self, around: Around, cx: &mut Context<Self>) {
        if self.around != around {
            self.around = around;
            cx.notify();
        }
    }

    pub(in crate::remote_scene) fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The surface lets go of it: so does the atlas.
    pub(in crate::remote_scene) fn close(&mut self, window: &mut Window) {
        self.work = None;
        if let Shown::Picture(picture) = std::mem::replace(&mut self.shown, Shown::Nothing) {
            let _gone = window.drop_image(picture);
        }
        share::clear();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && !event.is_held {
            cx.emit(ViewerEvent::Close);
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    /// What stands where the file is not.
    fn words(&self) -> String {
        let host = &self.host;
        if let Some(trouble) = self.reading.trouble() {
            return match trouble {
                Trouble::Host(words) => {
                    format!("{host} cannot read it. It says: {}", shortened(words))
                }
                Trouble::TooLarge(bytes) => format!(
                    "It has {}, and yebisu hands on no more than {}.",
                    files::size(*bytes),
                    files::size(MAX_FILE)
                ),
                Trouble::Changed => "The file changed while it was read.".to_owned(),
            };
        }
        let Some(kind) = self.reading.kind() else {
            return format!("Asking {host}…");
        };
        if !self.reading.is_done() {
            let here = files::size(self.reading.bytes().len() as u64);
            let total = files::size(self.reading.total().unwrap_or(0));
            return format!("{here} of {total} are here.");
        }
        let hint = "“Share” hands it to another app on this iPad, or keeps it in Files.";
        match kind {
            Kind::Pdf => format!("This is a PDF. yebisu does not show it itself. {hint}"),
            Kind::Other => format!("yebisu does not know this kind of file. {hint}"),
            Kind::Picture if !self.reading.is_whole() => {
                format!("This picture is too large to be shown here. {hint}")
            }
            Kind::Picture if matches!(self.shown, Shown::Broken) => {
                format!("This picture cannot be shown. {hint}")
            }
            Kind::Picture | Kind::Text => "One moment…".to_owned(),
        }
    }

    fn render_header(
        &self,
        place: &sheet::Place,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const CLOSE: &str = "Close";
        let close = parts::plain_button("remote-viewer-close", CLOSE, look)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Close)))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::REMOTE_VIEWER_CLOSE,
                CLOSE,
            ));
        let title = div()
            .id("remote-viewer-title")
            .role(Role::Heading)
            .flex_1()
            .min_w_0()
            .text_center()
            .truncate()
            .text_points(text::SHEET_TITLE)
            .font_weight(weight::SEMIBOLD)
            .child(format!("{} on {}", self.name, self.host));
        let can = self.reading.can_be_whole() && !self.is_sharing && self.uplink.is_open();
        let share = parts::button("remote-viewer-share", SHARE, Tone::Usual, can, look)
            .when(can, |button| {
                button.on_click(cx.listener(|this, _, window, cx| this.share(window, cx)))
            })
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::REMOTE_VIEWER_SHARE,
                SHARE,
            ));
        parts::header("remote-viewer-header", place, look)
            .gap(px(metric::INLINE_GAP))
            .child(close)
            .child(title)
            .child(share)
            .into_any_element()
    }

    /// Where it is, and how much of it this is.
    fn render_line(&self, look: &Look) -> AnyElement {
        let mut words = files::short_path(self.reading.path());
        if let Some(total) = self.reading.total() {
            words = format!("{words}, {}", files::size(total));
            let is_part = self.reading.kind() == Some(Kind::Text) && total > MAX_TEXT;
            let is_cut = matches!(self.shown, Shown::Text { is_cut: true, .. });
            if is_part || is_cut {
                words.push_str(". Only its beginning is shown.");
            }
        }
        let is_lost = !self.uplink.is_open() && !self.reading.is_done();
        let lost = is_lost.then(|| format!("Not connected to {}.", self.host));
        div()
            .flex_none()
            .px(px(metric::SIDE))
            .py(px(metric::SMALL_INSET))
            .text_points(text::SECONDARY)
            .text_color(rgb(look.muted))
            .line_clamp(3)
            .child(words)
            .children(lost.map(|lost| div().text_color(rgb(look.yellow)).child(lost)))
            .into_any_element()
    }

    fn render_file(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let place = div().flex_1().min_h_0().relative();
        match &self.shown {
            Shown::Text { lines, .. } if !lines.is_empty() => {
                let rows = lines.clone();
                let list = uniform_list(
                    "remote-viewer-lines",
                    rows.len(),
                    cx.processor(move |_, range: Range<usize>, _: &mut Window, _| {
                        let rows = rows.get(range).unwrap_or_default();
                        let row = |line: &String| {
                            div()
                                .h(px(LINE))
                                .px(px(metric::SIDE))
                                .whitespace_nowrap()
                                .child(line.clone())
                        };
                        rows.iter().map(row).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.rows)
                .size_full()
                .font_family(FONT)
                .text_points(text::SECONDARY)
                .line_height(px(LINE));
                place
                    .id("remote-viewer-text")
                    .debug_selector(|| "remote-viewer-text".into())
                    .bg(rgb(look.field))
                    .child(list)
                    .child(self.thumb.thumb())
                    .into_any_element()
            }
            Shown::Picture(picture) => place
                .id("remote-viewer-picture")
                .debug_selector(|| "remote-viewer-picture".into())
                .role(Role::Image)
                .aria_label(self.name.clone())
                .p(px(metric::INSET))
                .bg(rgb(look.field))
                .child(
                    img(ImageSource::Render(picture.clone()))
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown),
                )
                .into_any_element(),
            _ => place
                .id("remote-viewer-words")
                .debug_selector(|| "remote-viewer-words".into())
                .role(Role::Status)
                .p(px(metric::SIDE))
                .text_color(rgb(look.muted))
                .child(self.words())
                .into_any_element(),
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wrap(window, cx);
        let look = Look::of(window);
        let place = sheet::place(window, &self.around);
        let panel = sheet::panel("remote-viewer-panel", self.name.clone(), &place, &look)
            .child(self.render_header(&place, &look, cx))
            .child(self.render_line(&look))
            .child(self.render_file(&look, cx));
        sheet::behind("remote-viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(panel)
    }
}

/// What tests ask.
#[cfg(test)]
impl Viewer {
    pub(in crate::remote_scene) fn said(&self) -> String {
        self.words()
    }

    pub(in crate::remote_scene) fn lines(&self) -> Vec<String> {
        match &self.shown {
            Shown::Text { lines, .. } => lines.to_vec(),
            _ => Vec::new(),
        }
    }

    pub(in crate::remote_scene) const fn asked(&self) -> Option<u32> {
        self.reading.asked()
    }
}
