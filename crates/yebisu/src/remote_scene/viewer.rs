//! What a host shows of its files: one of them in a sheet of yebisu's own, a folder
//! in the sheet for choosing (`files`), and a file that was copied there, for this
//! iPad's clipboard. The person is asked first (`notice`), nothing of a file is
//! run, and a PDF or what yebisu does not know goes to the system's share sheet.
use super::{
    RemoteSurface, SurfaceEvent,
    files::{self, Files, Purpose},
    sent,
};
use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, Image, ImageFormat,
    IntoElement as _, Subscription, Window,
};
use reading::Kind;
pub(super) use reading::{Part, Reading};
use view::{Viewer, ViewerEvent};
use yebisu_scene_client::{Link, Uplink};

mod lines;
mod reading;
mod view;

/// The number of a `browse` that belongs to no `pick`.
pub(super) const LOOK: u32 = 0;
/// Questions of the gallery count from 1; these begin here, and each file has
/// room for so many parts.
const FIRST_ID: u32 = 1 << 31;
const IDS: u32 = 1 << 16;
/// A copied file that is larger stays on the host.
const MAX_CLIP: u64 = 12 << 20;

pub(super) struct Open {
    viewer: Entity<Viewer>,
    _events: Subscription,
}

/// A copied file on its way to the clipboard.
pub(super) struct Clip {
    id: u32,
    reading: Reading,
    from: Uplink,
}

#[derive(Default)]
pub(super) struct Shelf {
    open: Option<Open>,
    clip: Option<Clip>,
    /// Files asked for so far.
    count: u32,
}

impl Shelf {
    pub(super) const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn first_id(&mut self) -> u32 {
        self.count = self.count.wrapping_add(1);
        FIRST_ID | self.count.wrapping_mul(IDS)
    }
}

/// A place that a host may name: all of a path, without a step back.
pub(super) fn is_place(path: &str) -> bool {
    files::is_path(path)
}

impl RemoteSurface {
    /// The person looks at something of the host's files.
    pub(super) fn looks(&self) -> bool {
        self.viewer.is_open() || self.files_are_looked_at()
    }

    /// The person wants to see what the host named.
    pub(super) fn show_place(
        &mut self,
        path: &str,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !reveal && !path.ends_with('/') {
            self.show_file(path.to_owned(), window, cx);
            return;
        }
        let Some(uplink) = self.link.as_ref().and_then(Link::uplink) else {
            self.say_offline(cx);
            return;
        };
        let (folder, marked) = files::folder_of(path, reveal);
        let files = Files::new(LOOK, Purpose::Look { marked }, &folder);
        self.show_files(LOOK, files, uplink, window, cx);
    }

    fn say_offline(&mut self, cx: &mut Context<Self>) {
        let words = format!("Not connected to {}.", self.host);
        self.note(words, cx);
    }

    /// Shows one file, over the folder it was chosen in.
    pub(super) fn show_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uplink) = self.link.as_ref().and_then(Link::uplink) else {
            self.say_offline(cx);
            return;
        };
        self.drop_viewer(window, cx);
        let (host, id) = (self.host.clone(), self.viewer.first_id());
        let viewer = cx.new(|cx| Viewer::new(host, path, id, uplink, window, cx));
        let events = cx.subscribe_in(&viewer, window, |this, _, event, window, cx| match event {
            ViewerEvent::Close => this.close_viewer(window, cx),
            ViewerEvent::Say(words) => cx.emit(SurfaceEvent::Notice(words.clone())),
        });
        self.viewer.open = Some(Open {
            viewer,
            _events: events,
        });
        cx.notify();
    }

    fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_viewer(window, cx);
        self.take_keys(window, cx);
        self.ask_next(window, cx);
    }

    pub(super) fn drop_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.viewer.open.take() {
            open.viewer.update(cx, |viewer, _| viewer.close(window));
        }
    }

    /// The host copied a file.
    pub(super) fn take_clip(&mut self, path: String, from: Uplink, cx: &mut Context<Self>) {
        self.forget_clip();
        if !is_place(&path) {
            return;
        }
        let mut reading = Reading::new(path);
        reading.want_all();
        let id = self.viewer.first_id();
        self.viewer.clip = Some(Clip { id, reading, from });
        self.read_clip(cx);
    }

    /// Something newer is on the clipboard.
    pub(super) fn forget_clip(&mut self) {
        self.viewer.clip = None;
    }

    fn read_clip(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = &mut self.viewer.clip else {
            return;
        };
        let is_large = clip.reading.total().is_some_and(|total| total > MAX_CLIP);
        if clip.reading.trouble().is_some() || is_large {
            self.viewer.clip = None;
            let words = format!(
                "{} copied something that did not reach this iPad's clipboard.",
                self.host
            );
            self.note(words, cx);
            return;
        }
        if !clip.reading.is_done() {
            clip.id = clip.id.wrapping_add(1);
            if let Some(question) = clip.reading.next(clip.id) {
                sent(clip.from.send(question));
            }
            return;
        }
        let item = clip_item(&clip.reading);
        self.viewer.clip = None;
        match item {
            Some(item) => cx.write_to_clipboard(item),
            None => {
                let words = format!(
                    "{} copied a file that this iPad's clipboard does not take.",
                    self.host
                );
                self.note(words, cx);
            }
        }
    }

    /// A part of a file. Nobody may wait for it any more.
    pub(super) fn hear_content(
        &mut self,
        id: u32,
        part: &Part<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.viewer.open {
            let viewer = open.viewer.clone();
            if viewer.update(cx, |viewer, cx| viewer.hear(id, part, window, cx)) {
                return;
            }
        }
        if self.hear_sound_part(id, part, cx) {
            return;
        }
        if let Some(clip) = &mut self.viewer.clip
            && clip.reading.is_asked(id)
        {
            clip.reading.put(part);
            self.read_clip(cx);
        }
    }

    /// The connection may be another one.
    pub(super) fn follow_viewer(&mut self, cx: &mut Context<Self>) {
        let uplink = self.link.as_ref().and_then(Link::uplink);
        if let Some(open) = &self.viewer.open {
            open.viewer
                .update(cx, |viewer, cx| viewer.follow(uplink, cx));
        }
        // What was copied before the break is not fetched over the next link.
        if self
            .viewer
            .clip
            .as_ref()
            .is_some_and(|clip| !clip.from.is_open())
        {
            self.forget_clip();
        }
    }

    pub(super) fn viewer_takes_keys(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = &self.viewer.open else {
            return false;
        };
        open.viewer
            .update(cx, |viewer, cx| viewer.take_keys(window, cx));
        true
    }

    pub(super) fn render_viewer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.viewer.open.as_ref()?;
        let around = self.around;
        open.viewer
            .update(cx, |viewer, cx| viewer.set_around(around, cx));
        Some(open.viewer.clone().into_any_element())
    }
}

/// What the clipboard takes of a file that is whole.
fn clip_item(reading: &Reading) -> Option<ClipboardItem> {
    let bytes = reading.bytes();
    match reading.kind()? {
        Kind::Text => {
            let text = std::str::from_utf8(bytes).ok()?;
            Some(ClipboardItem::new_string(text.to_owned()))
        }
        Kind::Picture => {
            let format = match bytes {
                [0x89, ..] => ImageFormat::Png,
                [0xff, ..] => ImageFormat::Jpeg,
                [b'G', ..] => ImageFormat::Gif,
                _ => ImageFormat::Webp,
            };
            let image = Image::from_bytes(format, bytes.to_vec());
            Some(ClipboardItem::new_image(&image))
        }
        Kind::Pdf | Kind::Other => None,
    }
}

/// What tests ask.
#[cfg(test)]
impl RemoteSurface {
    pub(super) fn viewed(&self) -> Option<&Entity<Viewer>> {
        self.viewer.open.as_ref().map(|open| &open.viewer)
    }

    /// The number of the part that is on its way.
    pub(super) fn asked_part(&self, cx: &gpui::App) -> Option<u32> {
        let viewer = self.viewed().and_then(|viewer| viewer.read(cx).asked());
        let clip = self.viewer.clip.as_ref();
        viewer.or_else(|| clip.and_then(|clip| clip.reading.asked()))
    }
}
