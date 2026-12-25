//! Esc to one Herdr 2 terminal that need not be drawn or focused, for the
//! Inbox and its row swipe. The worker writes to a pane of the drawn tab
//! itself; this file reaches the others, each on a thread of its own:
//!
//! - a terminal of the same session in another tab: attached at the size it
//!   has, so nothing on the computer changes, and left again;
//! - a terminal of another session of the host: `escape.py` over SSH, which
//!   asks the session's socket (never `hc`, which starts a server) and types
//!   only if the core is the one the row was drawn from.
use sheprd_backend::{Backend as _, ClientPaneInputEvent, Role, Size, Terminal as _, TerminalId};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind};
use sheprd_core_client::{CoreBackend, wire::TerminalState};
use std::{
    sync::{Arc, mpsc::SyncSender},
    time::Duration,
};
use yebisu_parity::inbox::AgentKey;

/// How long an attach may take to say which key mode its program set.
const MODES: Duration = Duration::from_millis(500);
/// Longest wait for one read of an attach.
const READ: Duration = Duration::from_millis(20);

/// The Esc key, as a press of the key row sends it.
pub(crate) fn key() -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code: ClientKeyCode::Esc,
        modifiers: 0,
        kind: ClientKeyKind::Press,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}

/// What came of one Esc, by agent.
pub(crate) type Outcome = (AgentKey, crate::Result<()>);

/// Where one Esc's outcome goes. The queue is bounded and never waited for.
/// A reply that is dropped, with a refused command or an ended worker, says
/// that nothing was sent.
pub(crate) struct Reply {
    key: AgentKey,
    outcomes: SyncSender<Outcome>,
    answered: bool,
}

impl Reply {
    pub(crate) fn new(key: AgentKey, outcomes: SyncSender<Outcome>) -> Self {
        Self {
            key,
            outcomes,
            answered: false,
        }
    }

    pub(in crate::core) fn finish(mut self, result: crate::Result<()>) {
        self.answer(result);
    }

    fn answer(&mut self, result: crate::Result<()>) {
        self.answered = true;
        if let Err(error) = &result {
            tracing::warn!(%error, "Herdr 2 Esc");
        }
        let _ = self.outcomes.try_send((self.key.clone(), result));
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if !self.answered {
            self.answer(Err(crate::Error::Ssh(
                "The connection ended; Esc not sent".into(),
            )));
        }
    }
}

fn spawn(
    reply: Reply,
    send: impl FnOnce() -> crate::Result<()> + Send + 'static,
) -> crate::Result<()> {
    std::thread::Builder::new()
        .name("yebisu-core-escape".into())
        .spawn(move || reply.finish(send()))
        .map(drop)
        .map_err(Into::into)
}

/// Sends Esc to `address` of the session `backend` serves, which is in no
/// pane of the drawn tab. The worker calls it and never waits for it.
pub(super) fn undrawn(backend: &CoreBackend, address: String, reply: Reply) {
    let backend = backend.clone();
    if let Err(error) = spawn(reply, move || attached(&backend, &address)) {
        tracing::warn!(%error, "Herdr 2 Esc thread");
    }
}

fn attached(backend: &CoreBackend, address: &str) -> crate::Result<()> {
    let listed = backend.core().get(address)?;
    if listed.state != TerminalState::Live {
        return Err(gone());
    }
    let size = super::screen::wide(Size::new(listed.cols, listed.rows)?)?;
    let mut terminal = backend.attach(&TerminalId::new(address.to_owned())?, size, Role::Active)?;
    // The first paint carries the program's key mode, which Esc is encoded
    // for. A terminal that paints nothing gets the plain byte.
    let deadline = std::time::Instant::now() + MODES;
    let mut painted = false;
    while std::time::Instant::now() < deadline {
        let quiet = terminal.next(READ)?.is_empty();
        if painted && quiet {
            break;
        }
        painted |= !quiet;
    }
    terminal.input(&key())?;
    // Answered after the input, so the detach below cannot overtake it. A
    // refusal is an answer: the program may have ended on Esc.
    match backend.core().get(address) {
        Ok(_) | Err(sheprd_core_client::Error::Refused { .. }) => Ok(()),
        Err(_) => Err(crate::Error::EscUnsure),
    }
}

fn gone() -> crate::Error {
    crate::Error::Ssh("This agent has ended".into())
}

/// A terminal of a session that yebisu is not connected to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Elsewhere {
    pub(crate) session: String,
    pub(crate) core_id: String,
    pub(crate) address: String,
}

/// Types Esc into a terminal of another session of a host. Blocking.
pub(crate) type Escaper = Arc<dyn Fn(&Elsewhere) -> crate::Result<()> + Send + Sync>;

/// Sends Esc to `target` on `host` from a thread of its own.
pub(crate) fn elsewhere(host: &str, target: Elsewhere, reply: Reply) -> crate::Result<()> {
    let escaper = escaper(host);
    spawn(reply, move || escaper(&target))
}

fn escaper(host: &str) -> Escaper {
    #[cfg(test)]
    if let Some(escaper) = registry::get(host) {
        return escaper;
    }
    ssh_escaper(host)
}

#[cfg(test)]
pub(crate) use registry::set as set_test_escaper;

#[cfg(test)]
mod registry {
    use super::Escaper;
    use std::{
        collections::BTreeMap,
        sync::{Mutex, MutexGuard, PoisonError},
    };

    /// Tests share the fixture's host name: one at a time has its escaper.
    static TURN: Mutex<()> = Mutex::new(());

    static ESCAPERS: Mutex<BTreeMap<String, Escaper>> = Mutex::new(BTreeMap::new());

    pub(crate) fn set(host: &str, escaper: Escaper) -> MutexGuard<'static, ()> {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let mut escapers = ESCAPERS.lock().unwrap_or_else(PoisonError::into_inner);
        escapers.insert(host.to_owned(), escaper);
        turn
    }

    pub(super) fn get(host: &str) -> Option<Escaper> {
        let escapers = ESCAPERS.lock().unwrap_or_else(PoisonError::into_inner);
        escapers.get(host).cloned()
    }
}

#[cfg(target_os = "ios")]
fn ssh_escaper(host: &str) -> Escaper {
    let host = host.to_owned();
    Arc::new(move |target| {
        let command = command(target)?;
        let (exit, output) =
            super::remote::run_ssh_command(&host, &command, Duration::from_secs(5), 4096, || false)
                .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        result(exit.code(), &output)
    })
}

#[cfg(not(target_os = "ios"))]
fn ssh_escaper(_host: &str) -> Escaper {
    Arc::new(|_| Err(crate::Error::Ssh("SSH unavailable on this host".into())))
}

/// Exit statuses of `escape.py` (see its header).
const OTHER_CORE: i32 = 3;
const NOT_LIVE: i32 = 4;
const NO_PYTHON: i32 = 6;
const UNSURE: i32 = 7;

/// What the exit status and output of `command` mean.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(super) fn result(code: Option<i32>, output: &[u8]) -> crate::Result<()> {
    match code {
        Some(0) => Ok(()),
        Some(OTHER_CORE) => Err(crate::Error::Ssh(
            "Herdr 2 session changed; try its refreshed row".into(),
        )),
        Some(NOT_LIVE) => Err(gone()),
        Some(UNSURE) => Err(crate::Error::EscUnsure),
        Some(NO_PYTHON) => Err(crate::Error::Ssh("python3 is needed on the host".into())),
        _ => {
            let said = String::from_utf8_lossy(output);
            let said = crate::shell::herdr2_frame::session::one_line(&said);
            Err(crate::Error::Ssh(format!("Esc was not sent: {said}")))
        }
    }
}

/// The remote POSIX command: `escape.py` on the host's own Python.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(super) fn command(target: &Elsewhere) -> crate::Result<String> {
    // Validates the session name the way the connect command does.
    sheprd_client::core_connect_command(&target.session)
        .map_err(|error| crate::Error::Ssh(error.to_string()))?;
    let plain = |text: &str, more: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    if !plain(&target.core_id, "-") || !plain(&target.address, "-_./") {
        return Err(crate::Error::Ssh(
            "Herdr 2 terminal address is unusable".into(),
        ));
    }
    let session = target.session.replace('\'', r"'\''");
    Ok(format!(
        r#"if ! command -v python3 >/dev/null 2>&1; then
    echo 'python3 is needed'
    exit {NO_PYTHON}
fi
exec python3 -I - '{session}' '{id}' '{address}' <<'YEBISU_CORE_ESCAPE'
{script}
YEBISU_CORE_ESCAPE
"#,
        id = target.core_id,
        address = target.address,
        script = include_str!("../shell/herdr2_frame/escape.py"),
    ))
}

#[cfg(test)]
#[path = "escape_tests.rs"]
mod tests;
