//! The host's files over this surface: the sheet that answers a `pick`, and the
//! one that shows a folder. The dialog is yebisu's own and the files are the
//! host's. Nothing is answered without a press of the person on a button that has
//! been there to be read, and Cancel is always there.
use super::{RemoteSurface, notice::Question, sent};
use gpui::{AnyElement, AppContext as _, Context, Entity, IntoElement as _, Subscription, Window};
use view::{FilesEvent, FilesSheet};
use yebisu_scene_client::Uplink;
use yebisu_scene_wire::{ClientControl, FolderPage, Pick};

mod model;
mod names;
mod view;

pub(crate) use model::Places;
pub(super) use model::{Files, Purpose, is_path};
pub(super) use names::{file_name, folder_of, last, read, short_path, size};

pub(super) struct Open {
    /// Of the `pick`.
    id: u32,
    /// It shows a folder and answers nothing. The number does not tell: a host may
    /// give its question any.
    is_look: bool,
    sheet: Entity<FilesSheet>,
    _events: Subscription,
}

impl RemoteSurface {
    /// A sheet of files, or one file.
    pub(super) const fn files_are_shown(&self) -> bool {
        self.files.is_some() || self.viewer.is_open()
    }

    /// The sheet shows a folder and asks nothing.
    pub(super) fn files_are_looked_at(&self) -> bool {
        self.files.as_ref().is_some_and(|open| open.is_look)
    }

    /// The host asks for files, and its question is the first one.
    pub(super) fn choose_files(
        &mut self,
        id: u32,
        pick: Pick,
        uplink: Uplink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = Files::new(id, Purpose::Choose(pick), "");
        self.show_files(id, files, uplink, window, cx);
    }

    pub(super) fn show_files(
        &mut self,
        id: u32,
        files: Files,
        uplink: Uplink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (host, places) = (self.host.clone(), self.places.clone());
        let is_look = matches!(files.purpose, Purpose::Look { .. });
        let sheet = cx.new(|cx| FilesSheet::new(host, files, places, uplink, window, cx));
        let events = cx.subscribe_in(&sheet, window, |this, sheet, event, window, cx| {
            let places = sheet.read(cx).places().clone();
            this.places = places;
            let paths = match event {
                FilesEvent::Cancel => None,
                FilesEvent::Chosen(paths) => Some(paths.clone()),
                FilesEvent::Open(path) => {
                    this.show_file(path.clone(), window, cx);
                    return;
                }
            };
            this.picked(paths, window, cx);
        });
        self.files = Some(Open {
            id,
            is_look,
            sheet,
            _events: events,
        });
        cx.notify();
    }

    fn picked(&mut self, paths: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.files_are_looked_at() {
            if let Some(Question::Pick { id, from, .. }) = self.notice.take_first() {
                sent(from.send(ClientControl::Picked { id, paths }));
            }
            self.gate.close();
            self.notice.is_pick_answered = true;
        }
        self.close_files(window, cx);
        self.ask_next(window, cx);
    }

    /// The sheet goes, and the window has its keys again.
    pub(super) fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.take().is_some() {
            self.take_keys(window, cx);
        }
    }

    /// The question of the open sheet came again over another connection.
    pub(super) fn follow_files(&self, id: u32, uplink: &Uplink, cx: &mut Context<Self>) {
        if let Some(open) = self.files.as_ref().filter(|open| open.id == id) {
            let uplink = uplink.clone();
            open.sheet.update(cx, |sheet, cx| sheet.follow(uplink, cx));
        }
    }

    /// What its buttons do depends on the connection.
    pub(super) fn redraw_files(&self, cx: &mut Context<Self>) {
        if let Some(open) = &self.files {
            open.sheet.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn hear_folder(&self, id: u32, page: FolderPage, cx: &mut Context<Self>) {
        if let Some(open) = self.files.as_ref().filter(|open| open.id == id) {
            open.sheet.update(cx, |sheet, cx| sheet.hear(page, cx));
        }
    }

    pub(super) fn files_take_keys(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = &self.files else {
            return false;
        };
        open.sheet
            .update(cx, |sheet, cx| sheet.take_keys(window, cx));
        true
    }

    pub(super) fn render_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.files.as_ref()?;
        let around = self.around;
        open.sheet.update(cx, |sheet, _| sheet.set_around(around));
        Some(open.sheet.clone().into_any_element())
    }
}

/// What tests ask.
#[cfg(test)]
impl RemoteSurface {
    /// The folder on the sheet.
    pub(super) fn files_path(&self, cx: &gpui::App) -> Option<String> {
        let open = self.files.as_ref()?;
        Some(open.sheet.read(cx).files().folder.path.clone())
    }

    /// The sheet says that the host does not answer.
    pub(super) fn files_are_slow(&self, cx: &gpui::App) -> bool {
        let sheet = self.files.as_ref().map(|open| open.sheet.read(cx));
        sheet.is_some_and(FilesSheet::is_slow)
    }
}
