//! In-place rename of a Herdr 1 space, tab or pane (issue #143), and of a
//! Herdr 2 space or tab (`herdr2.rs`).
//!
//! One field of the input core lies over the name (`field.rs`). This file
//! says when a rename may start (the refusal texts) and keeps the session;
//! `slot` finds where the name is drawn, `send` sends the request and keeps
//! the name shown until the host confirms it.
//!
//! The field has the cursor from the moment the rename starts until the
//! person closes it, with Return, Escape or a tap beside it. If the name's
//! object goes away meanwhile the field stays, says so, and closes with the
//! next of these (#270): what is typed for a name never reaches a shell.
use super::HerdrKind;
use crate::{app::Smoke, board::snapshot};
use gpui::{Context, Window};
use sheprd_client::{Method, protocol::ClientShellSnapshot};

pub(crate) mod entry;
pub(crate) mod field;
pub(crate) mod herdr2;
pub(crate) mod labels;
pub(crate) mod normalize;
#[cfg(any(
    test,
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
pub(crate) mod qa;
pub(crate) mod reconnect;
pub(crate) mod send;
pub(crate) mod slot;

pub(crate) use field::NAME_FIELD;
pub(crate) use send::{PendingLabel, RenameTicket};

// keep-sorted start
pub(crate) const ANOTHER_FIELD: &str = "Rename could not open (another field is open)";
pub(crate) const AUTOMATIC_NAME: &str = "Automatic name";
pub(crate) const CANCELLED: &str = "Rename cancelled";
pub(crate) const DISCONNECTED: &str = "Host disconnected.";
pub(crate) const EMPTY_HINT: &str = "Enter a name, or press Escape to cancel.";
pub(crate) const FIND_OPEN: &str = "Close Find first";
pub(crate) const HERDR2: &str = "Not available on Herdr 2 yet";
pub(crate) const LENGTH_HINT: &str = "Names are limited to 160 characters.";
pub(crate) const NO_METHOD: &str = "This host can't rename";
pub(crate) const NOT_CONNECTED: &str = "Not connected";
pub(crate) const OTHER_HOST: &str = "Select this host first";
pub(crate) const SHEET_OPEN: &str = "Close the sheet first";
pub(crate) const UNAVAILABLE_HERE: &str = "Rename unavailable here";
pub(crate) const WAITING: &str = "Wait for the last rename";
// keep-sorted end

/// What a rename names, by its Herdr 1 id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenameObject {
    Pane(String),
    Space(String),
    Tab(String),
}

impl RenameObject {
    pub(crate) fn method(&self) -> Method {
        match self {
            Self::Pane(_) => Method::PaneRename,
            Self::Space(_) => Method::WorkspaceRename,
            Self::Tab(_) => Method::TabRename,
        }
    }

    /// The request's parameters (herdr-gpui's own senders' shape).
    pub(crate) fn params(&self, label: &str) -> serde_json::Value {
        match self {
            Self::Pane(id) => serde_json::json!({ "pane_id": id, "label": label }),
            Self::Space(id) => serde_json::json!({ "workspace_id": id, "label": label }),
            Self::Tab(id) => serde_json::json!({ "tab_id": id, "label": label }),
        }
    }

    /// Only a pane may be named "" (Herdr 1 gives it its automatic name).
    pub(crate) fn allows_empty(&self) -> bool {
        matches!(self, Self::Pane(_))
    }

    pub(crate) fn closed_text(&self) -> &'static str {
        match self {
            Self::Pane(_) => "This pane was closed.",
            Self::Space(_) => "This space was closed.",
            Self::Tab(_) => "This tab was closed.",
        }
    }

    pub(crate) fn exists_in(&self, snapshot: &ClientShellSnapshot) -> bool {
        match self {
            Self::Pane(id) => snapshot.panes.iter().any(|p| &p.pane_id == id),
            Self::Space(id) => snapshot.workspaces.iter().any(|w| &w.workspace_id == id),
            Self::Tab(id) => snapshot.tabs.iter().any(|t| &t.tab_id == id),
        }
    }

    /// The name the host holds now: the field's initial text.
    pub(crate) fn host_name(&self, snapshot: &ClientShellSnapshot) -> String {
        match self {
            Self::Pane(id) => snapshot
                .panes
                .iter()
                .find(|p| &p.pane_id == id)
                .and_then(|p| p.label.clone())
                .unwrap_or_default(),
            Self::Space(id) => snapshot
                .workspaces
                .iter()
                .find(|w| &w.workspace_id == id)
                .map(|w| w.label.clone())
                .unwrap_or_default(),
            Self::Tab(id) => snapshot
                .tabs
                .iter()
                .find(|t| &t.tab_id == id)
                .filter(|t| t.custom_label)
                .map(|t| t.label.clone())
                .unwrap_or_default(),
        }
    }

    /// The field's spoken name: "Rename space session-search".
    pub(crate) fn accessibility_label(&self, snapshot: &ClientShellSnapshot) -> String {
        match self {
            Self::Pane(_) => format!("Rename pane {}", self.host_name(snapshot)),
            Self::Space(_) => format!("Rename space {}", self.host_name(snapshot)),
            Self::Tab(id) => {
                let number = snapshot
                    .tabs
                    .iter()
                    .find(|t| &t.tab_id == id)
                    .map_or(0, |t| t.number);
                format!("Rename tab {number}")
            }
        }
    }
}

/// The element the field covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenameAnchor {
    AgentRow,
    PaneChip,
    RailHeader,
    SpaceRow,
    TabLabel,
}

/// A rename's object on the host and connection it was started for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenameTarget {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    pub(crate) object: RenameObject,
}

impl RenameTarget {
    /// Whether "" may be committed: a Herdr 1 pane, or a Herdr 2 space or
    /// tab, whose "" is the document's automatic name (#144 Design E).
    pub(crate) fn allows_empty(&self) -> bool {
        self.kind == HerdrKind::Herdr2 || self.object.allows_empty()
    }
}

/// Where a session is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The name's label was not drawn yet, so the field has no place. It has
    /// the cursor already.
    Measuring,
    Open,
    /// The object, its host or its label went away, for this reason. Nothing
    /// can be sent any more.
    Ended(&'static str),
}

#[derive(Debug)]
pub(crate) struct RenameSession {
    pub(crate) target: RenameTarget,
    pub(crate) anchor: RenameAnchor,
    pub(crate) phase: Phase,
    /// The name the field opened with.
    pub(crate) initial: String,
    /// The field's spoken name.
    pub(crate) accessibility_label: String,
    pub(crate) hint: Option<field::Hint>,
    /// Renders in a row that did not draw the anchor (Q-R5).
    pub(crate) missed: u8,
    /// Where the label was drawn last: the field goes there.
    pub(crate) placed: Option<slot::Placed>,
}

#[derive(Default)]
pub(crate) struct RenameState {
    pub(crate) session: Option<RenameSession>,
    /// The name sent and shown until the host confirms or refuses it.
    pub(crate) pending: Option<PendingLabel>,
    /// How many were started: a document write has no request id, and takes
    /// one from here.
    started: u64,
    /// Where each anchor was drawn, frame by frame.
    pub(crate) slots: slot::Slots,
    /// The tab long-press menu, when open (`tab_row/menu.rs`).
    pub(crate) tab_menu: Option<crate::shell::tab_row::menu::TabMenu>,
    /// The sidebar list's scroll, so a row's field can be scrolled into view.
    pub(crate) sidebar_scroll: gpui::ScrollHandle,
}

impl std::fmt::Debug for RenameState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenameState")
            .field("session", &self.session)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl RenameState {
    /// The pane chips' rename state on `boot`, for the terminal painter.
    pub(crate) fn chip(&self, boot: &str) -> labels::ChipRename {
        let editing = self
            .session
            .as_ref()
            .filter(|s| s.anchor == RenameAnchor::PaneChip && s.target.boot == boot)
            .and_then(|s| match &s.target.object {
                RenameObject::Pane(id) => Some(id.clone()),
                _ => None,
            });
        let pending = self
            .pending
            .as_ref()
            .filter(|p| p.boot == boot && !p.text.is_empty())
            .and_then(|p| match &p.object {
                RenameObject::Pane(id) => Some((
                    id.clone(),
                    p.text.clone(),
                    if p.sending() {
                        crate::shell::style::color::MUTED
                    } else {
                        crate::shell::style::color::TEXT
                    },
                )),
                _ => None,
            });
        labels::ChipRename {
            slots: self.slots.clone(),
            editing,
            pending,
        }
    }

    /// Whether `object` is being edited now: its GPUI label draws no text.
    pub(crate) fn editing(&self, anchor: RenameAnchor, object: &RenameObject) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.anchor == anchor && &s.target.object == object)
    }
}

impl Smoke {
    pub(crate) fn rename_open(&self) -> bool {
        self.shell.rename.session.is_some()
    }

    /// Why the open field can send nothing any more (`Phase::Ended`).
    pub(crate) fn rename_ended(&self) -> Option<&'static str> {
        match self.shell.rename.session.as_ref()?.phase {
            Phase::Ended(reason) => Some(reason),
            Phase::Measuring | Phase::Open => None,
        }
    }

    /// A field over the terminal has the keys: the search panel's, the
    /// rename's or the palette's. The key band is not for them.
    pub(crate) fn native_field_open(&self) -> bool {
        self.search_open() || self.rename_open() || self.actions.palette.is_open()
    }

    /// Why `target` cannot be renamed now (issue §C, in this order), or
    /// `None` when it can.
    pub(crate) fn rename_unavailable(&self, target: &RenameTarget) -> Option<&'static str> {
        if self.input_modal() || self.new_space_open() {
            return Some(SHEET_OPEN);
        }
        if self.find.is_some() {
            return Some(FIND_OPEN);
        }
        if target.kind == HerdrKind::Herdr2 {
            return self.herdr2_rename_unavailable(target);
        }
        if target.host != self.terminal.reconnect.target
            || target.generation != self.terminal.link.generation
        {
            return Some(OTHER_HOST);
        }
        let live = &self.terminal.live;
        if !live.connected
            || live.version_mismatch.get().is_some()
            || self.terminal.reconnect.suspended
        {
            return Some(NOT_CONNECTED);
        }
        let Some(shown) = snapshot(live) else {
            return Some(NOT_CONNECTED);
        };
        if shown.boot_id != target.boot || !target.object.exists_in(shown) {
            return Some(target.object.closed_text());
        }
        if !target.object.method().advertised_in(&live.methods) {
            return Some(NO_METHOD);
        }
        if self
            .shell
            .rename
            .pending
            .as_ref()
            .is_some_and(|p| p.boot == target.boot && p.object == target.object && p.sending())
        {
            return Some(WAITING);
        }
        None
    }

    /// The selected host's `object` as a rename target.
    pub(crate) fn rename_target(&self, object: RenameObject) -> Option<RenameTarget> {
        let shown = snapshot(&self.terminal.live)?;
        let kind = self.terminal.herdr_kind();
        let object = if kind == HerdrKind::Herdr2 {
            self.herdr2_object(object)
        } else {
            object
        };
        Some(RenameTarget {
            host: self.terminal.reconnect.target.clone(),
            kind,
            boot: shown.boot_id.clone(),
            generation: self.terminal.link.generation,
            object,
        })
    }

    /// The first text and the spoken name of `target`'s field, while the
    /// host has the object.
    fn rename_texts(&self, target: &RenameTarget) -> Option<(String, String)> {
        let object = &target.object;
        match target.kind {
            // Herdr 2's names are the document's (`herdr2.rs`), not the
            // synthesized snapshot's, which holds no spaces or tabs.
            HerdrKind::Herdr2 => {
                let doc = self.doc_names().filter(|doc| doc.holds(object))?;
                Some((doc.name(object), doc.accessibility_label(object)))
            }
            HerdrKind::Herdr1 => {
                let shown = snapshot(&self.terminal.live)?;
                Some((object.host_name(shown), object.accessibility_label(shown)))
            }
        }
    }

    /// Starts a rename of `target` over `anchor`; a refusal goes to the
    /// status bar's detail. The field has the cursor at once and is drawn
    /// when the anchor has been (`rename_frame_tick`); the caller asks for
    /// that frame.
    pub(crate) fn begin_rename(&mut self, target: RenameTarget, anchor: RenameAnchor) {
        if let Some(reason) = self.rename_unavailable(&target) {
            self.terminal.live.status = reason.into();
            return;
        }
        if self.native_field_open() {
            self.terminal.live.status = ANOTHER_FIELD.into();
            return;
        }
        let Some((initial, accessibility_label)) = self.rename_texts(&target) else {
            self.terminal.live.status = target.object.closed_text().into();
            return;
        };
        self.actions.palette.retire();
        self.shell.rename.started += 1;
        self.shell.rename.session = Some(RenameSession {
            target,
            anchor,
            phase: Phase::Measuring,
            initial,
            accessibility_label,
            hint: None,
            missed: 0,
            placed: None,
        });
        self.handoff.sync(None);
        self.handoff.select_mode = false;
    }

    /// The field can send nothing any more, for `reason`. The person closes
    /// it; one that was never drawn goes at once.
    pub(crate) fn end_rename(&mut self, reason: &'static str) {
        self.terminal.live.status = reason.into();
        match self.shell.rename.session.as_mut() {
            Some(session) if session.placed.is_some() => session.phase = Phase::Ended(reason),
            Some(_) => {
                self.shell.rename.session = None;
                self.dismiss_rail_menu();
            }
            None => {}
        }
    }

    /// The person closes the field; nothing is sent. The cursor is where it
    /// was before.
    pub(crate) fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.shell.rename.session.take() else {
            return;
        };
        // The rail menu stayed open for its header; it closes now.
        if session.anchor == RenameAnchor::RailHeader {
            self.dismiss_rail_menu();
        }
        self.sync_input(Some(window), cx);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
pub(crate) mod tests;
