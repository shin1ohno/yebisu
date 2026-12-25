//! Pasting files into a Herdr 2 terminal: the bytes of each go to the host
//! with `terminal.put`, and the paths the host answers with are pasted once,
//! in order, without Return, where the paste began. It is the upload of a
//! picture (`core_paste_view.rs`) with other bytes, so keys typed meanwhile
//! wait and follow it, and a changed pane, host or session cancels it: the
//! file being sent is the last. Nothing is sent when one cannot be read.
use crate::{
    app::Smoke, clipboard_file::Read, core::Upload, core_paste_view::paste_error,
    handoff_ticket::PasteTicket,
};
use gpui::Context;

impl Smoke {
    /// Starts the file paste at the current stamp; `start_paste` admitted it.
    pub(crate) fn start_core_files(&mut self, read: Read, cx: &mut Context<Self>) {
        let upload = move |ticket: &PasteTicket| {
            let files = read(&|| ticket.pending()).map_err(paste_error)?;
            Ok(Upload::files(
                files.into_iter().map(|file| (file.name, file.bytes)),
            ))
        };
        self.start_core_upload("Sending files", upload, cx);
    }
}
