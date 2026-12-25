//! What a paste takes from the iPad's clipboard, when Control-V is a paste,
//! and a paste made while the terminal waits for a frame of its new size.
use crate::{
    app::Smoke,
    clipboard_file,
    handoff::Payload,
    handoff_clipboard::{self, IMAGES},
    paste_notice::NO_INPUT,
    shell::herdr2_frame::core_status_to_sidebar,
    terminal::InputTarget,
    terminal_input::{Destination, GeneratedInput},
};
use gpui::{App, Context, Keystroke};

const TEXT: &[&str] = &[handoff_clipboard::TEXT];
/// What the compose sheet says about a copied file.
pub(crate) const NO_FILES: &str =
    "A message takes text and pictures. Paste files into the terminal";
const IMAGE_ENDINGS: &[&str] = &[
    ".avif", ".bmp", ".gif", ".heic", ".heif", ".jpeg", ".jpg", ".png", ".tif", ".tiff", ".webp",
];
/// The longest text sent to a Herdr 1 host in the line of typed keys, which
/// is encoded on the UI thread. A longer one is encoded by a worker.
const QUEUED_TEXT_LIMIT: usize = 64 * 1024;

/// Whether the clipboard has one of `kinds`. It asks for the types only, so
/// iPadOS shows no question about pasting from another app.
fn holds(kinds: &[&str], cx: &App) -> bool {
    #[cfg(test)]
    if let Some(found) = handoff_clipboard::board::holds(kinds) {
        return found;
    }
    holds_there(kinds, cx)
}

#[cfg(target_os = "ios")]
fn holds_there(kinds: &[&str], _: &App) -> bool {
    use objc2_foundation::{NSArray, NSString};
    use objc2_ui_kit::UIPasteboard;
    let board = UIPasteboard::generalPasteboard();
    kinds.iter().any(|kind| {
        let kind = NSString::from_str(kind);
        board.containsPasteboardTypes(&NSArray::from_slice(&[&*kind]))
    })
}
#[cfg(not(target_os = "ios"))]
fn holds_there(kinds: &[&str], cx: &App) -> bool {
    let images = kinds == IMAGES;
    cx.read_from_clipboard().is_some_and(|item| {
        item.entries.iter().any(|entry| match entry {
            gpui::ClipboardEntry::Image(_) => images,
            gpui::ClipboardEntry::String(_) => !images,
            _ => false,
        })
    })
}

/// Whether `text` only says which image the clipboard holds: one path, file
/// URL, web address or file name of an image. A copied file or web image
/// often carries it beside the picture (#104).
fn names_an_image(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_control) {
        return false;
    }
    let has = |starts: &[&str]| starts.iter().any(|start| text.starts_with(start));
    let name = if has(&["https://", "http://", "file://"]) {
        text.split(['?', '#']).next().unwrap_or_default()
    } else if has(&["/", "~/"]) || !text.contains(char::is_whitespace) {
        text
    } else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    IMAGE_ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// The clipboard for a paste. Text comes first, but not when it only names
/// the image beside it. `image_only` (Paste image) ignores text while there
/// is an image, and takes the text when that is all there is (#1285).
///
/// This is for a message, which takes no other file than a picture, and for a
/// terminal when `clipboard_file` found none. The files are not touched here.
pub(crate) fn read(image_only: bool, cx: &mut App) -> crate::Result<Payload> {
    if !holds(TEXT, cx) && !holds(IMAGES, cx) && clipboard_file::held(cx) {
        return Err(crate::Error::Ssh(NO_FILES.into()));
    }
    if image_only {
        let text_only = !holds(IMAGES, cx) && holds(TEXT, cx);
        return handoff_clipboard::read(!text_only, cx);
    }
    let payload = handoff_clipboard::read(false, cx)?;
    if let Payload::Text(text) = &payload
        && names_an_image(text)
        && holds(IMAGES, cx)
        && let Ok(image) = handoff_clipboard::read(true, cx)
    {
        return Ok(image);
    }
    Ok(payload)
}

impl Smoke {
    /// The clipboard for a paste into the terminal at `destination`. `read`
    /// makes its choices for an agent, which looks at pictures. A shell or an
    /// editor gets the text that was copied, also when it is the address or
    /// the name of the picture beside it, and Paste image types no text there.
    pub(crate) fn read_for(
        &self,
        destination: &Destination,
        image_only: bool,
        cx: &mut App,
    ) -> crate::Result<Payload> {
        if self.runs_agent(destination) {
            read(image_only, cx)
        } else {
            handoff_clipboard::read(image_only, cx)
        }
    }

    /// Whether the terminal that takes the keys runs an agent.
    fn types_into_agent(&self) -> bool {
        let destination = self.terminal.input.destination.as_ref();
        destination.is_some_and(|destination| self.runs_agent(destination))
    }

    /// Whether the terminal at `destination` runs an agent, as its host says.
    fn runs_agent(&self, destination: &Destination) -> bool {
        let InputTarget::Pane(id) = &destination.target else {
            return false;
        };
        if let Some(core) = &self.terminal.core {
            return core.statuses().is_some_and(|statuses| {
                statuses.iter().any(|status| {
                    status.address == *id && core_status_to_sidebar(Some(status)).is_agent()
                })
            });
        }
        self.terminal
            .live
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.agents.iter().any(|agent| agent.pane_id == *id))
    }

    /// Control-Shift-C and Control-Insert, a PC keyboard's Copy in terminals,
    /// copy a selection with text (#1502). Without one they are the
    /// program's. Returns whether it was a copy.
    pub(super) fn copy_for_pc_chord(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let modifiers = key.modifiers;
        let chord = modifiers.control
            && match key.key.as_str() {
                "c" => modifiers.shift && modifiers.number_of_modifiers() == 2,
                "insert" => modifiers.number_of_modifiers() == 1,
                _ => false,
            };
        if !chord {
            return false;
        }
        self.sync_handoff();
        let text = self
            .copyable_selection()
            .and_then(|selection| self.selection_text(selection, false));
        if text.is_none_or(|text| text.trim().is_empty()) {
            return false;
        }
        self.copy_selection(cx);
        true
    }

    /// Control-V in a terminal that runs an agent pastes the iPad's
    /// clipboard (#2099, #1758): the agent would read the clipboard of its
    /// host, where nothing was copied. Shells and editors get ^V, which
    /// they use themselves (Vim's block selection), and so does an agent
    /// when the clipboard is empty, and always with Settings › Input,
    /// Control-V in an agent: To the program. Returns whether it was a paste.
    pub(super) fn paste_for_control_v(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.handoff.control_v_program
            || key.key != "v"
            || !key.modifiers.control
            || key.modifiers.number_of_modifiers() != 1
        {
            return false;
        }
        self.refresh_terminal_input();
        if self.terminal.input.held_until_tap().is_some()
            || !self.terminal.input.composition.text.is_empty()
            || !self.types_into_agent()
            || !(holds(TEXT, cx) || holds(IMAGES, cx) || clipboard_file::held(cx))
        {
            return false;
        }
        self.start_paste(false, cx);
        true
    }

    /// Text pasted while the terminal waits for a frame of the size it asked
    /// for, as just after the software keyboard came up, takes its place
    /// among the keys typed meanwhile. Returns whether it did; every other
    /// paste is `start_paste`'s.
    pub(crate) fn paste_behind_resize(&mut self, image_only: bool, cx: &mut Context<Self>) -> bool {
        self.refresh_terminal_input();
        self.sync_handoff();
        let input = &self.terminal.input;
        if input.ready
            || input.holds_size()
            || self.handoff.preparing
            || self.handoff.workers != 0
            || self.new_space_open()
            || !holds(TEXT, cx)
            || (image_only && holds(IMAGES, cx))
            || clipboard_file::held(cx)
        {
            return false;
        }
        let Some(stamp) = self.handoff.stamp.clone() else {
            return false;
        };
        let Ok(Payload::Text(text)) = self.read_for(&stamp.destination, image_only, cx) else {
            return false;
        };
        if !self.terminal.core_mode && text.len() > QUEUED_TEXT_LIMIT {
            return false;
        }
        #[cfg(test)]
        {
            self.handoff.clipboard_reads += 1;
        }
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.terminal.input.discard();
        // Explicit Paste resumes input (docs/p8-contract.md, settled P8).
        self.terminal.input.fresh_gesture();
        if !self.send_terminal(GeneratedInput {
            destination: stamp.destination,
            event: sheprd_client::protocol::ClientPaneInputEvent::Paste(text),
        }) {
            self.refuse_paste(NO_INPUT, cx);
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "clipboard_chord_tests.rs"]
mod chord_tests;
