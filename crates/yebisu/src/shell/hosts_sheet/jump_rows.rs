//! U1: what the key block and the notes say about jump hosts (C1.5) and
//! pins (C1.3, plan 3.9 "Save notes"). Pure: the saved hosts with the typed
//! route in, rows and texts out. Every name is a saved `user@host[:port]`.
use crate::hosts::{SavedHosts, jump_lines, pin_owners, routes, ssh_options::SshOptions};
use herdr_ssh::{PermitOpen, PermitSet};
use std::collections::BTreeSet;

/// One jump's `authorized_keys` line row, in route order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JumpRow {
    /// The jump host's saved target.
    pub(crate) jump: String,
    /// What its line lets this iPad open: every route through it.
    pub(crate) set: PermitSet,
    /// The save adds an entry: the line on the jump must be replaced.
    pub(crate) install: bool,
}

impl JumpRow {
    /// "Line for {jump} — forwards to {next list}".
    pub(crate) fn title(&self) -> String {
        let next: Vec<&str> = self.set.iter().map(PermitOpen::as_str).collect();
        format!("Line for {} — forwards to {}", self.jump, next.join(", "))
    }

    pub(crate) fn install_note(&self) -> Option<String> {
        self.install
            .then(|| format!("Install the new line on {}", self.jump))
    }

    /// The note under every jump line (C1.5).
    pub(crate) fn exec_note(&self) -> String {
        format!(
            "This line also lets this iPad run commands on {}, as the line you installed for Herdr does.",
            self.jump
        )
    }

    /// The label of Copy with Forward port….
    pub(crate) fn forward_label(&self) -> String {
        format!("also opens every local port of {}", self.jump)
    }
}

/// The rows and notes for `host` saved with `options` over `saved`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct JumpLines {
    pub(crate) rows: Vec<JumpRow>,
    /// "{jump}'s line can drop {entry}", for jumps the save only removes from.
    pub(crate) drops: Vec<String>,
}

/// One row per jump of `host`'s pending route, first contacted first; then,
/// when `host` is itself a jump of other routes, its own current line.
pub(crate) fn jump_lines(saved: &SavedHosts, host: &str, options: &SshOptions) -> JumpLines {
    let host = host.trim();
    let after = routes::pending_after(saved, host, options);
    let before_sets = jump_lines::next_hops(saved);
    let after_sets = jump_lines::next_hops(&after);
    let mut order = routes::chain(&after, host).unwrap_or_default();
    if after_sets.contains_key(host) && !order.iter().any(|jump| jump == host) {
        order.push(host.to_owned());
    }
    let entries = |set: Option<&PermitSet>| -> BTreeSet<PermitOpen> {
        set.map(|set| set.iter().cloned().collect())
            .unwrap_or_default()
    };
    let rows = order
        .into_iter()
        .filter_map(|jump| {
            let set = after_sets.get(&jump)?.clone();
            let before = entries(before_sets.get(&jump));
            let install = set.iter().any(|entry| !before.contains(entry));
            Some(JumpRow { jump, set, install })
        })
        .collect();
    let drops = before_sets
        .iter()
        .filter_map(|(jump, set)| {
            let after = entries(after_sets.get(jump));
            let gone: Vec<&str> = set
                .iter()
                .filter(|entry| !after.contains(*entry))
                .map(PermitOpen::as_str)
                .collect();
            let added = after
                .iter()
                .any(|entry| !set.iter().any(|old| old == entry));
            (!gone.is_empty() && !added)
                .then(|| format!("{jump}'s line can drop {}", gone.join(", ")))
        })
        .collect();
    JumpLines { rows, drops }
}

/// The note when the edit moves `host` to another pin name (plan 3.9): its
/// old key stays for the other owners, or is removed with its last owner.
pub(crate) fn pin_note(saved: &SavedHosts, host: &str, options: &SshOptions) -> Option<String> {
    let host = host.trim();
    if !saved.targets.iter().any(|target| target == host) {
        return None;
    }
    let after = routes::pending_after(saved, host, options);
    let old = routes::pin_name(saved, host).ok()?;
    if routes::pin_name(&after, host).ok()? == old {
        return None;
    }
    let others: Vec<&str> = pin_owners::owners(&after, &old)
        .into_iter()
        .filter(|owner| *owner != host)
        .collect();
    if !others.is_empty() {
        return Some(format!(
            "The old key stays pinned for {}",
            others.join(", ")
        ));
    }
    pin_owners::orphaned(saved, &after, host)
        .contains(&old)
        .then(|| {
            format!(
                "The key pinned as {} was removed: no other host uses it.",
                old.as_str()
            )
        })
}

/// The saved hosts at other addresses that a key trusted for `host` with
/// `options` counts for too, because they keep theirs under the same name.
pub(crate) fn trust_note(saved: &SavedHosts, host: &str, options: &SshOptions) -> Option<String> {
    let host = host.trim();
    let after = routes::pending_after(saved, host, options);
    let name = routes::pin_name(&after, host).ok()?;
    let others: Vec<&str> = pin_owners::owners(&after, &name)
        .into_iter()
        .filter(|owner| !routes::same_address(owner, host))
        .collect();
    (!others.is_empty())
        .then(|| format!("This key will also be trusted for {}.", others.join(", ")))
}

/// "Also changes how {targets} are reached", before a save that changes
/// other saved hosts' routes.
pub(crate) fn also_note(also: &[String]) -> Option<String> {
    (!also.is_empty()).then(|| format!("Also changes how {} are reached", also.join(", ")))
}

#[cfg(test)]
#[path = "jump_rows_tests.rs"]
mod tests;
