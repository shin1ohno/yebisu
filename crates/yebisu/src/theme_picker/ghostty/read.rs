//! One read of the connected host's Ghostty colours, started only by a tap.
//! It uses the app's pinned SSH client on a background thread, so it is the
//! same for Herdr 1, Herdr 2 and an ET connection. One read at a time; an
//! answer counts only for the connection that asked.
use super::{Colours, Error, HostTheme, Imported};
use crate::{app::Smoke, terminal_view::TerminalView, theme::Theme, theme_picker::Palette};
use gpui::Context;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Only these two compiled-in texts reach the host's shell.
#[cfg(any(target_os = "ios", test))]
pub(super) const READER: &str = include_str!("reader.sh");
#[cfg(any(target_os = "ios", test))]
pub(super) const FILTER: &str = include_str!("reader.awk");

#[cfg(target_os = "ios")]
const TIMEOUT: Duration = Duration::from_secs(8);
/// When the row gives up on a worker that did not report its own timeout.
/// Longer than `TIMEOUT`, which grows with each jump host.
const GIVE_UP: Duration = Duration::from_secs(45);

type Reader = Arc<dyn Fn(&str, &AtomicBool) -> Result<Colours, Error> + Send + Sync>;

struct Pending {
    target: String,
    generation: u64,
    /// The host's shown name when the row was tapped.
    host: String,
    deadline: Instant,
    /// Set for a read whose answer nobody waits for any more. Its thread
    /// still holds the only slot until it returns.
    stop: Arc<AtomicBool>,
    receive: mpsc::Receiver<Result<Colours, Error>>,
}

impl Pending {
    fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }

    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn current(&self, terminal: &TerminalView) -> bool {
        connected(terminal)
            && self.target == terminal.reconnect.target
            && self.generation == terminal.link.generation
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) struct Import {
    pub(super) reader: Reader,
    pending: Option<Pending>,
    /// Why the last read brought nothing, for the target it was made for.
    failure: Option<(String, String)>,
}

impl Default for Import {
    fn default() -> Self {
        Self {
            reader: Arc::new(read),
            pending: None,
            failure: None,
        }
    }
}

/// What the row offers now.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Offer {
    Disconnected,
    Reading,
    /// A cancelled read still holds the slot.
    Ending,
    Ready,
}

pub(super) fn connected(terminal: &TerminalView) -> bool {
    terminal.live.connected
        && !terminal.reconnect.suspended
        && !terminal.reconnect.target.is_empty()
}

impl Import {
    pub(super) fn offer(&self, terminal: &TerminalView) -> Offer {
        match &self.pending {
            _ if !connected(terminal) => Offer::Disconnected,
            Some(pending) if pending.cancelled() || !pending.current(terminal) => Offer::Ending,
            Some(_) => Offer::Reading,
            None => Offer::Ready,
        }
    }

    pub(super) fn failure(&self, target: &str) -> Option<&str> {
        self.failure
            .as_ref()
            .filter(|(failed, _)| failed == target)
            .map(|(_, message)| message.as_str())
    }

    /// Another choice was made: a read still under way must not replace it.
    pub(crate) fn cancel(&mut self) {
        self.failure = None;
        if let Some(pending) = &self.pending {
            pending.cancel();
        }
    }

    /// The finished read of this very connection, if there is one. The flag
    /// says whether the row changed.
    fn poll(&mut self, terminal: &TerminalView) -> (Option<Imported>, bool) {
        let Some(pending) = &self.pending else {
            return (None, false);
        };
        let mut changed = false;
        if !pending.cancelled() && !pending.current(terminal) {
            pending.cancel();
            changed = true;
        }
        let answer = match pending.receive.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Disconnected) => Err(Error::Failed),
            Err(mpsc::TryRecvError::Empty) => {
                if !pending.cancelled() && Instant::now() >= pending.deadline {
                    pending.cancel();
                    changed = true;
                    self.failure = Some((
                        pending.target.clone(),
                        Error::Timeout.message(&pending.host),
                    ));
                }
                return (None, changed);
            }
        };
        let wanted = !pending.cancelled();
        let Some(pending) = self.pending.take().filter(|_| wanted) else {
            return (None, true);
        };
        match answer {
            Ok(colours) => (Some(Imported::new(&pending.host, colours)), true),
            Err(error) => {
                self.failure = Some((pending.target.clone(), error.message(&pending.host)));
                (None, true)
            }
        }
    }
}

impl Smoke {
    /// The tap on "Use Ghostty colours from …": the only start of a read.
    pub(crate) fn import_ghostty_theme(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_none() || self.ghostty_import.offer(&self.terminal) != Offer::Ready {
            return;
        }
        let target = self.terminal.reconnect.target.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (send, receive) = mpsc::sync_channel(1);
        let (reader, cancelled) = (self.ghostty_import.reader.clone(), stop.clone());
        self.ghostty_import.failure = None;
        self.ghostty_import.pending = Some(Pending {
            generation: self.terminal.link.generation,
            host: self.setup.host_name(&target).display().to_owned(),
            deadline: Instant::now() + GIVE_UP,
            stop,
            receive,
            target: target.clone(),
        });
        cx.background_executor()
            .spawn(async move {
                let _ = send.try_send(reader(&target, &cancelled));
            })
            .detach();
        cx.notify();
    }

    /// Called with the settings poll, before it reads the live values.
    pub(crate) fn poll_ghostty_theme(&mut self, cx: &mut Context<Self>) {
        let (imported, changed) = self.ghostty_import.poll(&self.terminal);
        if let Some(imported) = imported {
            self.select_host_theme(
                HostTheme {
                    selected: true,
                    palette: Some(Arc::new(imported)),
                },
                cx,
            );
        }
        if changed {
            cx.notify();
        }
    }

    /// The tap on "Ghostty (…)": the palette already kept on the iPad.
    pub(crate) fn choose_ghostty_theme(&mut self, cx: &mut Context<Self>) {
        self.ghostty_import.cancel();
        let kept = HostTheme {
            selected: true,
            palette: self.host_theme.palette.clone(),
        };
        self.select_host_theme(kept, cx);
    }

    fn select_host_theme(&mut self, chosen: HostTheme, cx: &mut Context<Self>) {
        if chosen.active().is_none() {
            return;
        }
        self.host_theme = chosen;
        let values = self.settings_values();
        if let Some(host) = &mut self.settings {
            host.edit(values);
            host.flush();
        }
        self.observation
            .record(serde_json::json!({"kind":"theme-selected", "theme":self.theme_key()}));
        cx.notify();
    }

    /// The colours the terminal is drawn with.
    pub(crate) fn terminal_theme(&self) -> Theme {
        self.host_theme
            .theme()
            .unwrap_or_else(|| Theme::chosen(self.local_theme, self.look.imported.as_deref()))
    }

    pub(crate) fn theme_key(&self) -> &'static str {
        if self.host_theme.active().is_some() {
            "ghostty"
        } else {
            self.local_theme.key()
        }
    }

    /// Whether `palette`, built in or imported, is the choice in use.
    pub(crate) fn uses_palette(&self, palette: Palette) -> bool {
        self.host_theme.active().is_none() && self.local_theme == palette
    }
}

/// The whole command: only compiled-in text, on one line. A login shell of
/// the csh family ends a quoted text at a line break and would run the rest
/// of the script line by line as its own commands.
#[cfg(any(target_os = "ios", test))]
pub(super) fn command() -> String {
    format!(
        "exec /bin/sh -c 'eval \"$(printf \"$1\")\"' yebisu-ghostty '{}' '{}'",
        printf_format(READER),
        printf_format(FILTER)
    )
}

/// `text` as a `printf` format that prints it, without what a login shell may
/// change inside single quotes: line breaks, csh's `!` and fish's `\\`.
#[cfg(any(target_os = "ios", test))]
fn printf_format(text: &str) -> String {
    text.replace('\\', "\\134")
        .replace('%', "%%")
        .replace('!', "\\041")
        .replace('\n', "\\n")
}

/// The reader's fixed exit table (reader.sh).
#[cfg(any(target_os = "ios", test))]
pub(super) fn answer(status: Option<i32>, reply: &[u8]) -> Result<Colours, Error> {
    match status {
        Some(0) => super::parse(reply),
        Some(44) => Err(Error::Missing),
        Some(45 | 48) => Err(Error::TooLarge),
        Some(46) => Err(Error::Denied),
        Some(47) => Err(Error::ThemeMissing),
        _ => Err(Error::Failed),
    }
}

#[cfg(target_os = "ios")]
fn read(target: &str, cancelled: &AtomicBool) -> Result<Colours, Error> {
    use sheprd_client::ssh;
    #[cfg(target_abi = "sim")]
    if std::env::var_os("YEBISU_TERMINAL_QA").is_some()
        || std::env::var_os("YEBISU_CORE_QA").is_some()
    {
        return std::env::var("YEBISU_GHOSTTY_QA")
            .map_err(|_| Error::Failed)
            .and_then(|reply| super::parse(reply.as_bytes()));
    }
    let (status, reply) = sheprd_client::run_ssh_command(
        target,
        &command(),
        TIMEOUT,
        super::parse::MAX_REPLY as u64,
        || cancelled.load(Ordering::Acquire),
    )
    .map_err(|error| match error {
        sheprd_client::Error::Ssh(ssh::Error::Timeout) => Error::Timeout,
        sheprd_client::Error::Ssh(ssh::Error::OutputLimit) => Error::TooLarge,
        _ => Error::Failed,
    })?;
    answer(status.code(), &reply)
}

#[cfg(not(target_os = "ios"))]
fn read(_: &str, _: &AtomicBool) -> Result<Colours, Error> {
    Err(Error::Failed)
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
