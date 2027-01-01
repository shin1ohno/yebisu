//! The upload of copied files (`clipboard_file.rs`), and the one paste of
//! their host paths that follows, in order, without Return, where the paste
//! began. It is the upload of a picture with other bytes, so keys typed
//! meanwhile wait and follow it, and a changed pane, host or session cancels
//! it: the file being sent is the last. Nothing is sent when one cannot be
//! read.
//!
//! Herdr 2 takes each file with `terminal.put`, under its own name. Herdr 1's
//! bridge takes one picture only, so files go over the host's SSH connection,
//! as the photos of a message do, under names that yebisu makes: the name is
//! a word of a command there.
use crate::{
    Error, Result,
    app::Smoke,
    clipboard_file::{CANCELLED, Content, File, Files, Limits, extension, short, shown_name},
    core::Upload,
    core_paste_view::paste_error,
    handoff::{CORE_IMAGE_LIMIT, Prepared, pictures::FILE_LIMIT},
    handoff_ticket::PasteTicket,
    host_text::excerpt,
    shell::compose_sheet::host_files::{HostFile, Put},
};
use gpui::Context;
use sheprd_client::protocol::MAX_CLIPBOARD_IMAGE_PAYLOAD;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use yebisu_parity::compose::SendFailure;

pub(crate) const STATUS: &str = "Sending files";

pub(crate) const CORE_LIMITS: Limits = Limits {
    picture: CORE_IMAGE_LIMIT,
    file: CORE_IMAGE_LIMIT,
};
pub(crate) const SSH_LIMITS: Limits = Limits {
    picture: MAX_CLIPBOARD_IMAGE_PAYLOAD,
    file: FILE_LIMIT,
};

/// The most characters of a host's own words beside a name and a count.
const WHY: usize = 80;

/// `why` the file `name` did not arrive, after `sent` of `files` did. Those
/// stay on the host, so the person is told of them. All of it fits a notice.
pub(crate) fn part(why: String, name: &str, sent: usize, files: usize) -> String {
    if files > 1 {
        let name = shown_name(name);
        let start: String = why.chars().take(2 * WHY).collect();
        let why = short(&excerpt(start.as_bytes()), WHY);
        format!("{name}: {why} ({sent} of {files} files sent, none pasted)")
    } else {
        why
    }
}

impl Smoke {
    /// Starts the file paste at the current stamp; `start_paste` admitted it.
    pub(crate) fn start_core_files(&mut self, files: Files, cx: &mut Context<Self>) {
        let upload = move |ticket: &PasteTicket| {
            let read = files.read(CORE_LIMITS, &|| ticket.pending());
            Ok(match read.map_err(paste_error)? {
                Content::Picture(png) => Upload::image(png),
                Content::Files(files) => {
                    Upload::files(files.into_iter().map(|file| (file.name, file.bytes)))
                }
            })
        };
        self.start_core_upload(STATUS, "pasted_files", upload, cx);
    }
}

/// The way of files to a Herdr 1 host.
pub(crate) struct Ssh {
    pub put: Option<Put>,
    pub host: String,
}

impl Ssh {
    /// Reads the files, stores them on the host and answers the paste: their
    /// paths, or the picture that a single file is. `stop` ends it. Blocks, so
    /// only on a worker.
    pub(crate) fn send(&self, files: Files, stop: &AtomicBool) -> Result<Prepared> {
        let files = match files.read(SSH_LIMITS, &|| !stop.load(Ordering::Acquire))? {
            Content::Picture(png) => return Ok(Prepared::Image(png)),
            Content::Files(files) => files,
        };
        let failed = |text: &str| Error::Ssh(text.to_owned());
        let put = self
            .put
            .as_ref()
            .ok_or_else(|| failed("Paste failed: this host takes no files"))?;
        let count = files.len();
        let mut paths = Vec::with_capacity(count);
        // Each is freed once it is on the host.
        for (sent, File { name, bytes }) in files.into_iter().enumerate() {
            if stop.load(Ordering::Acquire) {
                return Err(failed(CANCELLED));
            }
            let file = HostFile {
                host: &self.host,
                name: &plain_name(sent, &name),
                bytes: &bytes,
            };
            let path = put(file, stop).map_err(|failure| {
                let why = match failure {
                    SendFailure::Cancelled => return failed(CANCELLED),
                    SendFailure::TimedOut => "Paste failed: the upload took too long",
                    SendFailure::BadAnswer => "Paste failed: unexpected host answer",
                    _ => "Paste failed: the host took no file over SSH",
                };
                Error::Ssh(part(why.into(), &name, sent, count))
            })?;
            paths.push(path);
        }
        crate::core::paste_path::join(&paths)
            .map(Prepared::Text)
            .map_err(Error::Ssh)
    }
}

/// A name for the upload script: nothing of the file's own but a plain
/// extension.
fn plain_name(index: usize, name: &str) -> String {
    match extension(Path::new(name)) {
        Some(extension) => format!("file-{}.{extension}", index + 1),
        None => format!("file-{}", index + 1),
    }
}

#[cfg(test)]
#[path = "core_file_paste_tests.rs"]
mod tests;
