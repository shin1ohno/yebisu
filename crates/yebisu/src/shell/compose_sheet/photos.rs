//! The photos of the messages. A worker reads them one at a time, so that
//! eight large photos never need the memory of eight at once, and they stay
//! in memory for as long as a draft or the open sheet has them.
use super::HERDR_2;
use crate::{
    app::Smoke,
    handoff::{
        CORE_IMAGE_LIMIT,
        pictures::{FILE_LIMIT, Photo, photo},
    },
};
use gpui::Context;
use std::collections::{BTreeMap, VecDeque};
use yebisu_parity::compose::{AttachFailure, AttachmentId, Msg};

#[derive(Default)]
pub(super) struct Photos {
    ready: BTreeMap<AttachmentId, Photo>,
    waiting: VecDeque<Waiting>,
    reading: bool,
}

struct Waiting {
    id: AttachmentId,
    bytes: Vec<u8>,
    /// The most bytes that the host takes.
    limit: usize,
}

impl Photos {
    pub(super) fn get(&self, id: AttachmentId) -> Option<&Photo> {
        self.ready.get(&id)
    }

    /// How many photos are in memory. Tests only.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.ready.len()
    }
}

impl Smoke {
    /// Adds a picture to the open message.
    pub(super) fn attach_photo(&mut self, name: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if let Some(id) = self.begin_photo(name, cx) {
            self.read_photo(id, bytes, cx);
        }
    }

    /// Shows a photo that is on its way; `None` when the sheet takes no more.
    pub(super) fn begin_photo(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<AttachmentId> {
        let field = self.compose_field()?;
        let id = self.shell.compose.desk.new_photo();
        field.update(cx, |field, cx| {
            field.take(Msg::AttachLoading(id, name.to_owned()), cx);
            field.composer().uses(id).then_some(id)
        })
    }

    pub(super) fn read_photo(&mut self, id: AttachmentId, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let limit = self.photo_limit(id, cx);
        let waiting = Waiting { id, bytes, limit };
        self.shell.compose.photos.waiting.push_back(waiting);
        self.read_next_photo(cx);
    }

    /// The most bytes for the host of the photo's message. Another terminal
    /// can be in front when a photo comes late.
    fn photo_limit(&self, id: AttachmentId, cx: &Context<Self>) -> usize {
        let compose = &self.shell.compose;
        let mut drafts = compose.desk.drafts().iter();
        let draft = drafts.find(|(_, draft)| draft.attachments.iter().any(|photo| photo.id == id));
        let core = match (draft, &compose.open) {
            (Some((key, _)), _) => key.host.starts_with(HERDR_2),
            (None, Some(open)) => {
                let key = open.field.read(cx).composer().key();
                key.host.starts_with(HERDR_2)
            }
            (None, None) => true,
        };
        if core { CORE_IMAGE_LIMIT } else { FILE_LIMIT }
    }

    fn read_next_photo(&mut self, cx: &mut Context<Self>) {
        if self.shell.compose.photos.reading {
            return;
        }
        while let Some(next) = self.shell.compose.photos.waiting.pop_front() {
            if !self.uses_photo(next.id, cx) {
                continue;
            }
            self.shell.compose.photos.reading = true;
            let work = cx
                .background_executor()
                .spawn(async move { photo(next.bytes, next.limit) });
            cx.spawn(async move |weak, cx| {
                let result = work.await;
                let _ = weak.update(cx, |this, cx| {
                    this.shell.compose.photos.reading = false;
                    this.end_photo(next.id, result, cx);
                    this.read_next_photo(cx);
                });
            })
            .detach();
            return;
        }
    }

    /// A photo is ready or failed: the open sheet or the draft learns it.
    pub(super) fn end_photo(
        &mut self,
        id: AttachmentId,
        result: Result<Photo, AttachFailure>,
        cx: &mut Context<Self>,
    ) {
        let field = self
            .compose_field()
            .filter(|field| field.read(cx).composer().uses(id));
        match result {
            Ok(photo) => {
                let (bytes, width, height) = (photo.bytes.len(), photo.width, photo.height);
                if let Some(field) = field {
                    let msg = Msg::AttachReady {
                        id,
                        bytes,
                        width,
                        height,
                    };
                    let desk = &self.shell.compose.desk;
                    field.update(cx, |field, cx| {
                        desk.share_room(field.composer_mut());
                        field.take(msg, cx);
                    });
                } else {
                    self.shell
                        .compose
                        .desk
                        .photo_ready(id, bytes, width, height);
                }
                self.shell.compose.photos.ready.insert(id, photo);
            }
            Err(failure) => {
                if let Some(field) = field {
                    field.update(cx, |field, cx| {
                        field.take(Msg::AttachFailed(id, failure), cx);
                    });
                } else {
                    self.shell.compose.desk.photo_failed(id, failure);
                }
            }
        }
        self.drop_unused_photos(cx);
        cx.notify();
    }

    fn uses_photo(&self, id: AttachmentId, cx: &Context<Self>) -> bool {
        self.shell.compose.desk.uses(id)
            || self
                .compose_field()
                .is_some_and(|field| field.read(cx).composer().uses(id))
    }

    /// Frees the photos that were sent, removed or discarded.
    pub(super) fn drop_unused_photos(&mut self, cx: &Context<Self>) {
        let mut ready = std::mem::take(&mut self.shell.compose.photos.ready);
        ready.retain(|id, _| self.uses_photo(*id, cx));
        self.shell.compose.photos.ready = ready;
    }
}
