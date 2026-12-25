//! Compose keeps a number of unsent drafts and never drops one by itself. When
//! every place is taken it says so, and offers to delete the drafts whose
//! terminals are known to be gone. What the app cannot know now, because the
//! host, its session or its machine is not connected, stays.
use crate::{
    app::Smoke,
    board::snapshot,
    core::other_machine,
    shell::{
        HerdrKind,
        close_ask::{CloseAsk, What},
        herdr2_frame::{HERDR2_SESSION, session::has_tab},
    },
};
use sheprd_client::protocol::ClientShellSnapshot;
use yebisu_parity::compose::{DraftKey, MAX_DRAFTS};

/// How the host name of a draft's key begins.
const HERDR_1: &str = "1:";
pub(super) const HERDR_2: &str = "2:";

/// The host of a draft's key: the kind, the host and, when it is not the
/// usual one, Herdr 2's session, whose addresses are its own.
pub(super) fn key_host(kind: HerdrKind, host: &str, session: Option<&str>) -> String {
    match (kind, session) {
        (HerdrKind::Herdr1, _) => format!("{HERDR_1}{host}"),
        (HerdrKind::Herdr2, Some(session)) if session != HERDR2_SESSION => {
            format!("{HERDR_2}{host}\0{session}")
        }
        (HerdrKind::Herdr2, _) => format!("{HERDR_2}{host}"),
    }
}

impl Smoke {
    /// Whether the terminal of a draft is still there; `None` when nobody
    /// here knows.
    fn draft_terminal_exists(&self, key: &DraftKey) -> Option<bool> {
        // A popup is on no list of its host.
        let pane = key.target.strip_prefix("pane:")?;
        let shows = |shown: &ClientShellSnapshot| {
            shown.panes.iter().any(|known| known.pane_id == pane)
                || shown.focused_pane_id.as_deref() == Some(pane)
        };
        if let Some(host) = key.host.strip_prefix(HERDR_1) {
            let live = &self.terminal_for(host, HerdrKind::Herdr1)?.live;
            return snapshot(live).filter(|_| live.connected).map(shows);
        }
        let host = key.host.strip_prefix(HERDR_2)?;
        let (host, name) = host.split_once('\0').unwrap_or((host, HERDR2_SESSION));
        let terminal = self.terminal_for(host, HerdrKind::Herdr2)?;
        let core = terminal.core.as_ref().filter(|_| terminal.live.connected)?;
        let sessions = core.sessions(terminal.live.input_epoch);
        let session = sessions.iter().find(|session| session.name == name);
        let session = session.filter(|session| session.confirmed)?;
        let listed = if core.name() == name {
            core.statuses()?
        } else {
            session.statuses.clone()
        };
        // A terminal that was just opened is on the screen before the list.
        let current = core.name() == name && snapshot(&terminal.live).is_some_and(shows);
        if current || has_tab(session, pane) || listed.iter().any(|known| known.address == pane) {
            return Some(true);
        }
        // An empty list is one that did not come, and a machine that the core
        // does not reach now has none of its terminals on the list.
        (!listed.is_empty() && other_machine(pane).is_none()).then_some(false)
    }

    fn draft_is_old(&self, key: &DraftKey) -> bool {
        self.draft_terminal_exists(key) == Some(false)
    }

    /// Asks about the drafts whose terminals are gone, or says that there is
    /// no place and none of them.
    pub(super) fn ask_about_old_drafts(&mut self) {
        let drafts = self.shell.compose.desk.drafts().iter();
        let old: Vec<_> = drafts
            .map(|(key, _)| key.clone())
            .filter(|key| self.draft_is_old(key))
            .collect();
        let (title, detail) = match old.len() {
            0 => (
                "No place for another draft".to_owned(),
                format!(
                    "Compose keeps {MAX_DRAFTS} unsent drafts, and no terminal of theirs is \
                     known to be gone. Send or discard one first: in its terminal the Compose \
                     button says that it has a draft."
                ),
            ),
            1 => (
                "Delete 1 old draft?".to_owned(),
                format!(
                    "Compose keeps {MAX_DRAFTS} unsent drafts and has no place for another. The \
                     terminal of 1 of them is gone. The others stay."
                ),
            ),
            count => (
                format!("Delete {count} old drafts?"),
                format!(
                    "Compose keeps {MAX_DRAFTS} unsent drafts and has no place for another. The \
                     terminals of {count} of them are gone. The others stay."
                ),
            ),
        };
        self.shell.close.ask = Some(CloseAsk {
            shown: self.close_shown(),
            what: What::Drafts(old),
            title,
            detail,
            at: None,
        });
    }

    /// Deletes the drafts of an answered question. One whose terminal is
    /// there again, or not known to be gone any more, stays.
    pub(crate) fn delete_old_drafts(&mut self, keys: &[DraftKey]) {
        let mut deleted = false;
        for key in keys {
            // One on its way is refused.
            deleted |= self.draft_is_old(key) && self.shell.compose.desk.discard(key).is_ok();
        }
        // The next frame opens the sheet that there was no place for.
        self.shell.compose.reopen = deleted;
    }
}
