//! Bounded native acquisition, called only on the GPUI main thread.
use crate::handoff::{IMAGE_LIMIT, Payload, TEXT_LIMIT};

pub(crate) const TEXT: &str = "public.utf8-plain-text";
/// The types of picture that a paste takes, the exact and small ones first.
/// The last three become PNG as every other one does.
pub(crate) const IMAGES: &[&str] = &[
    "public.png",
    "public.jpeg",
    "com.compuserve.gif",
    "org.webmproject.webp",
    "public.tiff",
    "public.heic",
    "public.heif",
];

/// The first form of the clipboard that a paste takes. `data` gives the bytes
/// of a kind that is there, or refuses more than so many.
#[cfg(any(target_os = "ios", test))]
fn choose(
    image_only: bool,
    data: impl Fn(&str, usize) -> Option<crate::Result<Vec<u8>>>,
) -> crate::Result<Payload> {
    if !image_only && let Some(text) = data(TEXT, TEXT_LIMIT) {
        return String::from_utf8(text?)
            .map(Payload::Text)
            .map_err(|_| crate::Error::Ssh("Clipboard is not UTF-8".into()));
    }
    let mut images = IMAGES.iter();
    images
        .find_map(|kind| data(kind, IMAGE_LIMIT))
        .unwrap_or_else(|| {
            Err(crate::Error::Ssh(
                "No supported clipboard representation".into(),
            ))
        })
        .map(Payload::Image)
}

pub(crate) fn read(image_only: bool, cx: &mut gpui::App) -> crate::Result<Payload> {
    #[cfg(test)]
    if let Some(result) = INJECTED.with(|value| value.borrow_mut().take()) {
        return result;
    }
    #[cfg(test)]
    if board::types().is_some() {
        return choose(image_only, board::data);
    }
    read_there(image_only, cx)
}

#[cfg(target_os = "ios")]
fn read_there(image_only: bool, _: &mut gpui::App) -> crate::Result<Payload> {
    use objc2_foundation::{NSArray, NSString};
    use objc2_ui_kit::UIPasteboard;
    let board = UIPasteboard::generalPasteboard();
    choose(image_only, |kind, limit| {
        let kind = NSString::from_str(kind);
        if !board.containsPasteboardTypes(&NSArray::from_slice(&[&*kind])) {
            return None;
        }
        let data = board.dataForPasteboardType(&kind)?;
        Some(admit(0, data.len(), limit).map(|()| data.to_vec()))
    })
}
#[cfg(not(target_os = "ios"))]
fn read_there(image_only: bool, cx: &mut gpui::App) -> crate::Result<Payload> {
    let item = cx
        .read_from_clipboard()
        .ok_or_else(|| crate::Error::Ssh("No supported clipboard representation".into()))?;
    // `text` names the files of a clipboard with nothing else.
    let has_text = item
        .entries
        .iter()
        .any(|entry| matches!(entry, gpui::ClipboardEntry::String(_)));
    if !image_only
        && has_text
        && let Some(text) = item.text()
    {
        admit(0, text.len(), TEXT_LIMIT)?;
        return Ok(Payload::Text(text));
    }
    let payload = item
        .entries
        .into_iter()
        .find_map(|entry| match entry {
            gpui::ClipboardEntry::Image(image) => Some(Payload::Image(image.bytes.to_vec())),
            _ => None,
        })
        .ok_or_else(|| crate::Error::Ssh("No supported clipboard representation".into()))?;
    if let Payload::Image(bytes) = &payload {
        admit(1, bytes.len(), IMAGE_LIMIT)?;
    }
    Ok(payload)
}

pub(crate) fn admit(_index: usize, len: usize, limit: usize) -> crate::Result<()> {
    if len > limit {
        Err(crate::Error::Ssh("Paste exceeds acquisition limit".into()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "handoff_clipboard_board.rs"]
pub(crate) mod board;
#[cfg(test)]
#[path = "handoff_clipboard_cases.rs"]
pub(crate) mod cases;

#[cfg(test)]
thread_local! { pub(crate) static INJECTED: std::cell::RefCell<Option<crate::Result<Payload>>> = const { std::cell::RefCell::new(None) }; }
