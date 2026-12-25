//! Copied files on their way to a host. A worker reads them, all or none, and
//! the host stores each under a name that yebisu makes; nothing of a file's
//! own name but a plain extension goes to the host.
use super::{IMAGE_LIMIT, Prepared, pictures};
use crate::shell::compose_sheet::host_files::{HostFile, Put};
use std::{
    fs::{self, File, Metadata},
    io::{ErrorKind, Read},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use yebisu_parity::compose::SendFailure;

/// The most files of one paste, as many as a message takes photos.
pub(crate) const MAX_FILES: usize = 8;
/// What the compose sheet says about a copied file.
pub(crate) const NOTICE: &str = "A message takes text and pictures. Paste files into the terminal";
const CHUNK: usize = 256 * 1024;
/// How long the system can take to bring a file, for example from iCloud.
#[cfg(target_os = "ios")]
const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The copied files of one paste, not read yet.
pub(crate) struct Files {
    count: usize,
    /// The files, or which one refuses them all before any was opened.
    sources: Result<Vec<Source>, (usize, Refused)>,
}

pub(crate) enum Source {
    #[cfg(any(not(target_os = "ios"), test))]
    Path(std::path::PathBuf),
    /// A file that is still to come, in tests: it keeps whether its worker
    /// knew that nobody waits any more. On the iPad a worker that does not
    /// know waits on, and refuses every other paste until then.
    #[cfg(test)]
    Coming(Arc<AtomicBool>),
    #[cfg(target_os = "ios")]
    Copied(yebisu_native::copied::Copied),
}

/// Why a file is not pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    #[error("at most {MAX_FILES} files at once")]
    TooMany,
    #[error("a folder cannot be pasted")]
    Folder,
    #[error("a link to another file cannot be pasted")]
    Link,
    #[error("it is not a regular file")]
    Special,
    #[error("the file is gone; copy it again")]
    Gone,
    #[error("the file is still in iCloud; open it in Files first")]
    Cloud,
    #[error("the file cannot be read")]
    Unreadable,
    #[error("the file is empty")]
    Empty,
    #[error("the file is over {} MiB", .0 / 1024 / 1024)]
    TooLarge(usize),
    #[error("the file changed while it was read")]
    Changed,
    #[error("target changed")]
    Stopped,
}

/// What an item of the iPad's clipboard is, by its type identifiers alone.
#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It says where the file is, with the address at `place` of the `of`
    /// addresses of the clipboard. Those of web pages count too: iPadOS gives
    /// all of them in one list, without the numbers of their items.
    Address {
        place: usize,
        of: usize,
    },
    /// The file as this type.
    Data(String),
    Folder,
}

/// The items that are copied files, with their numbers.
///
/// The Files app marks its items. An item without the mark is a file only when
/// the clipboard has no form that a paste understands: a PDF from Mail.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn file_items(items: &[Vec<String>]) -> Vec<(usize, Kind)> {
    const ADDRESS: &str = "public.file-url";
    const FOLDERS: [&str; 3] = ["public.folder", "public.directory", "public.volume"];
    const FILES_APP: &str = "com.apple.DocumentManager.";
    /// Text, links and system objects that are no file.
    const NO_FILE: [&str; 10] = [
        "public.text",
        "public.plain-text",
        "public.utf",
        "public.url",
        "public.html",
        "public.rtf",
        "com.apple.flat-rtfd",
        "com.apple.rtfd",
        "com.apple.webarchive",
        "com.apple.uikit.",
    ];
    let mark = |name: &str| name == ADDRESS || name.starts_with(FILES_APP);
    let content = |types: &[String]| {
        types
            .iter()
            .find(|name| !mark(name))
            .map(|name| Kind::Data(name.clone()))
    };
    let addressed = |types: &[String]| {
        types
            .iter()
            .any(|name| name == ADDRESS || name == "public.url")
    };
    let addresses = |items: &[Vec<String>]| items.iter().filter(|item| addressed(item)).count();
    let marked: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, types)| types.iter().any(|name| mark(name)))
        .map(|(index, types)| {
            let has = |wanted: &str| types.iter().any(|name| name == wanted);
            let kind = if FOLDERS.into_iter().any(has) {
                Kind::Folder
            } else if has(ADDRESS) {
                Kind::Address {
                    place: addresses(&items[..index]),
                    of: addresses(items),
                }
            } else {
                // The mark alone has nothing to read; loading it says so.
                content(types).unwrap_or_else(|| Kind::Data(FILES_APP.to_owned()))
            };
            (index, kind)
        })
        .collect();
    let understood = |name: &String| {
        name == crate::handoff_clipboard::TEXT
            || crate::handoff_clipboard::IMAGES.contains(&name.as_str())
            || NO_FILE.iter().any(|known| name.starts_with(known))
    };
    if !marked.is_empty() || items.iter().flatten().any(understood) {
        return marked;
    }
    items
        .iter()
        .enumerate()
        .filter_map(|(index, types)| Some((index, content(types)?)))
        .collect()
}

/// Which of these files refuses them all, by what is known without opening one.
/// Nothing of them is copied or downloaded then.
#[cfg(any(target_os = "ios", test))]
fn refusal(items: &[(usize, Kind)]) -> Option<(usize, Refused)> {
    if items.len() > MAX_FILES {
        return Some((0, Refused::TooMany));
    }
    let folder = items.iter().position(|(_, kind)| *kind == Kind::Folder)?;
    Some((folder, Refused::Folder))
}

/// Whether the clipboard has copied files. It reads types only, so iPadOS
/// asks nothing and no file is opened.
#[cfg(target_os = "ios")]
pub(crate) fn held(_: &gpui::App) -> bool {
    !file_items(&yebisu_native::copied::types().1).is_empty()
}

/// The copied files for a paste of the person. On iPadOS they start to come
/// here; a worker waits for them.
#[cfg(target_os = "ios")]
pub(crate) fn copied(_: &gpui::App) -> Option<Files> {
    use yebisu_native::copied::{Wanted, begin, types};
    let (change, types) = types();
    let items = file_items(&types);
    if items.is_empty() {
        return None;
    }
    let sources = if let Some(refused) = refusal(&items) {
        Err(refused)
    } else {
        let wanted: Vec<_> = items
            .iter()
            .filter_map(|(index, kind)| match kind {
                Kind::Data(name) => Some(Wanted::Data(*index, name)),
                Kind::Address { place, of } => Some(Wanted::Address {
                    place: *place,
                    of: *of,
                }),
                // `refusal` ended those.
                Kind::Folder => None,
            })
            .collect();
        let started = begin(change, &wanted);
        Ok(started.into_iter().map(Source::Copied).collect())
    };
    Some(Files {
        count: items.len(),
        sources,
    })
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn held(cx: &gpui::App) -> bool {
    copied(cx).is_some()
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn copied(cx: &gpui::App) -> Option<Files> {
    let paths: Vec<_> = cx
        .read_from_clipboard()?
        .entries
        .into_iter()
        .filter_map(|entry| match entry {
            gpui::ClipboardEntry::ExternalPaths(paths) => Some(paths.0),
            _ => None,
        })
        .flatten()
        .map(Source::Path)
        .collect();
    (!paths.is_empty()).then(|| Files::new(paths))
}

/// What a file holds.
#[derive(Debug, PartialEq, Eq)]
enum Content {
    /// A picture, which goes the way of every pasted picture.
    Picture(Vec<u8>),
    Other(Vec<u8>),
}

impl Files {
    #[cfg(any(not(target_os = "ios"), test))]
    fn new(sources: Vec<Source>) -> Self {
        Self {
            count: sources.len(),
            sources: Ok(sources),
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Reads every file, or none: the first that cannot be pasted ends it. A
    /// picture alone is what it was as a copied image, `limit` and all.
    pub(super) fn prepare(self, limit: usize, stop: &dyn Fn() -> bool) -> crate::Result<Prepared> {
        let count = self.count();
        let which = |index: usize| {
            if count > 1 {
                format!("file {}: ", index + 1)
            } else {
                String::new()
            }
        };
        let failed = |index: usize, refused: Refused| {
            crate::Error::Ssh(match refused {
                Refused::Stopped => format!("Paste cancelled: {refused}"),
                Refused::TooMany => format!("Paste refused: {refused}"),
                _ => format!("Paste refused: {}{refused}", which(index)),
            })
        };
        if count > MAX_FILES {
            return Err(failed(0, Refused::TooMany));
        }
        let sources = self
            .sources
            .map_err(|(index, refused)| failed(index, refused))?;
        let most = limit.min(pictures::FILE_LIMIT);
        let mut files = Vec::with_capacity(count);
        for (index, source) in sources.into_iter().enumerate() {
            let (content, extension) = source
                .read(most, stop)
                .map_err(|refused| failed(index, refused))?;
            let (bytes, extension) = match content {
                Content::Other(bytes) => (bytes, extension),
                Content::Picture(bytes) => {
                    let most = if count == 1 { limit } else { most };
                    let png = pictures::png(bytes, most).map_err(|reason| {
                        crate::Error::Ssh(format!("Paste refused: {}{reason}", which(index)))
                    })?;
                    if count == 1 {
                        return Ok(Prepared::Image(png));
                    }
                    (png, Some("png".to_owned()))
                }
            };
            files.push((name(index, extension.as_deref()), Arc::new(bytes)));
        }
        Ok(Prepared::Files(files))
    }
}

impl Source {
    fn read(
        self,
        most: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<(Content, Option<String>), Refused> {
        match self {
            #[cfg(any(not(target_os = "ios"), test))]
            Self::Path(path) => Ok((read_path(&path, most, stop)?, extension(&path))),
            #[cfg(test)]
            Self::Coming(stopped) => {
                stopped.store(stop(), Ordering::Release);
                Err(Refused::Cloud)
            }
            #[cfg(target_os = "ios")]
            Self::Copied(file) => {
                use yebisu_native::copied::Missing;
                let file = file.wait(stop, WAIT).map_err(|missing| match missing {
                    Missing::Stopped => Refused::Stopped,
                    Missing::Late => Refused::Cloud,
                    Missing::Unreadable => Refused::Unreadable,
                })?;
                // `file` holds the access until the bytes are here.
                let content = read_path(file.path(), most, stop)?;
                Ok((content, extension(file.path())))
            }
        }
    }
}

/// The name of a file on the host. The person's own name for it can have
/// anything in it, and Herdr 1 gets this one as a word of a command.
fn name(index: usize, extension: Option<&str>) -> String {
    match extension {
        Some(extension) => format!("file-{}.{extension}", index + 1),
        None => format!("file-{}", index + 1),
    }
}

/// The extension when it is a few plain letters and digits, in small letters.
fn extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    let plain = (1..=10).contains(&extension.len())
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric());
    plain.then(|| extension.to_ascii_lowercase())
}

/// Whether a file that begins with `head` is a picture that a paste re-encodes.
/// The raw files of cameras are TIFF inside, and stay as they are.
fn is_picture(head: &[u8], extension: Option<&str>) -> bool {
    use image::ImageFormat::{Gif, Jpeg, Png, Tiff, WebP};
    match image::guess_format(head) {
        Ok(Png | Jpeg | Gif | WebP) => true,
        Ok(Tiff) => extension.is_none_or(|name| matches!(name, "tif" | "tiff")),
        _ => pictures::is_heic(head),
    }
}

fn read_path(path: &Path, most: usize, stop: &dyn Fn() -> bool) -> Result<Content, Refused> {
    if stop() {
        return Err(Refused::Stopped);
    }
    // Before it is opened: opening a FIFO waits, and a link leads elsewhere.
    let seen = fs::symlink_metadata(path).map_err(|error| lost(path, &error))?;
    let kind = seen.file_type();
    if kind.is_symlink() {
        return Err(Refused::Link);
    } else if kind.is_dir() {
        return Err(Refused::Folder);
    } else if !kind.is_file() {
        return Err(Refused::Special);
    } else if in_cloud(&seen) {
        return Err(Refused::Cloud);
    }
    let (mut file, opened) = open(path, &seen)?;
    let size = usize::try_from(opened.len()).unwrap_or(usize::MAX);
    if size == 0 {
        return Err(Refused::Empty);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(32)
        .read_to_end(&mut bytes)
        .map_err(|_| Refused::Unreadable)?;
    let picture = is_picture(&bytes, extension(path).as_deref());
    let most = if picture { IMAGE_LIMIT } else { most };
    if size > most {
        return Err(Refused::TooLarge(most));
    }
    bytes.reserve_exact(size.saturating_sub(bytes.len()));
    loop {
        if stop() {
            return Err(Refused::Stopped);
        }
        let before = bytes.len();
        // Never more than a chunk past the size that was checked.
        (&mut file)
            .take(CHUNK as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| Refused::Unreadable)?;
        if bytes.len() > size {
            return Err(Refused::Changed);
        }
        if bytes.len() == before {
            break;
        }
    }
    if bytes.len() != size {
        return Err(Refused::Changed);
    }
    Ok(if picture {
        Content::Picture(bytes)
    } else {
        Content::Other(bytes)
    })
}

/// Opens the file that was `seen`, not one that took its place since, by a
/// link for example.
fn open(path: &Path, seen: &Metadata) -> Result<(File, Metadata), Refused> {
    let file = File::open(path).map_err(|error| lost(path, &error))?;
    let opened = file.metadata().map_err(|_| Refused::Unreadable)?;
    if !opened.is_file() || !same_file(seen, &opened) {
        return Err(Refused::Changed);
    }
    Ok((file, opened))
}

/// Why there is no file at `path`. iCloud Drive can leave `.name.icloud` in
/// the place of a file that is not on the iPad.
fn lost(path: &Path, error: &std::io::Error) -> Refused {
    if error.kind() != ErrorKind::NotFound {
        return Refused::Unreadable;
    }
    let placeholder = path.file_name().map(|name| {
        let mut hidden = std::ffi::OsString::from(".");
        hidden.push(name);
        hidden.push(".icloud");
        path.with_file_name(hidden)
    });
    if placeholder.is_some_and(|file| fs::symlink_metadata(file).is_ok()) {
        Refused::Cloud
    } else {
        Refused::Gone
    }
}

/// Whether the file has a size but no content here: reading it would wait for
/// a download.
#[cfg(target_os = "ios")]
fn in_cloud(file: &Metadata) -> bool {
    use std::os::ios::fs::MetadataExt as _;
    /// `SF_DATALESS` of sys/stat.h.
    const DATALESS: u32 = 0x4000_0000;
    file.st_flags() & DATALESS != 0
}
#[cfg(not(target_os = "ios"))]
fn in_cloud(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn same_file(one: &Metadata, other: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}
#[cfg(not(unix))]
fn same_file(one: &Metadata, other: &Metadata) -> bool {
    one.len() == other.len()
}

/// How a file gets to a Herdr 1 host: over SSH, as a message's photos do.
pub(crate) struct Route {
    pub put: Option<Put>,
    pub host: String,
}

impl Prepared {
    /// Herdr 1's own bridge takes pictures only. Files go to the host first,
    /// and the paste is the text of their paths. `stop` ends an upload, and
    /// `late` says that the paste has waited too long to be sent.
    pub fn on_host(
        self,
        route: &Route,
        stop: &AtomicBool,
        late: &dyn Fn() -> bool,
    ) -> crate::Result<Self> {
        let Self::Files(files) = self else {
            return Ok(self);
        };
        let failed = |text: &str| crate::Error::Ssh(text.to_owned());
        let put = route
            .put
            .as_ref()
            .ok_or_else(|| failed("Paste failed: this host takes no files"))?;
        let mut paths = Vec::with_capacity(files.len());
        for (name, bytes) in &files {
            if stop.load(Ordering::Acquire) {
                return Err(failed("Paste cancelled: target changed"));
            }
            if late() {
                return Err(failed("Paste failed: the upload took too long"));
            }
            let file = HostFile {
                host: &route.host,
                name,
                bytes,
            };
            paths.push(put(file, stop).map_err(|failure| {
                failed(match failure {
                    SendFailure::Cancelled => "Paste cancelled: target changed",
                    SendFailure::TimedOut => "Paste failed: the upload took too long",
                    SendFailure::BadAnswer => "Paste failed: unexpected host answer",
                    _ => "Paste failed: the host took no file over SSH",
                })
            })?);
        }
        crate::core::paste_path::join(&paths)
            .map(Self::Text)
            .map_err(crate::Error::Ssh)
    }
}

#[cfg(test)]
#[path = "handoff_files_tests.rs"]
pub(crate) mod tests;
