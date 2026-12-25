//! Files that the person copied, for example in the Files app, and pictures
//! that only the system can decode.
//!
//! Types and names are read freely. The files themselves only after `begin`,
//! which the app calls for a paste of the person.
#![allow(
    unsafe_code,
    reason = "UIPasteboard's items, the blocks of their providers, and security scopes"
)]
use crate::photos::PhotoFailure;
use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSData, NSError, NSItemProvider, NSProgress, NSString, NSURL};
use objc2_ui_kit::{UIImage, UIPasteboard};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Once,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(50);
/// How the names of yebisu's folders for copies begin.
const PREFIX: &str = "yebisu-copied-";

/// The type identifiers of every item on the clipboard, and the number of the
/// change that brought them. iPadOS asks no question for them.
pub fn types() -> (isize, Vec<Vec<String>>) {
    let board = UIPasteboard::generalPasteboard();
    // SAFETY: the app reads its pasteboard on the main thread only. The number
    // comes first: content that is newer than it is refused by `begin`.
    let change = unsafe { board.changeCount() };
    let items = board
        .pasteboardTypesForItemSet(None)
        .map(|items| {
            items
                .iter()
                .map(|types| types.iter().map(|name| name.to_string()).collect())
                .collect()
        })
        .unwrap_or_default();
    (change, items)
}

/// A file to get from the clipboard.
pub enum Wanted<'a> {
    /// The item with this number, as this type.
    Data(usize, &'a str),
    /// The file that an address names: the one at `place` of the `of`
    /// addresses that the clipboard has, those of web pages with them.
    Address { place: usize, of: usize },
}

/// What the app that copied the item with this number calls it. It is no
/// content of the clipboard. Main thread only.
pub fn name(item: usize) -> Option<String> {
    // SAFETY: the app reads its pasteboard on the main thread only.
    let providers = unsafe { UIPasteboard::generalPasteboard().itemProviders() };
    let provider = providers.iter().nth(item)?;
    provider.suggestedName().map(|name| name.to_string())
}

/// A copied file on its way.
pub struct Copied {
    name: Option<String>,
    source: Source,
}

enum Source {
    /// The file where it is; reading it can need its security scope.
    InPlace(Retained<NSURL>),
    /// The system makes a copy, and first downloads the file if it must.
    Loading(Load),
    Lost(Missing),
}

struct Load {
    done: Receiver<Option<Kept>>,
    progress: Retained<NSProgress>,
}

impl Drop for Load {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// A copy in a folder of its own, for as long as this value lives.
struct Kept {
    folder: PathBuf,
    path: PathBuf,
}

impl Kept {
    /// Takes the file over: the system deletes it when its block returns.
    fn take(file: &Path) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{PREFIX}{}-{number}", std::process::id());
        let temporary = std::env::temp_dir();
        // The files are the person's: none stays for longer than its paste.
        static SWEPT: Once = Once::new();
        SWEPT.call_once(|| sweep(&temporary));
        let folder = temporary.join(name);
        fs::create_dir(&folder).ok()?;
        let mut path = folder.join("file");
        if let Some(extension) = file.extension() {
            path.set_extension(extension);
        }
        let kept = Self { folder, path };
        if fs::rename(file, &kept.path).is_err() {
            // Another volume. A copy follows a link, which a rename does not.
            if !fs::symlink_metadata(file).ok()?.is_file() {
                return None;
            }
            fs::copy(file, &kept.path).ok()?;
        }
        Some(kept)
    }
}

/// Removes what earlier runs left that ended in the middle of a paste. This
/// run has no folder yet.
fn sweep(temporary: &Path) {
    let Ok(entries) = fs::read_dir(temporary) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(PREFIX.as_bytes())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Starts to get files, one answer for each, in order. When the clipboard is
/// not the one of `change` any more, or has another count of addresses than
/// its types say, no file is sure to be the one that is meant, and none comes.
/// Main thread only, as every use of the pasteboard.
pub fn begin(change: isize, wanted: &[Wanted<'_>]) -> Vec<Copied> {
    let board = UIPasteboard::generalPasteboard();
    // Addresses are content: asked for only when one is needed.
    let addressed = wanted
        .iter()
        .any(|file| matches!(file, Wanted::Address { .. }));
    // SAFETY: the app reads its pasteboard on the main thread only.
    let (providers, addresses, same) = unsafe {
        let addresses = if addressed { board.URLs() } else { None };
        (
            board.itemProviders(),
            addresses,
            board.changeCount() == change,
        )
    };
    let lost = |missing| Copied {
        name: None,
        source: Source::Lost(missing),
    };
    let start = |file: &Wanted<'_>| match file {
        Wanted::Data(item, kind) => {
            let provider = providers.iter().nth(*item)?;
            Some(Copied {
                name: provider.suggestedName().map(|name| name.to_string()),
                source: Source::Loading(load(&provider, kind)),
            })
        }
        Wanted::Address { place, of } => {
            let all = addresses.as_ref().filter(|all| all.len() == *of)?;
            let address = all.iter().nth(*place)?;
            address.isFileURL().then(|| Copied {
                name: address.lastPathComponent().map(|name| name.to_string()),
                source: Source::InPlace(address),
            })
        }
    };
    wanted
        .iter()
        .map(|file| {
            if same {
                start(file).unwrap_or_else(|| lost(Missing::Unreadable))
            } else {
                lost(Missing::Replaced)
            }
        })
        .collect()
}

fn load(provider: &NSItemProvider, kind: &str) -> Load {
    let (send, done) = sync_channel(1);
    let block = RcBlock::new(move |address: *mut NSURL, _: *mut NSError| {
        // SAFETY: the system passes nil or an object that lives for this call.
        let path = unsafe { address.as_ref() }.and_then(NSURL::path);
        let kept = path.and_then(|path| Kept::take(Path::new(&path.to_string())));
        // Nobody waits any more: the value comes back and deletes the copy.
        let _ = send.try_send(kept);
    });
    let kind = NSString::from_str(kind);
    // SAFETY: the block runs on a background queue; it holds a sender only.
    let progress = unsafe {
        provider.loadFileRepresentationForTypeIdentifier_completionHandler(&kind, &block)
    };
    Load { done, progress }
}

/// Why a copied file did not come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Stopped,
    /// It did not come in time, for example from iCloud.
    Late,
    /// Something else was copied before it was asked for.
    Replaced,
    Unreadable,
}

/// A file that can be read for as long as this value lives.
pub struct Ready {
    path: PathBuf,
    _kept: Option<Kept>,
    scope: Option<Retained<NSURL>>,
}

impl Ready {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        if let Some(address) = &self.scope {
            // SAFETY: `wait` started this access, and it is ended once.
            unsafe { address.stopAccessingSecurityScopedResource() };
        }
    }
}

impl Copied {
    /// What the file is called where it was copied, perhaps without its
    /// extension.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Waits for the file, on a worker, while it is `pending`.
    pub fn wait(self, pending: &dyn Fn() -> bool, limit: Duration) -> Result<Ready, Missing> {
        match self.source {
            Source::Lost(missing) => Err(missing),
            Source::InPlace(address) => {
                let path = address.path().ok_or(Missing::Unreadable)?;
                // SAFETY: `Ready` ends the access if it began.
                let scoped = unsafe { address.startAccessingSecurityScopedResource() };
                Ok(Ready {
                    path: PathBuf::from(path.to_string()),
                    _kept: None,
                    scope: scoped.then_some(address),
                })
            }
            Source::Loading(load) => {
                let end = Instant::now() + limit;
                loop {
                    if !pending() {
                        return Err(Missing::Stopped);
                    }
                    match load.done.recv_timeout(POLL) {
                        Ok(Some(kept)) => {
                            return Ok(Ready {
                                path: kept.path.clone(),
                                _kept: Some(kept),
                                scope: None,
                            });
                        }
                        Err(RecvTimeoutError::Timeout) if Instant::now() < end => {}
                        Err(RecvTimeoutError::Timeout) => return Err(Missing::Late),
                        Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                            return Err(Missing::Unreadable);
                        }
                    }
                }
            }
        }
    }
}

/// A picture that yebisu cannot decode (HEIC) as a JPEG of the best quality,
/// which says how to turn it. `pixels` and `limit` are the most that it may
/// have and take. The system decodes it only after its size was checked.
///
/// A worker has no run loop that empties its autorelease pool, and UIKit puts
/// the decoded pixels there: hundreds of megabytes that would stay.
pub fn jpeg(bytes: &[u8], pixels: u64, limit: usize) -> Result<Vec<u8>, PhotoFailure> {
    autoreleasepool(|_| decoded(bytes, pixels, limit))
}

fn decoded(bytes: &[u8], pixels: u64, limit: usize) -> Result<Vec<u8>, PhotoFailure> {
    let image =
        UIImage::imageWithData(&NSData::with_bytes(bytes)).ok_or(PhotoFailure::Unsupported)?;
    // SAFETY: plain values of an image that nobody changes.
    let (size, scale) = unsafe { (image.size(), image.scale()) };
    let count = size.width * scale * size.height * scale;
    if !count.is_finite() || count <= 0. {
        return Err(PhotoFailure::Unreadable);
    }
    if count > pixels as f64 {
        return Err(PhotoFailure::TooLarge);
    }
    let data = image
        .jpeg_representation(1.)
        .ok_or(PhotoFailure::Unreadable)?;
    if data.len() > limit {
        return Err(PhotoFailure::TooLarge);
    }
    Ok(data.to_vec())
}
