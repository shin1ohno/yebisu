//! Files on the clipboard, as the Files app's Copy leaves it, for a Herdr 2
//! paste (`core_file_paste.rs`). Text or a picture that
//! `handoff_clipboard` reads goes before it. Whether there is a file is read
//! from the types alone; the bytes are read on a worker, all of them before
//! the first is sent.
use crate::{Error, Result};

/// The bytes of one file, and what it is called.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// Whether the paste still goes somewhere: if not, nothing else is read.
pub(crate) type Pending<'a> = &'a dyn Fn() -> bool;

/// Reads the files, in the clipboard's order; blocks, so only on a worker.
pub(crate) type Read = Box<dyn FnOnce(Pending<'_>) -> Result<Vec<File>> + Send>;

pub(crate) const CANCELLED: &str = "Paste cancelled: the terminal changed";

/// An error once the paste is cancelled.
fn wanted(pending: Pending<'_>) -> Result<()> {
    if pending() {
        Ok(())
    } else {
        Err(Error::Ssh(CANCELLED.into()))
    }
}

/// Files sent with one paste.
const MOST: usize = 10;

/// The longest name sent to a host, in bytes.
const NAME_LIMIT: usize = 120;
/// The name of a file whose own cannot be read.
const UNNAMED: &str = "pasted-file";

/// `name` as it goes to a host: its last component without control, joining,
/// line or direction characters, short enough for every file system. It comes from
/// another app.
pub(crate) fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let shown: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .collect();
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

fn refused(why: &str) -> Error {
    Error::Ssh(format!("Paste refused: {why}"))
}

fn admit_count(count: usize) -> Result<()> {
    if count > MOST {
        return Err(refused(&format!("{count} files; {MOST} at most")));
    }
    Ok(())
}

/// Refused before, or right after, the bytes are in memory.
fn admit(name: &str, len: u64) -> Result<()> {
    if len > crate::handoff::CORE_IMAGE_LIMIT as u64 {
        return Err(refused(&format!("{name} is too large; 2 MiB at most")));
    }
    Ok(())
}

/// iPadOS made up a type for its extension, so its bytes cannot be asked for.
#[cfg(any(target_os = "ios", test))]
fn unknown_type(name: &str) -> Error {
    refused(&format!("iPadOS does not offer the contents of {name}"))
}

/// The Files app offers a file that is only in iCloud too, and a folder.
fn not_there(name: &str) -> Error {
    refused(&format!("{name} is not downloaded, or is no file"))
}

#[cfg(target_os = "ios")]
pub(crate) fn copied(_: &gpui::App) -> Option<Read> {
    let items = types()?;
    let kinds = file_types(&items)?;
    // Files on iCloud Drive may be fetched only now.
    Some(Box::new(move |pending| {
        admit_count(kinds.len())?;
        kinds
            .into_iter()
            .map(|(index, kind)| {
                wanted(pending)?;
                let name = data(FILE_URL, index)
                    .and_then(|url| String::from_utf8(url.to_vec()).ok())
                    .and_then(|url| url_name(&url))
                    .map_or_else(
                        || unnamed(kind.as_deref().unwrap_or_default()),
                        |name| clean_name(&name),
                    );
                let kind = kind.ok_or_else(|| unknown_type(&name))?;
                let bytes = data(&kind, index);
                // Something copied while these were fetched is not theirs.
                if types().as_ref() != Some(&items) {
                    return Err(refused("the clipboard changed"));
                }
                let bytes = bytes.ok_or_else(|| not_there(&name))?;
                admit(&name, bytes.len() as u64)?;
                Ok(File {
                    name,
                    bytes: bytes.to_vec(),
                })
            })
            .collect()
    }))
}

/// The types of each item on the clipboard.
#[cfg(target_os = "ios")]
fn types() -> Option<Vec<Vec<String>>> {
    let types = objc2_ui_kit::UIPasteboard::generalPasteboard().pasteboardTypesForItemSet(None)?;
    let kinds = |item: objc2::rc::Retained<_>| -> Vec<String> {
        let item: &objc2_foundation::NSArray<objc2_foundation::NSString> = &item;
        item.iter().map(|kind| kind.to_string()).collect()
    };
    Some(types.iter().map(kinds).collect())
}

/// What the clipboard's item `index` holds as `kind`.
#[cfg(target_os = "ios")]
fn data(kind: &str, index: usize) -> Option<objc2::rc::Retained<objc2_foundation::NSData>> {
    use objc2_foundation::{NSIndexSet, NSString};
    let item = NSIndexSet::indexSetWithIndex(index);
    objc2_ui_kit::UIPasteboard::generalPasteboard()
        .dataForPasteboardType_inItemSet(&NSString::from_str(kind), Some(&item))?
        .iter()
        .next()
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn copied(cx: &gpui::App) -> Option<Read> {
    let item = cx.read_from_clipboard()?;
    let mut paths = Vec::new();
    for entry in item.entries {
        match entry {
            gpui::ClipboardEntry::ExternalPaths(more) => paths.extend_from_slice(more.paths()),
            _ => return None,
        }
    }
    (!paths.is_empty()).then(|| -> Read {
        Box::new(move |pending| {
            admit_count(paths.len())?;
            let read = |path: &std::path::PathBuf| {
                wanted(pending)?;
                read_path(path)
            };
            paths.iter().map(read).collect()
        })
    })
}

#[cfg(not(target_os = "ios"))]
fn read_path(path: &std::path::Path) -> Result<File> {
    use std::io::Read as _;
    let name = clean_name(&path.to_string_lossy());
    let unread = |_: std::io::Error| not_there(&name);
    let file = std::fs::File::open(path).map_err(unread)?;
    let about = file.metadata().map_err(unread)?;
    if !about.is_file() {
        return Err(not_there(&name));
    }
    admit(&name, about.len())?;
    let mut bytes = Vec::new();
    file.take(crate::handoff::CORE_IMAGE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unread)?;
    admit(&name, bytes.len() as u64)?;
    Ok(File { name, bytes })
}

#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
const FILE_URL: &str = "public.file-url";

/// What `handoff_clipboard` reads.
#[cfg(any(target_os = "ios", test))]
const READ_THERE: [&str; 5] = [
    "public.utf8-plain-text",
    "public.png",
    "public.jpeg",
    "com.compuserve.gif",
    "org.webmproject.webp",
];

/// The items that are files, and the type that holds the bytes of each: its
/// first that is no address of something else. A file without such a type
/// stays in the list, so that it is refused and not left out in silence.
/// `None` without a file, and with text or a picture on the clipboard.
#[cfg(any(target_os = "ios", test))]
fn file_types(items: &[Vec<String>]) -> Option<Vec<(usize, Option<String>)>> {
    let mut types = items.iter().flatten();
    if types.any(|kind| READ_THERE.contains(&kind.as_str())) {
        return None;
    }
    let found: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let mut kinds = item.iter();
            let kind = kinds.find(|kind| kind.contains('.') && !is_address(kind));
            let made_up = |kind: &String| kind == FILE_URL || kind.starts_with("dyn.");
            (kind.is_some() || item.iter().any(made_up)).then(|| (index, kind.cloned()))
        })
        .collect();
    // A made-up type alone may be anything another app copied.
    let mut files = found.iter();
    files
        .any(|(index, kind)| kind.is_some() || items[*index].iter().any(|kind| kind == FILE_URL))
        .then_some(found)
}

/// A link, an app's own object, or a type made up for a file extension that
/// iPadOS does not know, whose data is not asked for by name.
#[cfg(any(target_os = "ios", test))]
fn is_address(kind: &str) -> bool {
    [FILE_URL, "public.url", "public.url-name"].contains(&kind)
        || ["com.apple.", "dyn."]
            .iter()
            .any(|prefix| kind.starts_with(prefix))
}

/// The last component of a `file://` address, decoded.
#[cfg(any(target_os = "ios", test))]
fn url_name(url: &str) -> Option<String> {
    let path = url.trim_end_matches('\0').strip_prefix("file://")?;
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    let mut bytes = Vec::with_capacity(last.len());
    let mut rest = last.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = |byte: &u8| char::from(*byte).to_digit(16);
        rest = match (first, tail) {
            (b'%', [high, low, after @ ..]) => {
                let value = hex(high)? * 16 + hex(low)?;
                bytes.push(u8::try_from(value).ok()?);
                after
            }
            (b'%', _) => return None,
            _ => {
                bytes.push(*first);
                tail
            }
        };
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|name| !name.is_empty())
}

/// A name for a file whose own is not on the clipboard, by its type.
#[cfg(any(target_os = "ios", test))]
fn unnamed(kind: &str) -> String {
    let extension = match kind {
        "public.plain-text" | "public.text" => "txt",
        "public.comma-separated-values-text" => "csv",
        "net.daringfireball.markdown" => "md",
        kind => kind
            .rsplit('.')
            .next()
            .filter(|last| last.len() <= 5 && last.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_default(),
    };
    if extension.is_empty() {
        UNNAMED.to_owned()
    } else {
        format!("{UNNAMED}.{extension}")
    }
}

#[cfg(test)]
#[path = "clipboard_file_tests.rs"]
mod tests;
