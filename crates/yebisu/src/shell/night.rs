//! The night screens: Night Report, Search Everything and the player of one
//! recording (docs/night-replay.md, "iPad"). They are drawn in place of the
//! terminal, never over it: `render_terminal` does not run while one is open,
//! so nothing measures the terminal's canvas and no host is sent a new size,
//! also when the search field's keyboard takes half of the window. Keys belong
//! to the screen (`KeyOwner::Night`, footer/keys.rs).
//!
//! Report and search keep their state after they close, and a recording opens
//! above the one it came from, so going back finds the list where it was.
mod aside;
mod aside_view;
mod cover;
#[cfg(test)]
pub(crate) mod fake;
mod feed;
pub(crate) mod field;
mod lanes;
mod names;
mod parts;
pub(crate) mod period;
mod player;
mod player_view;
mod report;
mod report_view;
mod scrub;
mod search;
mod search_view;
mod stage;
mod status;
mod task_view;
mod text;
mod timeline;
mod told;
mod words;

use crate::{app::Smoke, recordings::State};
use gpui::{Context, FocusHandle, Keystroke, Subscription, Task, Window};
use sheprd_commands::Command;
use std::{cell::Cell, rc::Rc, sync::Arc, time::SystemTime};
use yebisu_recall::model::Moment;

/// Between two events of one shortcut that is held down, at most.
const HELD: std::time::Duration = std::time::Duration::from_millis(700);

/// What opens from the menu, the palette and the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Report,
    Search,
}

impl Screen {
    pub(crate) const ALL: [Self; 2] = [Self::Report, Self::Search];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Report => "Night Report",
            Self::Search => "Search Everything",
        }
    }

    /// Its keys as the palette and Settings show them.
    pub(crate) fn keys(self) -> &'static str {
        match self {
            Self::Report => "⌘⇧R",
            Self::Search => "⌘⇧F",
        }
    }

    /// The upstream command whose place it takes in the palette
    /// (`actions::LOCAL`).
    pub(crate) fn for_command(command: Command) -> Option<Self> {
        match command {
            Command::DevicesOverview => Some(Self::Report),
            Command::NotificationHistory => Some(Self::Search),
            _ => None,
        }
    }

    fn for_key(key: &Keystroke) -> Option<Self> {
        let modifiers = &key.modifiers;
        if !(modifiers.platform && modifiers.shift)
            || modifiers.control
            || modifiers.alt
            || modifiers.function
        {
            return None;
        }
        // UIKit reports the letter as typed, large or small.
        match key.key.as_str() {
            "r" | "R" => Some(Self::Report),
            "f" | "F" => Some(Self::Search),
            _ => None,
        }
    }
}

/// A recording above the report or the search.
enum Above {
    Player(Box<player::PlayerView>),
    Text(Box<text::TextView>),
}

#[derive(Default)]
pub(crate) struct NightState {
    /// Set exactly while a night screen is on the screen.
    open: Option<Screen>,
    above: Option<Above>,
    focus: Option<FocusHandle>,
    keys: Option<Subscription>,
    /// Waits for the workers' news, so that a hit need not wait for the poll.
    news: Option<Task<()>>,
    pub(crate) feed: feed::Feed,
    state: Arc<State>,
    diary: period::Diary,
    /// The shortcut that came last, until its key is let go.
    pressed: Option<(Screen, std::time::Instant)>,
    /// Set by a touch or a key anywhere in the app until the next poll.
    used: Rc<Cell<bool>>,
    report: report::ReportView,
    search: search::SearchView,
    /// Draws the recorded screens.
    stage: stage::Stage,
    zone: words::Zone,
    #[cfg(test)]
    now: Option<Moment>,
}

impl std::fmt::Debug for NightState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NightState")
            .field("open", &self.open)
            .field("above", &self.above.is_some())
            .finish_non_exhaustive()
    }
}

impl NightState {
    /// This iPad's clock.
    fn now(&self) -> Moment {
        #[cfg(test)]
        if let Some(now) = self.now {
            return now;
        }
        let since = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        Moment(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
    }

    /// `qa.state`'s `night`: null while closed.
    fn qa_state(&self) -> serde_json::Value {
        let Some(screen) = self.open else {
            return serde_json::Value::Null;
        };
        let player = self.player();
        serde_json::json!({
            "screen": screen.label(),
            "above": match &self.above {
                None => "none",
                Some(Above::Player(_)) => "player",
                Some(Above::Text(_)) => "text",
            },
            "rows": self.report.night.as_ref().map(|night| night.joined.rows.len()),
            "query": self.search.query,
            "hits": self.search.rows.len(),
            "at": player.and_then(|player| player.at()).map(|at| at.0),
            "playing": player.is_some_and(player::PlayerView::playing),
        })
    }

    /// The search field has the keys.
    fn typing(&self) -> bool {
        self.open == Some(Screen::Search) && self.above.is_none()
    }

    fn player(&self) -> Option<&player::PlayerView> {
        match &self.above {
            Some(Above::Player(player)) => Some(player),
            _ => None,
        }
    }

    fn player_mut(&mut self) -> Option<&mut player::PlayerView> {
        match &mut self.above {
            Some(Above::Player(player)) => Some(player),
            _ => None,
        }
    }
}

impl Smoke {
    pub(crate) fn night_open(&self) -> bool {
        self.shell.night.open.is_some()
    }

    /// Opens a night screen in the terminal's place and gives it the keys.
    /// Under another sheet, or while a host is being added, it stays closed.
    pub(crate) fn open_night(
        &mut self,
        screen: Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_modal
            || self.hosts_sheet_modal()
            || self.forward_sheet_open()
            || self.new_space_open()
            || self.shell.hosts_sheet.add.is_some()
        {
            return false;
        }
        // The list of hosts that opens by itself while no terminal does.
        if self.shell.hosts_sheet.visible() {
            self.hosts_close(cx);
        }
        self.settle_query(cx);
        self.retire_palette_in_window(cx);
        self.shell.frame.overflow_open = false;
        self.shell.sidebar.long_press = None;
        let first = self.shell.night.open.is_none();
        self.shell.night.above = None;
        self.shell.night.open = Some(screen);
        if first {
            self.hand_keys_to_night(window);
        }
        self.listen_for_news(cx);
        self.poll_night(cx);
        match screen {
            Screen::Report => self.ask_for_report(false),
            Screen::Search => self.prepare_search(window, cx),
        }
        self.focus_night(window, cx);
        cx.notify();
        true
    }

    /// Back to the terminal, which gets its keys back.
    pub(crate) fn close_night(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let night = &mut self.shell.night;
        if night.open.take().is_none() {
            return;
        }
        // Dropping a recording ends its worker.
        night.above = None;
        self.settle_query(cx);
        self.quiet_search();
        self.return_keys_to_terminal(window, cx);
        // The terminal was in no frame since, so it is not ready yet: its next
        // draw gives it the keys (`restore_pending_terminal_keys`).
        if self.terminal.open {
            self.terminal.restore_keys = true;
        } else {
            window.dismiss_virtual_keyboard();
        }
        crate::qa_ax::report("night", || serde_json::Value::Null);
        cx.notify();
    }

    /// Closes without a window at hand: the next draw of the terminal gives it
    /// the focus and the keys.
    pub(crate) fn leave_night(&mut self, cx: &mut Context<Self>) {
        if self.shell.night.open.take().is_none() {
            return;
        }
        self.shell.night.above = None;
        self.settle_query(cx);
        self.quiet_search();
        crate::qa_ax::report("night", || serde_json::Value::Null);
        self.refresh_terminal_input();
        self.terminal.restore_keys = self.terminal.open;
    }

    /// One step back: from a recording to the list, from the list to the
    /// terminal.
    pub(crate) fn night_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell.night.above.take().is_none() {
            self.close_night(window, cx);
            return;
        }
        self.focus_night(window, cx);
        cx.notify();
    }

    /// The search field is about to lose the keys. A word that is still being
    /// converted would take the next letter's place when they come back.
    pub(super) fn settle_query(&mut self, cx: &mut Context<Self>) {
        if let Some(field) = self.shell.night.search.field().cloned() {
            field.update(cx, |field, cx| field.settle(cx));
        }
    }

    /// The focus the open screen takes its keys with.
    fn night_focus(&mut self, cx: &mut Context<Self>) -> FocusHandle {
        if self.shell.night.typing()
            && let Some(field) = self.shell.night.search.field()
        {
            return field.read(cx).focus_handle();
        }
        self.shell
            .night
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    }

    fn focus_night(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.night_focus(cx);
        focus.focus(window, cx);
        window.notify_text_input_changed(&focus);
        if self.shell.night.typing() {
            window.request_virtual_keyboard();
        } else {
            window.dismiss_virtual_keyboard();
        }
    }

    /// Something else had the focus and gave it to the app's root when it
    /// closed (Settings, a notification): the screen takes it again.
    fn keep_night_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != super::footer::keys::KeyOwner::Night
            || self.actions.palette.is_open()
        {
            return;
        }
        let focus = self.night_focus(cx);
        if !focus.is_focused(window) {
            focus.focus(window, cx);
        }
    }

    /// ⌘⇧R and ⌘⇧F, before the prefix route, sheets, fields and the terminal,
    /// and also while nothing has the focus or no host answers.
    pub(crate) fn install_night_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.shell.night.keys.is_some() {
            return;
        }
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        let used = Rc::clone(&self.shell.night.used);
        self.shell.night.keys = Some(cx.intercept_keystrokes(move |event, window, app| {
            if window.window_handle() != owner {
                return;
            }
            used.set(true);
            if let Some(screen) = Screen::for_key(&event.keystroke) {
                let _ = view.update(app, |this, cx| this.night_key(screen, window, cx));
            }
        }));
    }

    fn night_key(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_claims_command_keys(window) {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        self.actions.host_keys.clear_press();
        // Opening a screen would move the text being composed.
        let composes = |this: &Self, cx: &Context<Self>| {
            let field = this.shell.night.search.field();
            this.shell.night.typing() && field.is_some_and(|field| field.read(cx).composes())
        };
        if self.terminal.input.composition.marked.is_some() || composes(self, cx) {
            return;
        }
        // Held down, the key comes again after half a second and then all the
        // time: one press is one step.
        let now = std::time::Instant::now();
        let last = self.shell.night.pressed.replace((screen, now));
        if last.is_some_and(|(of, at)| of == screen && now - at < HELD) {
            return;
        }
        if self.shell.night.open == Some(screen) && self.shell.night.above.is_none() {
            self.close_night(window, cx);
        } else {
            self.open_night(screen, window, cx);
        }
    }

    pub(crate) fn shortcut_let_go(&mut self) {
        self.shell.night.pressed = None;
    }

    fn listen_for_news(&mut self, cx: &mut Context<Self>) {
        if self.shell.night.news.is_some() {
            return;
        }
        let news = self.recordings.news();
        self.shell.night.news = Some(cx.spawn(async move |weak, cx| {
            loop {
                news.next().await;
                if weak.update(cx, |this, cx| this.poll_night(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// The 33 ms poll's share, and once more on news: takes what is new out of
    /// the mailboxes and asks for a frame only then.
    pub(crate) fn poll_night(&mut self, cx: &mut Context<Self>) {
        self.keep_diary(cx);
        if !self.night_open() {
            return;
        }
        let state = self.shell.night.feed.state(&self.recordings);
        let mut changed = !Arc::ptr_eq(&state, &self.shell.night.state);
        self.shell.night.state = state;
        changed |= self.widen_search();
        changed |= self.poll_report(cx);
        changed |= self.poll_search();
        changed |= match &mut self.shell.night.above {
            Some(Above::Player(player)) => player.poll(),
            Some(Above::Text(text)) => text.poll(),
            None => false,
        };
        crate::qa_ax::report("night", || self.shell.night.qa_state());
        if changed {
            cx.notify();
        }
    }

    /// Remembers when the app was last touched, for "Last night".
    fn keep_diary(&mut self, cx: &mut Context<Self>) {
        let night = &mut self.shell.night;
        if let Some(root) = night.diary.unread() {
            let read = cx
                .background_executor()
                .spawn(async move { period::load(&root) });
            cx.spawn(async move |weak, cx| {
                let earlier = read.await;
                let _ = weak.update(cx, |this, _| this.shell.night.diary.loaded(earlier));
            })
            .detach();
        }
        if !night.used.take() {
            return;
        }
        let now = night.now();
        if let Some((root, used)) = night.diary.touched(now) {
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = period::save(&root, used) {
                        tracing::warn!(%error, "last use not saved");
                    }
                })
                .detach();
        }
    }

    /// Reads and keeps the last use in `root`; without it, only this run's.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn start_night_diary(&mut self) {
        if crate::launch_restore::qa_launch() {
            return;
        }
        if let Some(root) = sheprd_client::local_path::state_dir() {
            self.shell.night.diary = period::Diary::at(root);
        }
    }

    /// A phase of the app's lifecycle: back in front, an old report is asked
    /// for again.
    pub(crate) fn night_lifecycle(&mut self, phase: gpui::AppLifecyclePhase) {
        match phase {
            gpui::AppLifecyclePhase::Active => {
                if self.shell.night.open == Some(Screen::Report) {
                    self.ask_for_report(false);
                }
            }
            gpui::AppLifecyclePhase::Background | gpui::AppLifecyclePhase::Disconnected => {
                if let Some(player) = self.shell.night.player_mut() {
                    player.pause();
                }
            }
            _ => {}
        }
    }
}

// The host it plays with is a host-test seam (recordings/test_support.rs).
#[cfg(test)]
mod choice_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod real_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod return_tests;
#[cfg(test)]
#[path = "night_tests.rs"]
mod tests;
#[cfg(all(test, not(target_os = "ios")))]
mod whole_tests;
