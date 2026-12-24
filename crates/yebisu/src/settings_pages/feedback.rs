//! Send feedback (Settings > About): the text of a GitHub issue and the
//! address that opens it prefilled. The app sends nothing. The page draws an
//! [`Issue`], and the address is made from that same value, so what is shown
//! is what the browser opens; the person submits it there.
//!
//! [`Details`] has no text field a host could fill: no host, user or space
//! name, no terminal text, no status and no error can get into it. The only
//! free text of an issue is what the person typed.

/// The page the browser opens; the query is added by [`Issue::url`].
pub(crate) const NEW_ISSUE: &str = "https://github.com/shin1ohno/yebisu/issues/new";
/// GitHub refuses a request line of about 8 KB. The rest is kept free for a
/// longer line on the way, such as a sign-in page that carries the address.
pub(crate) const MAX_URL_BYTES: usize = 7_000;
/// The most the text field holds; Copy hands over all of it.
pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024;
/// The title of an issue without a line of text.
pub(crate) const NO_TITLE: &str = "Feedback";
/// Where the text stops when it does not fit in the address.
pub(crate) const CUT_NOTE: &str = "\n\n(Cut here: the full text did not fit in the link.)";
/// Characters of the first line that make the title.
const TITLE_CHARS: usize = 60;

/// The connection when the page is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Herdr {
    NotConnected,
    /// Herdr 1 or 2, and the protocol generation both ends speak.
    Connected {
        major: u8,
        protocol: u32,
    },
}

/// What the page can add about the app and the iPad.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Details {
    pub(crate) version: String,
    pub(crate) build: Option<String>,
    /// iPadOS; `None` off iOS.
    pub(crate) system: Option<[isize; 3]>,
    pub(crate) on_mac: bool,
    pub(crate) herdr: Herdr,
    /// The window in layout points.
    pub(crate) window: (f32, f32),
    pub(crate) compact: bool,
    pub(crate) zoom_percent: u16,
}

impl Details {
    /// A Markdown list, one detail a line.
    pub(crate) fn text(&self) -> String {
        let build = self.build.as_deref().unwrap_or("unknown");
        let system = match self.system {
            Some([major, minor, 0]) => format!("{major}.{minor}"),
            Some([major, minor, patch]) => format!("{major}.{minor}.{patch}"),
            None => "unknown".to_owned(),
        };
        let device = if self.on_mac {
            "Mac (iPad app)"
        } else {
            "iPad"
        };
        let herdr = match self.herdr {
            Herdr::NotConnected => "not connected".to_owned(),
            Herdr::Connected { major, protocol } => format!("{major} (protocol {protocol})"),
        };
        format!(
            "- App: yebisu {} (build {build})\n- iPadOS: {system}\n- Device: {device}\n\
             - Herdr: {herdr}\n- Window: {:.0} x {:.0}, {}, zoom {}%",
            self.version,
            self.window.0,
            self.window.1,
            if self.compact { "compact" } else { "wide" },
            self.zoom_percent
        )
    }
}

/// One issue as shown, opened and copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Issue {
    pub(crate) title: String,
    pub(crate) body: String,
    /// The whole body where `body` had to be cut.
    uncut: Option<String>,
}

impl Issue {
    /// The issue for what the person typed; `details` is `None` when they
    /// chose to leave them out.
    pub(crate) fn compose(text: &str, details: Option<&Details>) -> Self {
        let text = text.trim();
        let title = title(text);
        let tail = match details {
            Some(details) if text.is_empty() => details.text(),
            Some(details) => format!("\n\n{}", details.text()),
            None => String::new(),
        };
        let whole = format!("{text}{tail}");
        let fixed = address(&title, "").len();
        if fixed + encoded_len(&whole) <= MAX_URL_BYTES {
            return Self {
                title,
                body: whole,
                uncut: None,
            };
        }
        let room = MAX_URL_BYTES.saturating_sub(fixed + encoded_len(CUT_NOTE) + encoded_len(&tail));
        let kept = fitting(text, room).trim_end();
        Self {
            title,
            body: format!("{kept}{CUT_NOTE}{tail}"),
            uncut: Some(whole),
        }
    }

    pub(crate) fn is_cut(&self) -> bool {
        self.uncut.is_some()
    }

    /// What Copy puts on the clipboard: the body, never cut.
    pub(crate) fn copy_text(&self) -> &str {
        self.uncut.as_deref().unwrap_or(&self.body)
    }

    /// The address that opens this issue prefilled.
    pub(crate) fn url(&self) -> String {
        address(&self.title, &self.body)
    }
}

/// The first line with text, shortened.
fn title(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(NO_TITLE);
    match line.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

fn address(title: &str, body: &str) -> String {
    format!("{NEW_ISSUE}?title={}&body={}", encode(title), encode(body))
}

/// The bytes a query value may hold as they are (RFC 3986 "unreserved").
const fn plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(encoded_len(text));
    for byte in text.bytes() {
        if plain(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn encoded_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| if plain(byte) { 1 } else { 3 })
        .sum()
}

/// The longest start of `text` that needs at most `room` encoded bytes, cut
/// between characters.
fn fitting(text: &str, room: usize) -> &str {
    let mut used = 0;
    for (start, ch) in text.char_indices() {
        used += encoded_len(ch.encode_utf8(&mut [0; 4]));
        if used > room {
            return &text[..start];
        }
    }
    text
}

/// The iPadOS version.
#[cfg(target_os = "ios")]
pub(crate) fn system_version() -> Option<[isize; 3]> {
    let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    Some([
        version.majorVersion,
        version.minorVersion,
        version.patchVersion,
    ])
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn system_version() -> Option<[isize; 3]> {
    None
}

#[cfg(test)]
#[path = "feedback_tests.rs"]
pub(crate) mod tests;
