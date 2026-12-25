//! Background Herdr 2 space discovery script and polling thread.
#[cfg(target_os = "ios")]
use super::poll;
use super::remote_env;
#[cfg(all(target_os = "ios", not(test)))]
use super::{
    Live, SessionList, discovery_feed, due_vacancies, record_discovery, retire_vacant, vacate,
};
#[cfg(target_os = "ios")]
use std::collections::BTreeSet;
#[cfg(all(target_os = "ios", not(test)))]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// The script that lists the host's spaces, once, or with `follow` every 5 s
/// for as long as its connection lasts (`discovery_feed.rs`). It queries the
/// existing daemon sockets: `hc connect` and `hc ls` may start a core, which is
/// only appropriate for an explicit user connection.
pub(super) fn script(follow: bool) -> String {
    // Standard input is the program, so the connection's is handed over as 3.
    let (python, names) = if follow {
        (
            " follow 3<&0",
            "while printf '\\n\"next\"\\n' && sleep 5; do yebisu_names; done 2>/dev/null\n",
        )
    } else {
        ("", "")
    };
    remote_env::prepare(&format!(
        r#"if [ -n "$yebisu_python" ]; then
    exec "$yebisu_python" -I -{python} <<'YEBISU_CORE_DISCOVERY'
{program}
YEBISU_CORE_DISCOVERY
fi
# A list that ends without an empty name was cut short (`poll.rs`).
yebisu_names() {{
    printf '\000'
    for session in "${{XDG_STATE_HOME:-$HOME/.local/state}}/herdr-core/"*; do
        [ -d "$session" ] && printf '%s\000' "${{session##*/}}"
    done
    printf '\000'
}}
yebisu_names
{names}exit 0
"#,
        program = include_str!("../shell/herdr2_frame/discover.py"),
    ))
}

/// `discover.py` keeps its list under this.
#[cfg(target_os = "ios")]
const OUTPUT_LIMIT: u64 = 48_000;

/// From the connect to the list. The first python3 on a Mac looks for itself in
/// Xcode, which can take 5 s, and a launch asks before anything else has.
#[cfg(target_os = "ios")]
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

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
    let timeout = remote_env::with_shell(TIMEOUT);
    let (exit, output) =
        super::remote::run_ssh_command(host, &script(false), timeout, OUTPUT_LIMIT, || false)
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

    let mut answers = join(&host)?;
    let stopper = vacate::stopper(&host);
    thread::Builder::new()
        .name("yebisu-core-discovery".into())
        .spawn(move || {
            let stopped = || stop.load(Ordering::Acquire);
            while !stopped() {
                let Some(output) = answers.next(Duration::from_millis(100)) else {
                    continue;
                };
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
            }
        })
        .map(drop)
}

/// The feeds of this app's hosts.
#[cfg(all(target_os = "ios", not(test)))]
static FEEDS: discovery_feed::Feeds = discovery_feed::Feeds::new();

/// This session's place at `host`'s feed, whose worker starts with the first.
#[cfg(all(target_os = "ios", not(test)))]
fn join(host: &str) -> std::io::Result<discovery_feed::Reader> {
    FEEDS.join(host, |feed| {
        let host = host.to_owned();
        std::thread::Builder::new()
            .name("yebisu-core-feed".into())
            .spawn(move || {
                let trust = || crate::host_settings::authority::owner().revisions().ok();
                discovery_feed::run(&feed, &discovery_feed::SystemClock, trust, || {
                    let opened = super::remote::open(&host, &script(true));
                    opened
                        .inspect_err(|error| tracing::warn!(%error, "Herdr 2 discovery"))
                        .ok()
                });
            })
            .map(drop)
    })
}
