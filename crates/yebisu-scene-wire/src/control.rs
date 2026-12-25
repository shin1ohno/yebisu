//! `CONTROL`: one JSON object, `{"t": ...}`. An unknown `t` reads as `Unknown`
//! and is ignored; a known one is checked before it is used.

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Error, Result, Viewport,
    error::{at_most, within},
    limits::{MAX_CONTROL_MESSAGE, MAX_GALLERY_PAGE, MAX_POINT},
};

/// From the client. Pointer positions are logical points of window `win`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientControl {
    /// First message of a link. Its envelope carries the first epoch. `width`
    /// and `height` are device pixels.
    Hello {
        version: String,
        width: u16,
        height: u16,
        scale: f32,
        dark: bool,
        locale: String,
        reduce_motion: bool,
    },
    /// Another size or scale. Its envelope carries the new epoch.
    Resize {
        width: u16,
        height: u16,
        scale: f32,
    },
    /// The system appearance changed while the link is open.
    Appearance {
        dark: bool,
        reduce_motion: bool,
    },
    Press {
        win: u32,
        x: f32,
        y: f32,
        #[serde(default)]
        button: Button,
        /// 2 for a double tap.
        #[serde(default = "one")]
        clicks: u8,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    Release {
        win: u32,
        x: f32,
        y: f32,
        #[serde(default)]
        button: Button,
        #[serde(default = "one")]
        clicks: u8,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    Move {
        win: u32,
        x: f32,
        y: f32,
        /// The button held down, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<Button>,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    /// The pointer left the window.
    Leave {
        win: u32,
    },
    Scroll {
        win: u32,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        phase: Phase,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    LongPress {
        win: u32,
        x: f32,
        y: f32,
    },
    /// `key` is GPUI's name for it; `text` is what it would type.
    KeyDown {
        win: u32,
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default)]
        repeat: bool,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    KeyUp {
        win: u32,
        key: String,
        #[serde(default, skip_serializing_if = "Mods::is_none")]
        mods: Mods,
    },
    Modifiers {
        win: u32,
        mods: Mods,
    },
    /// Finished text, from an input method or the software keyboard.
    Commit {
        win: u32,
        text: String,
    },
    /// A composition is open. Its text stays on the client.
    Marked {
        win: u32,
    },
    /// The composition ended without a commit.
    Unmark {
        win: u32,
    },
    /// Answers `clipboard_read`; no text when the person refused.
    Clipboard {
        id: u32,
        text: Option<String>,
    },
    /// The person pasted. The text also becomes the host's clipboard.
    Paste {
        win: u32,
        text: String,
    },
    /// Asks for a part of a folder while the picker `id` is open. An empty
    /// path is the folder the picker starts in.
    Browse {
        /// Of the `pick`.
        id: u32,
        path: String,
        #[serde(default)]
        offset: u32,
    },
    /// Answers `pick`; no paths when the person cancelled.
    Picked {
        id: u32,
        paths: Option<Vec<String>>,
    },
    /// Asks for a part of a host's file that the host named, or the person
    /// picked, to show it.
    Fetch {
        id: u32,
        path: String,
        #[serde(default)]
        offset: u64,
    },
    /// The person opened the notification with this tag.
    NotifyOpen {
        tag: String,
    },
    Visible {
        win: u32,
        on: bool,
    },
    Ping {
        n: u32,
    },
    Gallery {
        /// Repeated in every answer.
        id: u32,
        #[serde(flatten)]
        ask: GalleryAsk,
    },
    #[serde(other)]
    Unknown,
}

/// From the host. Every text is untrusted and shown as plain text only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum HostControl {
    Hello {
        /// The host program.
        version: String,
        herdr: String,
        wire: u8,
    },
    /// Opens a window or renames it. Sent before its first frame.
    Window {
        win: u32,
        title: String,
        /// Fills the client; other windows choose their own size.
        main: bool,
    },
    Closed {
        win: u32,
    },
    /// GPUI's name of the pointer's shape.
    Cursor {
        style: String,
    },
    /// A scroll step found nothing left to move, so momentum ends.
    ScrollEdge {
        win: u32,
    },
    OpenUrl {
        url: String,
    },
    /// Show a file of the host, or its folder.
    OpenFile {
        path: String,
        #[serde(default)]
        reveal: bool,
    },
    ClipboardWrite {
        text: String,
    },
    ClipboardRead {
        id: u32,
    },
    /// Puts a file of the host on the clipboard, a picture for example.
    ClipboardFile {
        path: String,
        mime: String,
    },
    Notify {
        /// A later one with the same tag replaces it.
        #[serde(default)]
        tag: String,
        title: String,
        #[serde(default)]
        body: String,
    },
    /// The notification with this tag is no longer true.
    NotifyEnd {
        tag: String,
    },
    /// `done`, `blocked`, or the path of a sound file of the host.
    Sound {
        name: String,
    },
    /// The program that played it was stopped.
    SoundEnd {
        name: String,
    },
    /// Asks for files or folders of the host, or for a new file's place. Sent
    /// again on every new link until it is answered.
    Pick {
        id: u32,
        #[serde(flatten)]
        pick: Pick,
    },
    /// Answers `browse`.
    Folder {
        id: u32,
        #[serde(flatten)]
        page: FolderPage,
    },
    /// Answers `fetch`: as much from `offset` on as fits, in base64. The file
    /// ends at `total`.
    Content {
        id: u32,
        offset: u64,
        total: u64,
        data: String,
        /// Why there is none, when the file cannot be read.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        error: String,
    },
    Pong {
        n: u32,
    },
    Gallery {
        id: u32,
        #[serde(flatten)]
        answer: GalleryAnswer,
    },
    Error {
        text: String,
    },
    #[serde(other)]
    Unknown,
}

fn one() -> u8 {
    1
}

/// What the client's file picker offers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pick {
    /// The word on the button; empty for the client's own.
    pub prompt: String,
    pub files: bool,
    pub folders: bool,
    pub multiple: bool,
    /// Asks for the place of a new file, with a proposed name that may be
    /// empty. The rest does not count then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_name: Option<String>,
}

/// A part of a folder: folders first, then by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPage {
    /// Absolute.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Place of the first entry, and how many there are in all.
    pub offset: u32,
    pub total: u32,
    pub entries: Vec<FolderEntry>,
    /// Why there are none, when the folder cannot be read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub folder: bool,
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Began,
    Moved,
    /// Movement after the finger left.
    Momentum,
    Ended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mods {
    #[serde(skip_serializing_if = "is_false")]
    pub ctrl: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub alt: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub shift: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub cmd: bool,
    #[serde(rename = "fn", skip_serializing_if = "is_false")]
    pub function: bool,
}

impl Mods {
    fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// What the client asks of the gallery on the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GalleryAsk {
    List {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<GalleryKind>,
        #[serde(default)]
        query: String,
        #[serde(default)]
        installed: bool,
        #[serde(default)]
        offset: u32,
        limit: u16,
    },
    Details {
        key: String,
    },
    Install {
        key: String,
    },
    Open {
        key: String,
    },
    Close {
        key: String,
    },
    Remove {
        key: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GalleryAnswer {
    List {
        total: u32,
        offset: u32,
        items: Vec<GalleryItem>,
    },
    Details {
        item: GalleryItem,
        text: String,
        /// What it asks for, in words, before anything is installed.
        needs: Vec<String>,
    },
    /// Still working; `text` says on what.
    Progress {
        text: String,
    },
    Done {
        item: GalleryItem,
    },
    Failed {
        text: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryKind {
    Mod,
    Layout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryItem {
    /// The host's name for the entry, used in requests.
    pub key: String,
    pub kind: GalleryKind,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub open: bool,
}

/// A control message of one direction.
pub(crate) trait Control: Serialize + DeserializeOwned {
    fn check(&self) -> Result<()>;
}

pub(crate) fn read_control<T: Control>(body: &[u8]) -> Result<T> {
    let control: T = serde_json::from_slice(body)?;
    control.check()?;
    Ok(control)
}

pub(crate) fn control_body<T: Control>(control: &T) -> Result<Vec<u8>> {
    control.check()?;
    let body = serde_json::to_vec(control)?;
    at_most("message bytes", body.len(), MAX_CONTROL_MESSAGE)?;
    Ok(body)
}

fn point(values: &[f32]) -> Result<()> {
    values
        .iter()
        .try_for_each(|value| within("point", *value, -MAX_POINT, MAX_POINT))
}

impl ClientControl {
    /// The size and scale this message asks for.
    pub fn viewport(&self) -> Option<Viewport> {
        match *self {
            Self::Hello {
                width,
                height,
                scale,
                ..
            }
            | Self::Resize {
                width,
                height,
                scale,
            } => Some(Viewport {
                width,
                height,
                scale,
            }),
            _ => None,
        }
    }

    /// Whether it can be sent: every number in range, and small enough for one
    /// message. [`ClientMessage::to_bytes`](crate::ClientMessage::to_bytes)
    /// refuses the same; this says so before the message waits in a queue.
    pub fn verify(&self) -> Result<()> {
        control_body(self).map(drop)
    }
}

impl Control for ClientControl {
    fn check(&self) -> Result<()> {
        if let Some(viewport) = self.viewport() {
            return viewport.check();
        }
        match self {
            Self::Press { x, y, clicks, .. } | Self::Release { x, y, clicks, .. } => {
                if *clicks == 0 {
                    return Err(Error::Range("clicks"));
                }
                point(&[*x, *y])
            }
            Self::Move { x, y, .. } | Self::LongPress { x, y, .. } => point(&[*x, *y]),
            Self::Scroll { x, y, dx, dy, .. } => point(&[*x, *y, *dx, *dy]),
            Self::Gallery {
                ask: GalleryAsk::List { limit, .. },
                ..
            } => at_most("gallery page", (*limit).into(), MAX_GALLERY_PAGE.into()),
            _ => Ok(()),
        }
    }
}

impl Control for HostControl {
    fn check(&self) -> Result<()> {
        match self {
            Self::Gallery {
                answer: GalleryAnswer::List { items, .. },
                ..
            } => at_most("gallery page", items.len(), MAX_GALLERY_PAGE.into()),
            _ => Ok(()),
        }
    }
}
