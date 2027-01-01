//! The helper's `watch` (docs/answer-deck.md, "Processes on the host") reads
//! Codex's questions and frees the slots of agents that died. After a reboot
//! nobody starts it, so the app does, on a host where the owner installed the
//! helper and no `watch` holds its lock. One that does not start is told as
//! something the deck cannot see, not as an error.
use crate::core::agents::HostAgents;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// A `watch` that did not come up is started again after this long.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// It holds its lock by the discovery after this.
const UP: Duration = Duration::from_secs(20);

/// Starts `watch` on a host; the work is on a thread of its own.
pub(super) type Start = Arc<dyn Fn(&str) + Send + Sync>;

pub(super) struct Starts {
    pub(super) start: Option<Start>,
    /// Hosts whose lock is free, and when it was asked for.
    down: BTreeMap<String, Instant>,
}

impl Default for Starts {
    fn default() -> Self {
        Self {
            start: default_start(),
            down: BTreeMap::new(),
        }
    }
}

fn default_start() -> Option<Start> {
    #[cfg(target_os = "ios")]
    {
        const COMMAND: &str = r#"helper="$HOME/.local/share/yebisu-ask/yebisu-ask"
[ -r "$helper" ] && exec python3 -I "$helper" watch --detach </dev/null >/dev/null 2>&1"#;
        (!crate::launch_restore::qa_launch()).then(|| {
            let start: Start = Arc::new(|host| {
                let host = host.to_owned();
                let started = std::thread::Builder::new()
                    .name("yebisu-ask-watch".into())
                    .spawn(move || {
                        let ended = sheprd_client::run_ssh_command(
                            &host,
                            COMMAND,
                            Duration::from_secs(20),
                            1024,
                            || false,
                        );
                        if !ended.is_ok_and(|(exit, _)| exit.success()) {
                            tracing::warn!("the helper's watch did not start");
                        }
                    });
                if let Err(error) = started {
                    tracing::warn!(%error, "the helper's watch");
                }
            });
            start
        })
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

impl Starts {
    /// What the last discovery of `host` said; starts a missing `watch`.
    pub(super) fn see(&mut self, host: &str, agents: Option<&HostAgents>, now: Instant) {
        let Some(agents) = agents else {
            return;
        };
        if agents.watch || !agents.helper {
            self.down.remove(host);
            return;
        }
        let asked = self.down.get(host);
        let due = asked.is_none_or(|at| now.saturating_duration_since(*at) >= AGAIN);
        if let Some(start) = self.start.as_ref().filter(|_| due) {
            start(host);
        }
        if due {
            self.down.insert(host.to_owned(), now);
        }
    }

    /// It was asked for and did not come up.
    pub(super) fn is_down(&self, host: &str, now: Instant) -> bool {
        let asked = self.down.get(host);
        asked.is_some_and(|at| now.saturating_duration_since(*at) >= UP)
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
