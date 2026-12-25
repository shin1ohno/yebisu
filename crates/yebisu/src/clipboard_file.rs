//! A file on the clipboard, as the Files app's Copy leaves it, for a Herdr 2
//! paste (`core_file_paste.rs`). Text or a picture that
//! `handoff_clipboard` reads goes before it. Whether there is a file is read
//! from the types alone; its bytes are read on a worker.
use crate::{Error, Result};

/// The bytes of one file, and what it is called.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// Reads the file; blocks, so only on a worker.
pub(crate) type Read = Box<dyn FnOnce() -> Result<File> + Send>;

/// The longest name sent to a host, in bytes.
const NAME_LIMIT: usize = 120;
/// The name of a file whose own cannot be read.
const UNNAMED: &str = "pasted-file";

/// `name` as it goes to a host: its last component without control, joining
/// or direction characters, short enough for every file system. It comes from
/// another app.
pub(crate) fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let shown: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}' | '\u{feff}')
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

/// Refused before, or right after, the bytes are in memory.
fn admit(name: &str, len: u64) -> Result<()> {
    if len > crate::handoff::CORE_IMAGE_LIMIT as u64 {
        return Err(Error::Ssh(format!(
            "{name} was not sent: a pasted file can have 2 MiB"
        )));
    }
    Ok(())
}

#[cfg(target_os = "ios")]
pub(crate) fn copied(_: &gpui::App) -> Option<Read> {
    use objc2_foundation::NSString;
    use objc2_ui_kit::UIPasteboard;
    let types = UIPasteboard::generalPasteboard().pasteboardTypesForItemSet(None)?;
    let items: Vec<Vec<String>> = types
        .iter()
        .map(|item| item.iter().map(|kind| kind.to_string()).collect())
        .collect();
    let kind = file_type(&items)?.to_owned();
    // Files on iCloud Drive may be fetched only now.
    Some(Box::new(move || {
        let board = UIPasteboard::generalPasteboard();
        let data = |kind: &str| board.dataForPasteboardType(&NSString::from_str(kind));
        let name = data(FILE_URL)
            .and_then(|url| String::from_utf8(url.to_vec()).ok())
            .and_then(|url| url_name(&url))
            .map_or_else(|| unnamed(&kind), |name| clean_name(&name));
        let bytes = data(&kind)
            .ok_or_else(|| Error::Ssh(format!("{name} could not be read from the clipboard")))?;
        admit(&name, bytes.len() as u64)?;
        Ok(File {
            name,
            bytes: bytes.to_vec(),
        })
    }))
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn copied(cx: &gpui::App) -> Option<Read> {
    use std::io::Read as _;
    let item = cx.read_from_clipboard()?;
    let file_only =
        |entry: &gpui::ClipboardEntry| matches!(entry, gpui::ClipboardEntry::ExternalPaths(_));
    if !item.entries.iter().all(file_only) {
        return None;
    }
    let path = item.entries.into_iter().find_map(|entry| match entry {
        gpui::ClipboardEntry::ExternalPaths(paths) => paths.paths().first().cloned(),
        _ => None,
    })?;
    Some(Box::new(move || {
        let name = clean_name(&path.to_string_lossy());
        let unread = |error: std::io::Error| Error::Ssh(format!("{name} was not read: {error}"));
        let file = std::fs::File::open(&path).map_err(unread)?;
        admit(&name, file.metadata().map_err(unread)?.len())?;
        let mut bytes = Vec::new();
        file.take(crate::handoff::CORE_IMAGE_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(unread)?;
        admit(&name, bytes.len() as u64)?;
        Ok(File { name, bytes })
    }))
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

/// The type that holds the bytes of a copied file: the first of the first
/// item that is no address of something else. `None` with text or a picture
/// on the clipboard.
#[cfg(any(target_os = "ios", test))]
fn file_type(items: &[Vec<String>]) -> Option<&str> {
    let mut types = items.iter().flatten();
    if types.any(|kind| READ_THERE.contains(&kind.as_str())) {
        return None;
    }
    items
        .first()?
        .iter()
        .map(String::as_str)
        .find(|kind| kind.contains('.') && !is_address(kind))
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
