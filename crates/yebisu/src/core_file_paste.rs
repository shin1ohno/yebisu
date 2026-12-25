//! Pasting a file into a Herdr 2 terminal: its bytes go to the host with
//! `terminal.put`, and the path the host answers with is pasted once, without
//! Return, where the paste began. It is the upload of a picture
//! (`core_paste_view.rs`) with other bytes, so keys typed meanwhile wait and
//! follow it, and a changed pane, host or session cancels it.
use crate::{app::Smoke, clipboard_file::Read, core::Upload, core_paste_view::paste_error};
use gpui::Context;

impl Smoke {
    /// Starts the file paste at the current stamp; `start_paste` admitted it.
    pub(crate) fn start_core_file(&mut self, read: Read, cx: &mut Context<Self>) {
        let upload = move || {
            let file = read().map_err(paste_error)?;
            Ok(Upload::file(file.name, file.bytes))
        };
        self.start_core_upload("Sending the file", upload, cx);
    }
}
