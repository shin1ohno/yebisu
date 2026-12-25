//! Read the selected connection's Herdr config using the existing pinned SSH transport.
use super::{DEFAULTS, Fallback, MAX_BYTES, Mode, Prefix, Profile, Route, Rules, matches, ui_key};
use crate::{
    app::Smoke, live::Live, settings_pages::Page, setup::Setup, terminal_view::TerminalView,
};
use gpui::{Context, KeyDownEvent, Keystroke};
use sheprd_commands::Command;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

// Only the remote shell expands its environment. No data from the config,
// target, or UI is interpolated into the SSH command. A regular-file check
// avoids opening an existing FIFO or device. The extra byte detects overflow.
#[cfg(any(target_os = "ios", test))]
pub(crate) const READ_CONFIG: &str = r#"exec /bin/sh -c '
case "$XDG_CONFIG_HOME" in
    /*) config_home="$XDG_CONFIG_HOME" ;;
    *)
        case "$HOME" in /*) ;; *) exit 46 ;; esac
        config_home="$HOME/.config"
        ;;
esac
path="$config_home/herdr/config.toml"
if [ ! -e "$path" ]; then exit 44; fi
if [ ! -f "$path" ]; then exit 45; fi
if [ ! -r "$path" ]; then exit 46; fi
exec /usr/bin/head -c 65537 "$path"
'"#;

const TIMEOUT: Duration = Duration::from_secs(5);

struct Pending {
    deadline: Instant,
    stop: Arc<AtomicBool>,
    receive: mpsc::Receiver<Result<Profile, Fallback>>,
}

impl Pending {
    fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Connection {
    inbox: Weak<Mutex<Live>>,
    target: String,
}

impl Connection {
    fn matches(&self, terminal: &TerminalView) -> bool {
        connected(terminal)
            && self.target == terminal.reconnect.target
            && self.inbox.ptr_eq(&Arc::downgrade(&terminal.link.inbox))
    }
}

fn connected(terminal: &TerminalView) -> bool {
    terminal.live.connected
        && !terminal.reconnect.suspended
        && !terminal.reconnect.target.is_empty()
}

/// The user's choices for the host's keys (Settings › Shortcuts).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Style {
    /// Moves repeat for a moment without the prefix.
    pub(crate) repeat: bool,
    /// Vim gets the pane moves the host binds without the prefix.
    pub(crate) vim_moves: bool,
}

/// Whether the focused terminal runs Vim, from the last list of a Herdr 2
/// core. Herdr 1 does not say what a pane runs.
fn runs_vim(terminal: &TerminalView) -> bool {
    let Some(core) = &terminal.core else {
        return false;
    };
    crate::actions::current_core_session(terminal)
        .and_then(|session| {
            let tab = session.tabs.into_iter().find(|tab| tab.active)?;
            tab.panes.get(tab.focused_pane).cloned()
        })
        .is_some_and(|address| core.runs_vim(&address))
}

#[derive(Default)]
pub(crate) struct HostKeys {
    connection: Option<Connection>,
    pending: Option<Pending>,
    result: Option<Result<Profile, Fallback>>,
    prefix: Prefix,
    press_owner: Option<(u64, u64, u64)>,
    /// The key that `prefix` waits after was pressed on a compact window's
    /// row while the terminal had no focus.
    unfocused: bool,
}

impl HostKeys {
    fn current(&self, terminal: &TerminalView) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|c| c.matches(terminal))
    }

    fn profile(&self, terminal: &TerminalView) -> &Profile {
        if self.current(terminal)
            && let Some(Ok(profile)) = &self.result
        {
            profile
        } else {
            &DEFAULTS
        }
    }

    /// The bindings in force: the host's, or Herdr's own without them.
    pub(super) fn effective(&self, terminal: &TerminalView, server: bool) -> &Profile {
        if server {
            self.profile(terminal)
        } else {
            &DEFAULTS
        }
    }

    pub(crate) fn prefix_row(&self, terminal: &TerminalView, setup: &Setup) -> (String, String) {
        let profile = self.profile(terminal);
        let key = profile
            .prefixes
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let current = self.current(terminal);
        let reason = match (current, &self.result) {
            (false, _) if connected(terminal) => Some(Fallback::Loading),
            (false, _) => Some(Fallback::Disconnected),
            (true, None) => Some(Fallback::Loading),
            (true, Some(Err(reason))) => Some(*reason),
            (true, Some(Ok(profile))) => profile.fallback,
        };
        let host = setup.host_name(&terminal.reconnect.target);
        let detail = if let Some(reason) = reason {
            if connected(terminal) {
                format!(
                    "{}. Using Herdr's default. {}",
                    host.display(),
                    reason.reason()
                )
            } else {
                format!("Using Herdr's default. {}", reason.reason())
            }
        } else {
            format!(
                "From {}’s Herdr config ([keys].prefix). To change it, edit that file on the host.",
                host.display()
            )
        };
        (key, detail)
    }

    pub(crate) fn shortcut_notice(
        &self,
        terminal: &TerminalView,
        server: bool,
    ) -> Option<&'static str> {
        if !connected(terminal) {
            return Some("No connected host");
        }
        match self.result.as_ref().filter(|_| self.current(terminal)) {
            None => Some("Reading host keybindings · Using default keys"),
            Some(Err(_)) => Some("Host keybindings unavailable · Using default keys"),
            Some(Ok(profile)) if profile.fallback.is_some() => Some("Using default prefix ctrl+b"),
            Some(Ok(_)) if !server => Some("Using default chords"),
            Some(Ok(_)) => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_config(&mut self, terminal: &TerminalView, config: &str) {
        self.connection = Some(Connection {
            inbox: Arc::downgrade(&terminal.link.inbox),
            target: terminal.reconnect.target.clone(),
        });
        self.result = Some(Profile::from_file(Ok(config.as_bytes())));
    }

    pub(crate) fn labels(
        &self,
        terminal: &TerminalView,
        server: bool,
        command: Command,
    ) -> Vec<String> {
        if !connected(terminal) {
            return Vec::new();
        }
        let prefixes = self.profile(terminal);
        let profile = self.effective(terminal, server);
        let mut labels = Vec::new();
        for binding in profile
            .bindings
            .iter()
            .filter(|binding| binding.command == command)
        {
            let key = ui_key(&binding.key);
            if profile.command(&key, binding.prefixed) != Some(command) {
                continue;
            }
            if binding.prefixed {
                for (prefix, label) in &prefixes.prefixes {
                    let prefix = ui_key(prefix);
                    if !matches(&prefix, &key) {
                        labels.push(format!("{label} {}", binding.label));
                    }
                }
            } else if !prefixes.prefix(&key) {
                labels.push(binding.label.clone());
            }
        }
        labels
    }

    pub(crate) fn clear_press(&mut self) {
        self.prefix.clear();
        self.press_owner = None;
        self.unfocused = false;
    }

    /// Whether the key that `route` had last came without the focus.
    pub(crate) fn waits_unfocused(&mut self, unfocused: bool) {
        self.unfocused = unfocused;
    }

    /// The next key may come without the focus, as the last one did.
    pub(super) fn is_unfocused(&self) -> bool {
        self.unfocused
    }

    /// Who a prefix belongs to: any change ends it.
    fn owner(terminal: &TerminalView, selection: u64) -> (u64, u64, u64) {
        (
            selection,
            terminal.link.generation,
            terminal.input.retirement_revision(),
        )
    }

    fn owned_by(&self, owner: (u64, u64, u64)) -> bool {
        // The command a mode just ran may itself have retired text.
        match (self.press_owner, self.prefix.mode) {
            (Some(last), Some(_)) => (last.0, last.1) == (owner.0, owner.1),
            (last, _) => last == Some(owner),
        }
    }

    /// Ends a prefix or a mode that no key can go on with: the terminal does
    /// not have the keys (`here`), or it is another one. Without this a
    /// resize mode would wait for the user's return, and the status bar would
    /// name a key that does something else by now.
    pub(crate) fn settle(&mut self, terminal: &TerminalView, selection: u64, here: bool) {
        if (self.prefix.armed.is_some() || self.prefix.mode.is_some())
            && !(here && connected(terminal) && self.owned_by(Self::owner(terminal, selection)))
        {
            self.clear_press();
        }
    }

    /// The host's first Herdr prefix (its `[keys].prefix`, or Herdr's
    /// default while that is unknown), for the keyboard bar's prefix entry.
    pub(crate) fn prefix_keystroke(&self, terminal: &TerminalView) -> Option<Keystroke> {
        self.profile(terminal)
            .prefixes
            .first()
            .map(|(keystroke, _)| keystroke.clone())
    }

    /// A prefix waits for its second key, or one used just before keeps
    /// some keys for itself.
    pub(crate) fn armed(&self) -> bool {
        self.prefix.armed.is_some()
            || match self.prefix.mode {
                Some(Mode::Repeat(until)) => Instant::now() < until,
                Some(Mode::Resize) => true,
                None => false,
            }
    }

    /// The time until which moves repeat, if that is why `armed`.
    pub(crate) fn repeating(&self) -> Option<Instant> {
        match self.prefix.mode {
            Some(Mode::Repeat(until)) => Some(until),
            _ => None,
        }
    }

    /// What the status bar says while the next key is the app's.
    pub(crate) fn waiting_label(&self, terminal: &TerminalView) -> Option<String> {
        if !self.armed() {
            return None;
        }
        if self.prefix.mode == Some(Mode::Resize) {
            return Some("Resize: h j k l · Esc".into());
        }
        let prefixes = &self.profile(terminal).prefixes;
        let label = match &self.prefix.armed {
            Some(armed) => prefixes.iter().find(|(prefix, _)| matches(prefix, armed)),
            None => prefixes.first(),
        };
        label.map(|(_, label)| format!("{label} …"))
    }

    pub(crate) fn route(
        &mut self,
        terminal: &TerminalView,
        selection: u64,
        enabled: bool,
        server: bool,
        style: Style,
        event: &KeyDownEvent,
    ) -> Route {
        let now = Instant::now();
        self.unfocused = false;
        // A repeat faster than the host's answer to the last one is still
        // the app's: typed, it would reach whichever pane comes next.
        if !enabled
            && terminal.navigating.is_some()
            && connected(terminal)
            && !event.is_held
            && self
                .prefix
                .stays(self.keys(terminal, server), &event.keystroke, now)
                .is_some()
        {
            return Route::Consume(None);
        }
        if !enabled || !connected(terminal) {
            self.clear_press();
            return Route::Native;
        }
        let current = self.current(terminal);
        let owner = Self::owner(terminal, selection);
        if !self.owned_by(owner) {
            self.prefix.clear();
        }
        self.press_owner = Some(owner);
        let prefixes = if current && let Some(Ok(profile)) = &self.result {
            profile
        } else {
            &DEFAULTS
        };
        let profile = if server { prefixes } else { &DEFAULTS };
        let rules = Rules {
            now,
            repeat: style.repeat,
            program_moves: &|| style.vim_moves && runs_vim(terminal),
        };
        self.prefix
            .route_by(profile, prefixes, &event.keystroke, event.is_held, &rules)
    }

    fn keys(&self, terminal: &TerminalView, server: bool) -> &Profile {
        if server {
            self.profile(terminal)
        } else {
            &DEFAULTS
        }
    }

    fn poll(&mut self, terminal: &TerminalView, needed: bool, cx: &mut Context<Smoke>) {
        if !self.current(terminal) && self.connection.take().is_some() {
            if let Some(pending) = &self.pending {
                pending.cancel();
            }
            self.result = None;
            self.clear_press();
            cx.notify();
        }
        if let Some(pending) = &self.pending {
            let result = match pending.receive.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(Fallback::ReadFailed)),
            };
            let timed_out = Instant::now() >= pending.deadline;
            if timed_out {
                pending.cancel();
            }
            // A cancelled read still occupies the only slot until its thread
            // returns, including when SSH is waiting on the local Keychain.
            if result.is_some() {
                self.pending = None;
            }
            if self.connection.is_some() && self.result.is_none() {
                self.result = if timed_out {
                    Some(Err(Fallback::Timeout))
                } else {
                    result
                };
                if self.result.is_some() {
                    self.clear_press();
                    cx.notify();
                }
            }
        }
        if needed && connected(terminal) && self.connection.is_none() && self.pending.is_none() {
            let target = terminal.reconnect.target.clone();
            self.pending = Some(start(target.clone(), cx));
            self.connection = Some(Connection {
                inbox: Arc::downgrade(&terminal.link.inbox),
                target,
            });
            cx.notify();
        }
    }
}

impl Smoke {
    pub(crate) fn poll_host_keys(&mut self, cx: &mut Context<Self>) {
        let needed = self.actions.herdr_prefix
            || self.settings_modal && matches!(self.settings_page, Page::Input | Page::Keyboard);
        self.actions.host_keys.poll(&self.terminal, needed, cx);
    }
}

fn start(target: String, cx: &mut Context<Smoke>) -> Pending {
    let deadline = Instant::now() + TIMEOUT;
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let (send, receive) = mpsc::sync_channel(1);
    cx.background_executor()
        .spawn(async move {
            let result = read(&target, &cancelled);
            let _ = send.try_send(result);
        })
        .detach();
    Pending {
        deadline,
        stop,
        receive,
    }
}

#[cfg(target_os = "ios")]
fn read(target: &str, cancelled: &AtomicBool) -> Result<Profile, Fallback> {
    use sheprd_client::{Error, ssh};
    // The demo's computers have no key settings of their own.
    if crate::shell::demo::is(target) {
        return Err(Fallback::MissingFile);
    }
    #[cfg(target_abi = "sim")]
    if std::env::var_os("YEBISU_TERMINAL_QA").is_some()
        || std::env::var_os("YEBISU_CORE_QA").is_some()
    {
        return match std::env::var("YEBISU_HERDR_KEYS_QA") {
            Ok(config) => Profile::from_file(Ok(config.as_bytes())),
            Err(_) => Err(Fallback::Unavailable),
        };
    }
    let (status, output) = crate::core::remote::run_ssh_command(
        target,
        READ_CONFIG,
        TIMEOUT,
        MAX_BYTES as u64 + 1,
        || cancelled.load(Ordering::Acquire),
    )
    .map_err(|error| match error {
        Error::Ssh(ssh::Error::Timeout) => Fallback::Timeout,
        Error::Ssh(ssh::Error::OutputLimit) => Fallback::TooLarge,
        _ => Fallback::ReadFailed,
    })?;
    Profile::from_file(match status.code() {
        Some(0) => Ok(&output),
        Some(44) => Err(Fallback::MissingFile),
        Some(45) => Err(Fallback::NotRegular),
        Some(46) => Err(Fallback::PermissionDenied),
        _ => Err(Fallback::ReadFailed),
    })
}

#[cfg(not(target_os = "ios"))]
fn read(_: &str, _: &AtomicBool) -> Result<Profile, Fallback> {
    Err(Fallback::Unavailable)
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
