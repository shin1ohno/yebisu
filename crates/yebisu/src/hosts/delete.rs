//! Deleting a saved host (#250): every record this iPad keeps for it.
//!
//! The delete goes through `Store::commit` (`hosts/commit.rs`), whose order
//! makes a crash or a failed step safe. The records beside the hosts file go
//! first (settings-file approval, the host-key pins no other saved host owns,
//! then Herdr 2 layouts); the hosts file is rewritten last, through the same
//! pending file and rename as a save, so it is either the old file or the new
//! one. Until that rename the host is still listed: a stop before it leaves a
//! saved host whose pin may be gone, which refuses to sign in (fail closed)
//! until the user deletes it again or trusts its key again. Deleting again
//! finishes the job, because a record that is already gone is not an error.
//! After the rename only the pre-list `yebisu-target` file can be left, and a
//! hosts file shadows it.
//!
//! A host that is a jump of another saved host is not deleted: its
//! dependants' SSH options name it (C1.4).
//!
//! Never touched: the device key in the Keychain (one for the whole iPad),
//! and the iPad's public key in the host's `authorized_keys`, which this iPad
//! cannot reach. The launch record (`yebisu-connections.json`) drops a host
//! that is no longer saved by itself (`launch_restore.rs`).
use super::{SavedHosts, Store, commit::Change};
use crate::Result;
use std::{fs, path::Path};

impl Store {
    /// Forgets `target` and returns what is saved afterwards. `layouts` is
    /// the Herdr 2 layout directory (`core::workspace_root`). A target that
    /// is not saved changes nothing.
    pub(crate) fn delete(&self, target: &str, layouts: Option<&Path>) -> Result<SavedHosts> {
        let committed = self.commit(target, Change::Delete { layouts }, None, None)?;
        if committed.written {
            self.forget_legacy_target(target);
        }
        Ok(committed.hosts)
    }

    /// `delete`, and every other file beside the hosts that names `target`:
    /// for a deleted host and for an erase alike.
    pub(crate) fn delete_everywhere(
        &self,
        target: &str,
        layouts: Option<&Path>,
    ) -> Result<SavedHosts> {
        let hosts = self.delete(target, layouts)?;
        crate::et::settings::forget(&self.root, target);
        if let Err(error) = crate::core::running_only::set(&self.root, target, false) {
            tracing::warn!(%error, "running-only choice of a deleted host not removed");
        }
        Ok(hosts)
    }

    /// The single-host file of builds before the host list. The hosts file
    /// now exists and shadows it, so a failure here only leaves dead text.
    fn forget_legacy_target(&self, target: &str) {
        let path = self.root.join("yebisu-target");
        match fs::read_to_string(&path) {
            Ok(saved) if saved == target => {
                if let Err(error) = fs::remove_file(&path) {
                    tracing::warn!(%error, "legacy saved host not removed");
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "legacy saved host not read"),
        }
    }
}

/// The host that takes a deleted host's place in the list: the one after
/// it, or the one before when it was last; none when the list is empty.
pub(crate) fn next_selection(remaining: &[String], index: usize) -> String {
    remaining
        .get(index)
        .or_else(|| remaining.last())
        .cloned()
        .unwrap_or_default()
}
