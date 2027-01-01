//! Compose: a longer text, photos and dictation, sent as one paste
//! (docs/parity.md). The rules are in `yebisu_parity::compose`: a `Composer`
//! is the open sheet, and the `Desk` has the drafts and sends the messages.
//!
//! While the sheet is open the terminal receives nothing: the message field
//! has the window focus and the terminal's input is detached and fenced, as
//! for the other sheets (`KeyOwner::ComposeSheet`, `footer/keys.rs`).
mod field;
pub(crate) mod host_files;
mod lines;
mod media;
mod old_drafts;
mod photos;
mod send;
pub(crate) mod services;
mod view;

pub(crate) use field::ComposeField;
use field::FieldEvent;
use old_drafts::{HERDR_2, key_host};
pub(crate) use view::SECOND_TAP;

use crate::{
    app::Smoke,
    find::closing_press::ClosingPress,
    handoff::Payload,
    shell::{herdr2_frame::ConnectionKey, sidebar::agent_icon::AgentIcon},
    terminal::InputTarget,
    terminal_input::Destination,
};
use gpui::{AppContext as _, Context, Entity, KeyDownEvent, Keystroke, Subscription, Window};
use sheprd_client::protocol::AgentStatus;
use sheprd_core_client::wire::StatusState;
use std::{collections::BTreeMap, time::Instant};
use yebisu_parity::compose::{Desk, DictationId, DraftKey, Effect, Msg, Reader, Target, clean};

pub(crate) const LABEL: &str = "Compose";
/// The hardware key that opens the sheet, and closes it again.
pub(crate) const SHORTCUT: &str = "⌘E";
/// How long a tap waits for the pane that comes into view.
const PANE_WAIT_MS: u64 = 3_000;
const NO_TERMINAL: &str = "Compose needs a connected terminal";

/// The open sheet, the drafts and the message on its way.
#[derive(Default)]
pub(crate) struct ComposeState {
    pub(crate) desk: Desk,
    open: Option<OpenSheet>,
    sending: Option<send::Sending>,
    photos: photos::Photos,
    pub(crate) services: services::Services,
    /// The photo picker that is up, and older ones whose photos still load.
    pickings: BTreeMap<services::PickerId, media::Picking>,
    /// The dictation whose words the sheet takes.
    dictating: Option<DictationId>,
    /// The picker closed: the next frame gives the field the keyboard.
    refocus: bool,
    /// How a photo gets to a Herdr 1 host; `None` is over SSH.
    pub(crate) host_files: Option<host_files::Put>,
    /// Where the times that the desk gets begin.
    clock: Option<Instant>,
    keys: Option<Subscription>,
    /// How high the sheet's parts were in the last frame.
    drawn: view::Drawn,
    /// When a tap sent or closed the sheet, or opened it.
    gone: Option<Instant>,
    /// The shortcut came, and nobody took it yet.
    shortcut: bool,
    /// Compose was tapped at this time, while the pane changed.
    wanted: Option<u64>,
    /// Old drafts made room: the sheet opens with the next frame.
    reopen: bool,
    /// The quote that the sheet was to open with then.
    pub(super) quote: Option<String>,
}

struct OpenSheet {
    field: Entity<ComposeField>,
    /// The terminal that the sheet was opened for.
    target: Target,
    /// The agent or the tab that the message goes to.
    name: String,
    /// When Discard was tapped once; the next tap deletes the draft.
    discarding: Option<Instant>,
    /// Why Paste or a photo did not work.
    notice: Option<String>,
    _events: Subscription,
    _changes: Subscription,
}

impl std::fmt::Debug for ComposeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the text: a draft can hold a secret.
        f.debug_struct("ComposeState")
            .field("open", &self.open.is_some())
            .field("drafts", &self.desk.drafts().len())
            .field("sending", &self.desk.sending())
            .finish_non_exhaustive()
    }
}

/// The program in the terminal in front.
struct Program {
    /// yebisu's name of a known agent.
    app: Option<&'static str>,
    /// True when any agent runs there.
    agent: bool,
    /// The agent waits for an answer to a question or a permission.
    asks: bool,
    name: Option<String>,
}

fn target_of(destination: &Destination) -> Target {
    Target {
        generation: destination.generation,
        boot: destination.boot.clone(),
        target: match &destination.target {
            InputTarget::Pane(id) => format!("pane:{id}"),
            InputTarget::Popup(id) => format!("popup:{id}"),
        },
    }
}

/// A name from a host on one line, short enough for the title.
fn title_name(name: &str) -> Option<String> {
    let start: String = name.chars().take(200).collect();
    let line = clean(&start).replace(['\n', '\t'], " ");
    let line: String = line.trim().chars().take(40).collect();
    (!line.is_empty()).then_some(line)
}

impl Smoke {
    pub(crate) fn compose_open(&self) -> bool {
        self.shell.compose.open.is_some()
    }

    /// The message field of the open sheet.
    pub(crate) fn compose_field(&self) -> Option<Entity<ComposeField>> {
        self.shell
            .compose
            .open
            .as_ref()
            .map(|open| open.field.clone())
    }

    /// The terminal in front, also while a sheet covers it. While its next
    /// frame is on the way, after a resize, the pane that has the focus counts.
    fn compose_destination(&self) -> Option<Destination> {
        if !self.terminal.open || self.terminal.navigating.is_some() {
            return None;
        }
        let live = &self.terminal.live;
        let generation = self.terminal.link.generation;
        crate::terminal_input::destination(live, generation).or_else(|| {
            let snapshot = live.snapshot.as_ref()?;
            crate::terminal_input::frame_pending(live).then_some(Destination {
                generation,
                epoch: live.input_epoch,
                boot: snapshot.boot_id.clone(),
                target: InputTarget::Pane(snapshot.focused_pane_id.clone()?),
            })
        })
    }

    /// The draft of the terminal in front belongs to its host and pane.
    fn compose_key(&self, target: &Target) -> DraftKey {
        let ConnectionKey { host, kind } = ConnectionKey::of(&self.terminal);
        let session = self.terminal.core.as_ref().map(|core| core.name());
        DraftKey {
            host: key_host(kind, &host, session),
            target: target.target.clone(),
        }
    }

    /// True when the terminal in front has a draft.
    pub(crate) fn compose_has_draft(&self) -> bool {
        self.compose_destination().is_some_and(|destination| {
            let key = self.compose_key(&target_of(&destination));
            self.shell.compose.desk.drafts().get(&key).is_some()
        })
    }

    /// The agent in the pane, as its host reported it last.
    fn compose_program(&self, destination: &Destination) -> Program {
        let mut program = Program {
            app: None,
            agent: false,
            asks: false,
            name: None,
        };
        let InputTarget::Pane(pane) = &destination.target else {
            return program;
        };
        if let Some(core) = &self.terminal.core {
            let statuses = core.statuses().unwrap_or_default();
            let status = statuses
                .iter()
                .find(|status| status.address == *pane)
                .and_then(|status| status.status.as_ref());
            if let Some(status) = status {
                let icon = AgentIcon::from_app(Some(&status.app));
                program.agent = true;
                program.app = Some(icon.label());
                program.asks = status.state == StatusState::Blocked
                    && matches!(status.kind.as_deref(), Some("question" | "permission"));
                program.name = title_name(&status.title).or_else(|| title_name(&status.app));
            }
        } else if let Some(agent) = crate::board::snapshot(&self.terminal.live)
            .and_then(|snapshot| snapshot.agents.iter().find(|agent| agent.pane_id == *pane))
        {
            program.agent = true;
            program.app = Some(AgentIcon::of_agent(agent).label());
            program.asks = agent.agent_status == AgentStatus::Blocked;
            program.name = [&agent.name, &agent.display_agent, &agent.agent]
                .into_iter()
                .flatten()
                .find_map(|name| title_name(name));
        }
        program
    }

    /// Milliseconds since the first call, for the desk.
    fn compose_now(&mut self, cx: &Context<Self>) -> u64 {
        let now = cx.background_executor().now();
        let start = *self.shell.compose.clock.get_or_insert(now);
        u64::try_from(now.saturating_duration_since(start).as_millis()).unwrap_or(u64::MAX)
    }

    /// Opens the sheet for the terminal in front, with its draft. It takes the
    /// place of Find; another sheet, a search or no terminal opens nothing.
    pub(crate) fn open_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input_modal() || self.search_open() || self.rename_open() {
            return;
        }
        self.find_open_retry = None;
        self.retire_find(cx);
        self.shell.compose.wanted = None;
        self.shell.compose.quote = None;
        self.shell.compose.gone = None;
        if self.terminal.open && self.terminal.navigating.is_some() {
            // The message is for the pane that comes, not for the one that goes.
            self.shell.compose.wanted = Some(self.compose_now(cx));
            return;
        }
        let Some(destination) = self.compose_destination() else {
            self.terminal.live.status = NO_TERMINAL.into();
            cx.notify();
            return;
        };
        let target = target_of(&destination);
        let key = self.compose_key(&target);
        let program = self.compose_program(&destination);
        let composer = match self.shell.compose.desk.open(&key, program.agent) {
            Ok(composer) => composer,
            Err(yebisu_parity::Error::Full(_)) => {
                self.ask_about_old_drafts();
                cx.notify();
                return;
            }
            Err(error) => {
                self.notifications.set_status(format!("Compose: {error}"));
                cx.notify();
                return;
            }
        };
        self.retire_palette_in_window(cx);
        self.shell.sidebar.long_press = None;
        self.shell.frame.overflow_open = false;
        self.shell.frame.key_band.clear();
        let field = cx.new(|cx| ComposeField::new(composer, cx));
        let focus = field.read(cx).focus_handle();
        self.shell.compose.open = Some(OpenSheet {
            _events: cx.subscribe_in(&field, window, |this, _, event, window, cx| {
                this.compose_event(*event, window, cx);
            }),
            _changes: cx.observe(&field, |this, _, cx| {
                if let Some(open) = &mut this.shell.compose.open {
                    open.discarding = None;
                    open.notice = None;
                }
                cx.notify();
            }),
            field,
            target,
            name: program.name.unwrap_or_else(|| "the terminal".into()),
            discarding: None,
            notice: None,
        });
        self.hand_keys_to_compose(&focus, window, cx);
        window.request_virtual_keyboard();
        crate::qa_ax::count("compose_open");
        cx.notify();
    }

    /// `open_compose` for a tap: the sheet can come under the finger, where a
    /// second tap would close it again or press its buttons.
    pub(crate) fn open_compose_by_tap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_compose(window, cx);
        if self.compose_open() {
            self.ignore_second_tap(cx);
        }
    }

    /// Opens the sheet for a tap that came while the pane changed.
    fn open_wanted_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.shell.compose.reopen) {
            self.drop_unused_photos(cx);
            let quote = self.shell.compose.quote.take();
            self.open_compose(window, cx);
            if let Some(quote) = quote {
                self.put_quote(quote, window, cx);
            }
            return;
        }
        let Some(since) = self.shell.compose.wanted else {
            return;
        };
        let late = self.compose_now(cx).saturating_sub(since) >= PANE_WAIT_MS;
        if late {
            self.shell.compose.wanted = None;
        } else if self.terminal.navigating.is_none() {
            self.open_compose(window, cx);
        }
    }

    fn compose_event(&mut self, event: FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            FieldEvent::Paste => self.paste_in_compose(window, cx),
            FieldEvent::Effect(Effect::Send) => self.send_compose(window, cx),
            FieldEvent::Effect(Effect::Close) => self.keep_compose(window, cx),
            FieldEvent::Effect(effect) => self.run_media(effect, window, cx),
        }
    }

    /// Paste in the sheet: text goes into the message, a picture beside it.
    pub(crate) fn paste_in_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.compose_field() else {
            return;
        };
        match crate::terminal_controls::clipboard::read(false, cx) {
            Ok(Payload::Text(text)) => {
                field.update(cx, |field, cx| field.update(Msg::Paste(text), window, cx));
            }
            Ok(Payload::Image(bytes)) => self.attach_photo("Pasted image", bytes, cx),
            Err(error) => {
                self.tell_compose_notice(crate::core_paste_view::paste_error(error), cx);
            }
        }
        cx.notify();
    }

    /// Shows `reason` in the sheet until the message changes. The change that
    /// led here is still being told, so the text comes after it.
    fn tell_compose_notice(&mut self, reason: impl Into<String>, cx: &mut Context<Self>) {
        let (this, reason) = (cx.entity(), reason.into());
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                if let Some(open) = &mut this.shell.compose.open {
                    open.notice = Some(reason);
                }
                cx.notify();
            });
        });
    }

    /// The sheet closed: its text stays as the draft of its pane.
    fn keep_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.compose_field() else {
            return;
        };
        let composed = field.read(cx).composed();
        self.put_compose_away(cx);
        self.keep_closing_press(&field, window, cx);
        self.leave_compose(composed, window, cx);
    }

    /// Takes the sheet away and keeps its draft. The keys go to whatever comes
    /// in its place, for example Settings.
    pub(crate) fn put_compose_away(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.shell.compose.open.take() else {
            return;
        };
        let composes = open.field.read(cx).composer().view().marked.is_some();
        if composes {
            // As in `leave_compose`: the message has this text already.
            self.terminal.input.reject_mark("composition");
        }
        // Nobody hears the field any more, so its effects end here.
        open.field.update(cx, |field, _| {
            field.composer_mut().update(Msg::Close);
        });
        if let Err(error) = self.shell.compose.desk.keep(open.field.read(cx).composer()) {
            self.notifications.set_status(format!("Compose: {error}"));
        }
        if self.shell.compose.dictating.take().is_some() {
            self.shell.compose.services.speech.cancel();
        }
        self.leave_media();
        self.drop_unused_photos(cx);
        cx.notify();
    }

    /// The key that ended the sheet is still down. Its repeats are not for the
    /// terminal: a held Escape would interrupt the agent there, and a held
    /// Return would run what comes next. The same goes for a second tap.
    fn keep_closing_press(
        &mut self,
        field: &Entity<ComposeField>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = field.read(cx).ended_by() {
            return self.hold_closing_key(key, window);
        }
        self.ignore_second_tap(cx);
    }

    /// For a moment nothing takes a tap: it is the second one of a double tap,
    /// and what it was for is not there any more.
    pub(crate) fn ignore_second_tap(&mut self, cx: &mut Context<Self>) {
        self.shell.compose.gone = Some(cx.background_executor().now());
        cx.spawn(async |weak, cx| {
            cx.background_executor().timer(SECOND_TAP).await;
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn hold_closing_key(&mut self, key: &str, window: &Window) {
        let press = ClosingPress::new(key, window.window_handle());
        self.find_handoff.closing_press = Some(press);
    }

    /// Gives the terminal its keys back.
    fn leave_compose(&mut self, composed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if composed {
            // UIKit can still commit the composition, which is in the message
            // already. Only a retired text client or a tap ends this fence.
            self.terminal.input.reject_mark("composition");
        }
        self.refresh_terminal_input();
        if self.terminal.open && self.terminal.input.destination.is_some() {
            self.restore_terminal_keys(window, cx, "compose-close");
        } else {
            self.return_keys_to_terminal(window, cx);
        }
        cx.notify();
    }

    /// Close, a tap beside the sheet, or its shortcut: the draft stays.
    pub(crate) fn close_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.compose_field() {
            field.update(cx, |field, cx| field.update(Msg::Close, window, cx));
        }
    }

    /// The first tap on Discard asks, the second one deletes the draft.
    fn discard_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(open) = &mut self.shell.compose.open else {
            return;
        };
        let Some(asked) = open.discarding else {
            open.discarding = Some(now);
            cx.notify();
            return;
        };
        if now.saturating_duration_since(asked) < SECOND_TAP {
            // A double tap did not read the question.
            return;
        }
        let field = open.field.clone();
        field.update(cx, |field, cx| field.update(Msg::Discard, window, cx));
    }

    /// The program that reads the message, when it is sent.
    pub(super) fn compose_reader(&self) -> Reader {
        let Some(destination) = self.compose_destination() else {
            return Reader::default();
        };
        let program = self.compose_program(&destination);
        Reader::new(program.app, program.asks)
    }

    /// ⌘E opens and closes the sheet, wherever the focus is: an interceptor
    /// sees every key, but not whether it repeats. `compose_key_down` knows
    /// that; it takes the key unless nothing on the screen has the focus.
    pub(crate) fn install_compose_key(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.shell.compose.keys.is_some() {
            return;
        }
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        self.shell.compose.keys = Some(cx.intercept_keystrokes(move |event, window, app| {
            if window.window_handle() != owner || !is_shortcut(&event.keystroke) {
                return;
            }
            let _ = view.update(app, |this, _| this.shell.compose.shortcut = true);
            let view = view.clone();
            window.defer(app, move |window, app| {
                let _ = view.update(app, |this, cx| {
                    if std::mem::take(&mut this.shell.compose.shortcut) {
                        this.press_compose_shortcut(false, window, cx);
                    }
                });
            });
        }));
    }

    /// Every KeyDown on its way to the element with the focus.
    pub(crate) fn compose_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.shell.compose.shortcut)
            && self.press_compose_shortcut(event.is_held, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
        }
    }

    /// True when the shortcut is for the sheet. A held key does it once.
    fn press_compose_shortcut(
        &mut self,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self.compose_open();
        if !open
            && (self.input_modal()
                || !self.terminal.open
                || self.terminal_claims_command_keys(window))
        {
            return false;
        }
        if held {
            return true;
        }
        if open {
            self.close_compose(window, cx);
            self.hold_closing_key("e", window);
        } else {
            self.open_compose(window, cx);
        }
        true
    }

    /// `qa.state`'s `compose`: sizes and states, never the text.
    fn compose_qa(&self, cx: &gpui::App) -> serde_json::Value {
        let compose = &self.shell.compose;
        serde_json::json!({
            "open": compose.open.is_some(),
            "length": compose.open.as_ref().map(|open| {
                open.field.read(cx).composer().editor().len_utf16()
            }),
            "photos": compose.open.as_ref().map(|open| {
                open.field.read(cx).composer().view().photos.len()
            }),
            "drafts": compose.desk.drafts().len(),
            "sending": compose.desk.sending().is_some(),
        })
    }
}

fn is_shortcut(key: &Keystroke) -> bool {
    key.key == "e" && key.modifiers.platform && key.modifiers.number_of_modifiers() == 1
}

#[cfg(test)]
#[path = "compose_sheet/lines_tests.rs"]
mod lines_tests;

#[cfg(test)]
#[path = "compose_sheet_tests.rs"]
mod tests;
