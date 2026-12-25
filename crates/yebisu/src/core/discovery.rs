//! Background Herdr 2 space discovery script and polling thread.
#[cfg(all(target_os = "ios", not(test)))]
use super::{
    Live, SessionList, due_vacancies, record_discovery, retire_vacant, signal::Signal, vacate,
};
#[cfg(all(target_os = "ios", not(test)))]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

// Query existing daemon sockets. hc connect and hc ls may start a core,
// which is only appropriate for an explicit user connection.
pub(super) const DISCOVER: &str = concat!(
    r#"if command -v python3 >/dev/null 2>&1; then
    exec python3 -I - <<'YEBISU_CORE_DISCOVERY'
"#,
    include_str!("../shell/herdr2_frame/discover.py"),
    r#"
YEBISU_CORE_DISCOVERY
fi
printf '\000'
for session in "${XDG_STATE_HOME:-$HOME/.local/state}/herdr-core/"*; do
    [ -d "$session" ] && printf '%s\000' "${session##*/}"
done
exit 0
"#,
);

/// How long the poll rests between two runs.
#[cfg(all(target_os = "ios", not(test)))]
const DISCOVERY_POLL: std::time::Duration = std::time::Duration::from_secs(5);

/// The running poll. Dropping it (the worker returned) stops it, a rest
/// between two runs at once; it does not wait for the thread.
#[cfg(all(target_os = "ios", not(test)))]
pub(super) struct DiscoveryPoll {
    stop: Arc<AtomicBool>,
    woken: Signal,
}

#[cfg(all(target_os = "ios", not(test)))]
impl Drop for DiscoveryPoll {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.woken.raise();
    }
}

#[cfg(all(target_os = "ios", not(test)))]
pub(super) fn start_discovery(
    (host, current): (String, String),
    root: Option<std::path::PathBuf>,
    mailbox: SessionList,
    inbox: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<DiscoveryPoll> {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let stopper = vacate::stopper(&host);
    let woken = Signal::default();
    // Dropping the guard ends the session, so there is none before the thread
    // runs: a thread that cannot start costs the poll alone.
    let (stops, wakes) = (Arc::clone(&stop), woken.clone());
    thread::Builder::new()
        .name("yebisu-core-discovery".into())
        .spawn(crate::wake::inherit(move || {
            let stopped = || stop.load(Ordering::Acquire);
            while !stopped() {
                let output = sheprd_client::run_ssh_command(
                    &host,
                    DISCOVER,
                    Duration::from_secs(3),
                    48_000,
                    stopped,
                )
                .ok()
                .and_then(|(exit, output)| exit.success().then_some(output));
                if !stopped()
                    && let Ok(true) =
                        record_discovery(&mailbox, root.as_deref(), &host, output.as_deref())
                    && let Ok(mut live) = inbox.lock()
                {
                    live.dirty = true;
                    drop(live);
                    crate::wake::raise();
                }
                // A space found vacant at two polls, 5 s apart, goes: its
                // server is stopped (if still empty) and its row leaves the
                // sidebar. A failure is the screen's notice until the space
                // goes or the user acts.
                for vacant in due_vacancies(&mailbox, Instant::now(), &current) {
                    if stopped() {
                        break;
                    }
                    let result = retire_vacant(&mailbox, root.as_deref(), &host, &vacant, &stopper);
                    if let Ok(mut live) = inbox.lock() {
                        if let Err(error) = &result {
                            tracing::warn!(%error, space = %vacant.0, "Herdr 2 space did not stop");
                            live.status = mailbox
                                .lock()
                                .ok()
                                .and_then(|lists| lists.notice.clone())
                                .unwrap_or_default();
                        }
                        live.dirty = true;
                        drop(live);
                        crate::wake::raise();
                    }
                }
                // The active session follows its own core (`status.rs`).
                if !stopped() {
                    woken.wait_until(Instant::now() + DISCOVERY_POLL);
                }
            }
        }))
        .map(|_| DiscoveryPoll {
            stop: stops,
            woken: wakes,
        })
}
