//! Background Herdr 2 space discovery script and polling thread.
#[cfg(target_os = "ios")]
use super::poll;
#[cfg(all(target_os = "ios", not(test)))]
use super::{Live, SessionList, due_vacancies, record_discovery, retire_vacant, vacate};
#[cfg(target_os = "ios")]
use std::collections::BTreeSet;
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
# A list that ends without an empty name was cut short (`poll.rs`).
printf '\000'
for session in "${XDG_STATE_HOME:-$HOME/.local/state}/herdr-core/"*; do
    [ -d "$session" ] && printf '%s\000' "${session##*/}"
done
printf '\000'
exit 0
"#,
);

/// `discover.py` keeps its list under this.
#[cfg(target_os = "ios")]
const OUTPUT_LIMIT: u64 = 48_000;

/// The spaces `host` lists, by the discovery poll's own query (it never
/// starts a server). Used before reopening a saved space at launch: `wanted`
/// missing from a list that was cut short is an error, not a space gone.
#[cfg(target_os = "ios")]
pub(crate) fn probe_spaces(host: &str, wanted: Option<&str>) -> crate::Result<BTreeSet<String>> {
    poll::find_spaces(&output(host)?, wanted)
}

/// The spaces of `host` whose server answers now, by the same query; used
/// before every dial `launch_restore/auto_connect.rs` makes.
#[cfg(target_os = "ios")]
pub(crate) fn probe_running_spaces(host: &str) -> crate::Result<BTreeSet<String>> {
    Ok(poll::running_spaces(&output(host)?))
}

#[cfg(target_os = "ios")]
fn output(host: &str) -> crate::Result<Vec<u8>> {
    use crate::shell::hosts_sheet::{connect_error, stored_chain};
    let timeout = std::time::Duration::from_secs(3);
    let (exit, output) =
        super::remote::run_ssh_command(host, DISCOVER, timeout, OUTPUT_LIMIT, || false)
            .map_err(|error| connect_error(error, &stored_chain(host), host))?;
    if !exit.success() {
        return Err(crate::Error::Ssh(
            "Herdr 2 space listing did not finish".into(),
        ));
    }
    Ok(output)
}

#[cfg(all(target_os = "ios", not(test)))]
pub(super) fn start_discovery(
    (host, current): (String, String),
    root: Option<std::path::PathBuf>,
    mailbox: SessionList,
    inbox: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    use std::{thread, time::Duration};

    let stopper = vacate::stopper(&host);
    thread::Builder::new()
        .name("yebisu-core-discovery".into())
        .spawn(move || {
            let stopped = || stop.load(Ordering::Acquire);
            while !stopped() {
                let output = crate::core::remote::run_ssh_command(
                    &host,
                    DISCOVER,
                    Duration::from_secs(3),
                    OUTPUT_LIMIT,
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
                }
                // A space found vacant at two polls, 5 s apart, goes: its
                // server is stopped (if still empty) and its row leaves the
                // sidebar. A failure is the screen's notice until the space
                // goes or the user acts.
                for vacant in due_vacancies(&mailbox, std::time::Instant::now(), &current) {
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
                    }
                }
                // The active session still uses its own one-second listing.
                for _ in 0..50 {
                    if stopped() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .map(drop)
}
