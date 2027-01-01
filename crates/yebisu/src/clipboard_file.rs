//! Files on the clipboard, as the Files app's Copy leaves them: which items
//! are files, and their bytes. What is there is decided from the types alone,
//! on the main thread. A worker reads the files, all or none, and looks at the
//! size of each before its bytes are in memory. `core_file_paste.rs` takes
//! them to the host.
use crate::{
    Error, Result,
    handoff::{IMAGE_LIMIT, pictures},
};
use std::{
    fs::{self, Metadata},
    io::{ErrorKind, Read as _},
    path::Path,
};

/// Files of one paste.
const MOST: usize = 10;
/// The longest name sent to a host, in bytes.
const NAME_LIMIT: usize = 120;
/// The name of a file whose own cannot be read.
const UNNAMED: &str = "pasted-file";
/// The most characters of a name in a notice, which has room for one line.
const SHOWN_NAME: usize = 40;
/// Stands for the name in a refusal, when the clipboard gives none.
const NO_NAME: &str = "one of the copied items";
const CHUNK: usize = 256 * 1024;
/// How long the system can take to bring a file, for example from iCloud.
#[cfg(target_os = "ios")]
const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) const CANCELLED: &str = "Paste cancelled: the terminal changed";

/// The bytes of one file, and what it is called.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// What the files of one paste are.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Content {
    /// One picture alone, as PNG: it goes the way of every pasted picture.
    Picture(Vec<u8>),
    /// In the clipboard's order.
    Files(Vec<File>),
}

/// The most bytes that a host takes.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// For one picture alone, which is made smaller until it fits.
    pub(crate) picture: usize,
    /// For each file.
    pub(crate) file: usize,
}

/// Whether the paste still goes somewhere: if not, nothing else is read.
pub(crate) type Pending<'a> = &'a dyn Fn() -> bool;

/// The copied files of one paste, not read yet, or why there will be none.
pub(crate) struct Files(Result<Vec<Source>>);

pub(crate) enum Source {
    #[cfg(any(not(target_os = "ios"), test))]
    Path(std::path::PathBuf),
    /// One that never comes: why, and whether its worker knew by then that
    /// nobody waits any more.
    #[cfg(test)]
    Missing(Refused, std::sync::Arc<std::sync::atomic::AtomicBool>),
    #[cfg(target_os = "ios")]
    Copied(yebisu_native::copied::Copied),
}

/// Why a file is not pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    #[error("is a folder")]
    Folder,
    #[error("is a link to another file")]
    Link,
    #[error("is not a regular file")]
    Special,
    #[error("is not downloaded, or is no file")]
    Gone,
    #[error("is still in iCloud; open it in Files first")]
    Cloud,
    #[error("cannot be read")]
    Unreadable,
    #[error("is empty")]
    Empty,
    #[error("is too large; {} MiB at most", .0 / 1024 / 1024)]
    TooLarge(usize),
    #[error("changed while it was read")]
    Changed,
    /// iPadOS made up a type for the extension of the file.
    #[cfg(any(target_os = "ios", test))]
    #[error("has a type that iPadOS does not know")]
    Unknown,
    /// Something else was copied before the files were asked for.
    #[cfg(any(target_os = "ios", test))]
    #[error("is not on the clipboard any more")]
    Replaced,
    #[error("is not wanted any more")]
    Stopped,
}

impl Refused {
    /// What the person reads about the file `name`.
    fn about(self, name: &str) -> Error {
        let name = shown_name(name);
        match self {
            Self::Stopped => Error::Ssh(CANCELLED.into()),
            #[cfg(any(target_os = "ios", test))]
            Self::Replaced => refused("the clipboard changed"),
            #[cfg(any(target_os = "ios", test))]
            Self::Unknown => refused(&format!("iPadOS does not offer the contents of {name}")),
            _ => refused(&format!("{name} {self}")),
        }
    }
}

fn refused(why: &str) -> Error {
    Error::Ssh(format!("Paste refused: {why}"))
}

/// `name` for a notice.
pub(crate) fn shown_name(name: &str) -> String {
    short(name, SHOWN_NAME)
}

/// At most `most` characters of `text`: a long one loses its middle, so that
/// a name keeps its start and its extension.
pub(crate) fn short(text: &str, most: usize) -> String {
    let count = text.chars().count();
    if count <= most {
        return text.to_owned();
    }
    let end = most / 2;
    let start = most.saturating_sub(end + 1);
    let mut chars = text.chars();
    let mut shown: String = chars.by_ref().take(start).collect();
    shown.push('…');
    shown.extend(chars.skip(count - start - end));
    shown
}

fn admit_count(count: usize) -> Result<()> {
    if count > MOST {
        return Err(refused(&format!("{count} files; {MOST} at most")));
    }
    Ok(())
}

/// Whether `c` draws nothing, turns the text around it or ends a line.
fn hides(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

/// `name` as it goes to a host: its last component without a character that
/// `hides`, short enough for every file system. It comes from another app.
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let shown: String = last.chars().filter(|c| !hides(*c)).collect();
    let shown = shown.trim();
    if shown.trim_matches('.').is_empty() {
        return UNNAMED.to_owned();
    }
    // A long name keeps its extension.
    let (stem, extension) = match shown.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= 16 => {
            (stem, format!(".{extension}"))
        }
        _ => (shown, String::new()),
    };
    let mut end = stem.len().min(NAME_LIMIT - extension.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", &stem[..end])
}

/// The name of a file that came as `path`: its `own`, which can lack the
/// extension that the system gave to its copy. Digits after the last point
/// are of a version or a date, unless the copy ends in them too.
fn full_name(own: Option<&str>, path: &Path) -> String {
    let name = clean_name(own.unwrap_or(UNNAMED));
    let digits = |text: &String| text.bytes().all(|byte| byte.is_ascii_digit());
    let own = extension(Path::new(&name));
    match extension(path) {
        Some(copy) if own.as_ref().is_none_or(|own| digits(own) && *own != copy) => {
            clean_name(&format!("{name}.{copy}"))
        }
        _ => name,
    }
}

/// The extension when it is a few plain letters and digits, in small letters.
pub(crate) fn extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    let plain = (1..=10).contains(&extension.len())
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric());
    plain.then(|| extension.to_ascii_lowercase())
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
    /// A file without a type that its bytes can be asked for by.
    Unknown,
}

#[cfg(any(target_os = "ios", test))]
const FILE_URL: &str = "public.file-url";
/// How the types begin that the Files app marks its items with.
#[cfg(any(target_os = "ios", test))]
const FILES_APP: &str = "com.apple.DocumentManager.";

#[cfg(any(target_os = "ios", test))]
fn is_mark(kind: &str) -> bool {
    kind == FILE_URL || kind.starts_with(FILES_APP)
}

/// An address, a type made up for an extension that iPadOS does not know, or
/// what a clipboard manager says of an item: none has the contents of a file.
#[cfg(any(target_os = "ios", test))]
fn is_bare(kind: &str) -> bool {
    const BARE: [&str; 3] = ["public.url", "dyn.", "org.nspasteboard."];
    is_mark(kind) || BARE.iter().any(|bare| kind.starts_with(bare))
}

/// The type that has the bytes of a file, a public one before Apple's own.
#[cfg(any(target_os = "ios", test))]
fn content(types: &[String]) -> Option<&String> {
    let known = || types.iter().filter(|kind| !is_bare(kind));
    known()
        .find(|kind| !kind.starts_with("com.apple."))
        .or_else(|| known().next())
}

/// Whether an item is a copied picture, though it may have an address or
/// another sign of a file too: a photo or a screenshot stays the picture paste
/// it always was. An app writes the truest form first, so a PDF with a small
/// picture of its page, or a file with its name and icon, is none. Photos and
/// UIKit sign their pictures; the Files app's mark says that it is a file.
#[cfg(any(target_os = "ios", test))]
fn is_picture_copy(types: &[String]) -> bool {
    const SIGNED: [&str; 3] = [
        "com.apple.mobileslideshow",
        "com.apple.photos",
        "com.apple.uikit.image",
    ];
    /// They say nothing about what the item is.
    const VAGUE: [&str; 4] = [
        "public.item",
        "public.content",
        "public.data",
        "public.image",
    ];
    let is_picture = |kind: &String| crate::handoff_clipboard::IMAGES.contains(&kind.as_str());
    let signed = |kind: &String| SIGNED.iter().any(|sign| kind.starts_with(sign));
    if types.iter().any(signed) {
        return types.iter().any(is_picture);
    }
    let mut telling = types.iter().filter(|kind| {
        !is_bare(kind) && !kind.starts_with("com.apple.") && !VAGUE.contains(&kind.as_str())
    });
    !types.iter().any(|kind| kind.starts_with(FILES_APP)) && telling.next().is_some_and(is_picture)
}

/// The items that are copied files, with their numbers.
///
/// An item with the mark of a file is one, whatever other forms it has. One
/// without is a file only when no such item is text, a web address or a
/// picture, which a paste takes as before: a PDF from Mail.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn file_items(items: &[Vec<String>]) -> Vec<(usize, Kind)> {
    const FOLDERS: [&str; 3] = ["public.folder", "public.directory", "public.volume"];
    /// Text, links, system objects and secrets that are no file.
    const NO_FILE: [&str; 11] = [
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
        "org.nspasteboard.ConcealedType",
    ];
    let marked = |types: &[String]| types.iter().any(|kind| is_mark(kind));
    // Among files a picture is a file, so that none is left out.
    let files = items
        .iter()
        .any(|types| marked(types) && !is_picture_copy(types));
    let is_file = |types: &[String]| files && marked(types);
    let understood = |kind: &String| {
        kind == crate::handoff_clipboard::TEXT
            || crate::handoff_clipboard::IMAGES.contains(&kind.as_str())
            || NO_FILE.iter().any(|known| kind.starts_with(known))
    };
    let others = !items
        .iter()
        .filter(|types| !is_file(types))
        .flatten()
        .any(understood);
    let made_up = |types: &[String]| types.iter().any(|kind| kind.starts_with("dyn."));
    // A made-up type alone may be anything that another app copied.
    let others = others
        && items
            .iter()
            .any(|types| is_file(types) || content(types).is_some());
    let addressed = |types: &&Vec<String>| {
        let mut types = types.iter();
        types.any(|kind| kind == FILE_URL || kind == "public.url")
    };
    let addresses = |items: &[Vec<String>]| items.iter().filter(addressed).count();
    let kind = |index: usize, types: &[String]| {
        let has = |wanted: &str| types.iter().any(|kind| kind == wanted);
        if FOLDERS.into_iter().any(has) {
            Kind::Folder
        } else if has(FILE_URL) {
            Kind::Address {
                place: addresses(&items[..index]),
                of: addresses(items),
            }
        } else {
            content(types).map_or(Kind::Unknown, |kind| Kind::Data(kind.clone()))
        }
    };
    items
        .iter()
        .enumerate()
        .filter(|(_, types)| {
            is_file(types) || others && (content(types).is_some() || made_up(types))
        })
        .map(|(index, types)| (index, kind(index, types)))
        .collect()
}

/// The files among items with these `types`. Those that cannot be pasted
/// refuse them all here, before `begin` has one copied or downloaded.
#[cfg(any(target_os = "ios", test))]
fn choose(
    types: &[Vec<String>],
    name: impl Fn(usize) -> Option<String>,
    begin: impl FnOnce(&[(usize, Kind)]) -> Vec<Source>,
) -> Option<Files> {
    let items = file_items(types);
    if items.is_empty() {
        return None;
    }
    let bad = items.iter().find_map(|(index, kind)| {
        let refused = match kind {
            Kind::Folder => Refused::Folder,
            Kind::Unknown => Refused::Unknown,
            _ => return None,
        };
        let name = name(*index).map(|name| clean_name(&name));
        Some(refused.about(name.as_deref().unwrap_or(NO_NAME)))
    });
    let checked = admit_count(items.len()).and_then(|()| bad.map_or(Ok(()), Err));
    Some(Files(checked.map(|()| begin(&items))))
}

/// Whether the clipboard has copied files. It reads types only, so iPadOS
/// asks nothing and no file is opened.
pub(crate) fn held(cx: &gpui::App) -> bool {
    #[cfg(test)]
    if let Some(types) = crate::handoff_clipboard::board::types() {
        return !file_items(&types).is_empty();
    }
    held_there(cx)
}

/// The copied files for a paste of the person. On iPadOS they start to come
/// here; a worker waits for them.
pub(crate) fn copied(cx: &gpui::App) -> Option<Files> {
    #[cfg(test)]
    if let Some(types) = crate::handoff_clipboard::board::types() {
        use crate::handoff_clipboard::board::{name, source};
        return choose(&types, name, |items| {
            items.iter().map(|(index, _)| source(*index)).collect()
        });
    }
    copied_there(cx)
}

#[cfg(target_os = "ios")]
fn held_there(_: &gpui::App) -> bool {
    !file_items(&yebisu_native::copied::types().1).is_empty()
}

#[cfg(target_os = "ios")]
fn copied_there(_: &gpui::App) -> Option<Files> {
    use yebisu_native::copied::{Wanted, begin, name, types};
    let (change, types) = types();
    choose(&types, name, |items| {
        let wanted: Vec<_> = items
            .iter()
            .filter_map(|(index, kind)| match kind {
                Kind::Data(kind) => Some(Wanted::Data(*index, kind)),
                Kind::Address { place, of } => Some(Wanted::Address {
                    place: *place,
                    of: *of,
                }),
                // `choose` refused those.
                Kind::Folder | Kind::Unknown => None,
            })
            .collect();
        let started = begin(change, &wanted);
        started.into_iter().map(Source::Copied).collect()
    })
}

#[cfg(not(target_os = "ios"))]
fn held_there(cx: &gpui::App) -> bool {
    copied_there(cx).is_some()
}

#[cfg(not(target_os = "ios"))]
fn copied_there(cx: &gpui::App) -> Option<Files> {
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
    (!paths.is_empty()).then(|| Files(admit_count(paths.len()).map(|()| paths)))
}

impl Files {
    #[cfg(test)]
    pub(crate) fn of(sources: Vec<Source>) -> Self {
        Self(Ok(sources))
    }

    /// Reads every file, or none: the first that cannot be pasted ends it.
    /// Blocks, so only on a worker.
    pub(crate) fn read(self, limits: Limits, pending: Pending<'_>) -> Result<Content> {
        let sources = self.0?;
        let alone = sources.len() == 1;
        let mut files = Vec::with_capacity(sources.len());
        for source in sources {
            let own = source.name();
            let shown = own.as_deref().map(clean_name);
            let shown = shown.as_deref().unwrap_or(NO_NAME);
            let read = source.read(own.as_deref(), limits.file, pending);
            let (mut file, form) = read.map_err(|refused| refused.about(shown))?;
            let most = if alone { limits.picture } else { limits.file };
            // A picture that hosts know stays exact among other files, unless
            // it is too large for one.
            let as_png = match form {
                Form::Known => alone || file.bytes.len() > most,
                Form::Converted => true,
                Form::Other => false,
            };
            if as_png {
                file.bytes = pictures::png(file.bytes, most)
                    .map_err(|reason| refused(&format!("{}: {reason}", shown_name(&file.name))))?;
                if alone {
                    return Ok(Content::Picture(file.bytes));
                }
                let name = Path::new(&file.name).with_extension("png");
                file.name = clean_name(&name.to_string_lossy());
            }
            files.push(file);
        }
        Ok(Content::Files(files))
    }
}

impl Source {
    /// What the file is called where it was copied.
    fn name(&self) -> Option<String> {
        match self {
            #[cfg(any(not(target_os = "ios"), test))]
            Self::Path(path) => path.file_name().map(|n| n.to_string_lossy().into_owned()),
            #[cfg(test)]
            Self::Missing(..) => Some("late.pdf".into()),
            #[cfg(target_os = "ios")]
            Self::Copied(file) => file.name().map(str::to_owned),
        }
    }

    fn read(
        self,
        own: Option<&str>,
        most: usize,
        pending: Pending<'_>,
    ) -> std::result::Result<(File, Form), Refused> {
        let file = |path: &Path| {
            let (bytes, form) = read_path(path, most, pending)?;
            let name = full_name(own, path);
            Ok((File { name, bytes }, form))
        };
        match self {
            #[cfg(any(not(target_os = "ios"), test))]
            Self::Path(path) => file(&path),
            #[cfg(test)]
            Self::Missing(why, stopped) => {
                stopped.store(!pending(), std::sync::atomic::Ordering::Release);
                Err(why)
            }
            #[cfg(target_os = "ios")]
            Self::Copied(copied) => {
                use yebisu_native::copied::Missing;
                let ready = copied
                    .wait(pending, WAIT)
                    .map_err(|missing| match missing {
                        Missing::Stopped => Refused::Stopped,
                        Missing::Late => Refused::Cloud,
                        Missing::Replaced => Refused::Replaced,
                        Missing::Unreadable => Refused::Unreadable,
                    })?;
                // `ready` holds the access until the bytes are here.
                file(ready.path())
            }
        }
    }
}

/// What kind of file the bytes are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// A picture that programs on a host read.
    Known,
    /// TIFF or HEIC, which few of them read.
    Converted,
    Other,
}

impl Form {
    /// By how a file begins. The raw files of cameras are TIFF inside, and
    /// stay as they are.
    fn of(head: &[u8], extension: Option<&str>) -> Self {
        use image::ImageFormat::{Gif, Jpeg, Png, Tiff, WebP};
        match image::guess_format(head) {
            Ok(Png | Jpeg | Gif | WebP) => Self::Known,
            Ok(Tiff) if extension.is_none_or(|name| matches!(name, "tif" | "tiff")) => {
                Self::Converted
            }
            _ if pictures::is_heic(head) => Self::Converted,
            _ => Self::Other,
        }
    }
}

fn read_path(
    path: &Path,
    most: usize,
    pending: Pending<'_>,
) -> std::result::Result<(Vec<u8>, Form), Refused> {
    if !pending() {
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
    let form = Form::of(&bytes, extension(path).as_deref());
    let most = if form == Form::Other {
        most
    } else {
        IMAGE_LIMIT
    };
    if size > most {
        return Err(Refused::TooLarge(most));
    }
    bytes.reserve_exact(size.saturating_sub(bytes.len()));
    loop {
        if !pending() {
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
    Ok((bytes, form))
}

/// Opens the file that was `seen`, not one that took its place since, by a
/// link for example.
fn open(path: &Path, seen: &Metadata) -> std::result::Result<(fs::File, Metadata), Refused> {
    let file = fs::File::open(path).map_err(|error| lost(path, &error))?;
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

#[cfg(test)]
#[path = "clipboard_file_tests.rs"]
pub(crate) mod tests;
