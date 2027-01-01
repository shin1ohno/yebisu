//! The app's side of measuring: the setting, the mark that says it is on, and
//! what a look at the app many times a second finds changed.
use super::{
    Recorder, hand, here,
    line::{Device, Head, Keyboard, Kind, Line},
    now,
    waits::{Wait, Watch},
};
use crate::{
    app::Smoke,
    core::{Session, ask::Ask},
    shell::{
        HerdrKind,
        design::{Design, current},
        key_band::bar::Placement,
        style::color,
    },
    terminal_view::TerminalView,
};
use gpui::{
    AnyElement, AppLifecyclePhase, BorderStyle, Bounds, Context, Window, canvas, deferred, point,
    prelude::*, px, quad, rgb, size,
};
use sheprd_client::protocol::{AgentStatus, ClientPaneInputEvent};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// The session name of a Herdr 1 host's agents; no session can have it.
pub(super) const HERDR_1: &str = "\0";
/// How often the questions are looked at.
const LOOK: Duration = Duration::from_millis(150);
/// The most lines about the question of one agent that waits.
const TOLD: u32 = 8;
/// How long a first tap on Delete waits for the second.
const SURE: Duration = Duration::from_secs(5);
/// The mark, points: a bar at the very edge, above everything that is drawn
/// there and everything the system draws over it.
pub(crate) const MARK: (f32, f32) = (56., 3.);

/// What was told of the app last.
#[derive(Default)]
pub(crate) struct State {
    /// The window, points.
    window: (i32, i32),
    away: bool,
    device: Option<Device>,
    new: bool,
    shows: Option<u32>,
    /// The last agent that was shown, also while nobody is.
    shown: Option<u32>,
    /// The question of each agent that waits, and how often it was told.
    questions: BTreeMap<u32, ((Kind, u32), u32)>,
    looked: Option<Instant>,
    keys: Option<gpui::Subscription>,
    /// The first tap on Delete.
    deletes: Option<Instant>,
}

/// What a question wants: to be allowed something, a way chosen, or words.
fn kind(ask: &Ask, permission: bool) -> Kind {
    match ask.choices.is_empty() {
        true if ask.hidden => Kind::Unknown,
        true => Kind::Write,
        false if permission || ask.facts().is_some() => Kind::Allow,
        false => Kind::Choose,
    }
}

/// Whether another screen is drawn than the one as before.
fn is_new() -> bool {
    current() != Design::default()
}

/// Whether the host says that the agent at `address` waits for a permission.
fn wants_permission(core: &Session, address: &str) -> bool {
    let statuses = core.statuses().unwrap_or_default();
    let status = statuses
        .into_iter()
        .find(|status| status.address == address);
    let kind = status.and_then(|status| status.status?.kind);
    kind.as_deref() == Some("permission")
}

impl Smoke {
    /// Turns measuring on or off, as its owner does. On again while it is on
    /// begins another file: the next round.
    pub(crate) fn measure(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_measure(on, true, cx);
    }

    /// The same for an owner who `pressed` it, or for the app by itself, which
    /// goes on with the round it was in.
    fn set_measure(&mut self, on: bool, pressed: bool, cx: &mut Context<Self>) {
        let recorder = here();
        hand::tell(&recorder);
        if on {
            let device = self.measured_device();
            let new = is_new();
            let front = !self.measuring.away;
            let head = Head {
                begin: now(),
                pressed,
                new,
                device: Some(device),
                front,
            };
            if let Err(error) = recorder.begin(head) {
                self.say(error.to_string());
            }
            self.measuring.device = Some(device);
            self.measuring.new = new;
            self.measuring.shows = None;
            self.measuring.shown = None;
            self.measuring.questions.clear();
            self.watch_keys(cx);
        } else {
            recorder.end();
        }
        // The questions of waiting agents are read while it is on, whichever
        // screen is drawn: both are told with the same words.
        for view in self.board.terminals(&self.terminal) {
            if let Some(core) = &view.core {
                core.follow_design();
            }
        }
        cx.notify();
    }

    /// The owner's choice in Settings. On again is not the same as on.
    pub(crate) fn choose_measure(&mut self, on: bool, cx: &mut Context<Self>) {
        let mut values = self.settings_values();
        values.measure = on;
        if let Some(host) = &mut self.settings {
            host.edit_measure(values.clone());
        }
        if on || super::is_on() {
            self.measure(on, cx);
        }
        self.apply_settings(values, cx);
    }

    /// Measures when the settings say so, as they are read: a launch is no new
    /// round.
    pub(crate) fn follow_measure(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != super::is_on() {
            self.set_measure(on, false, cx);
        }
    }

    /// Whether the next tap on Delete deletes.
    pub(crate) fn sure_to_delete(&self) -> bool {
        self.measuring.deletes.is_some_and(|at| at.elapsed() < SURE)
    }

    /// Deletes what was written, at the second tap: weeks of work can be in
    /// it. Whoever measures goes on in another file.
    pub(crate) fn delete_measured(&mut self, cx: &mut Context<Self>) {
        if !self.sure_to_delete() {
            self.measuring.deletes = Some(Instant::now());
            cx.notify();
            return;
        }
        self.measuring.deletes = None;
        let recorder = here();
        let on = recorder.is_on();
        if let Err(error) = recorder.delete() {
            self.say(error.to_string());
        }
        if on {
            self.set_measure(true, false, cx);
        }
        cx.notify();
    }

    /// Every key press of the window, before anything takes it.
    fn watch_keys(&mut self, cx: &mut Context<Self>) {
        if self.measuring.keys.is_none() {
            self.measuring.keys = Some(cx.intercept_keystrokes(|_, _, _| super::key()));
        }
    }

    fn measured_device(&self) -> Device {
        let keyboard = if self.shell.fit.keyboard_placement != Placement::Hidden {
            Keyboard::Software
        } else if self.hardware_keyboard_attached() {
            Keyboard::Hardware
        } else {
            Keyboard::Hidden
        };
        let (width, height) = self.measuring.window;
        Device {
            width,
            height,
            keyboard,
        }
    }

    /// Runs with the other polls, many times a second.
    pub(crate) fn poll_measure(&mut self, cx: &mut Context<Self>) {
        let recorder = here();
        if !recorder.is_on() {
            return;
        }
        if recorder.is_over() {
            // Full, or refused: the setting and the mark say what is so.
            self.choose_measure(false, cx);
            return;
        }
        self.tell_changes(&recorder);
        let now = Instant::now();
        let due = |at: Instant| now.saturating_duration_since(at) >= LOOK;
        if self.measuring.looked.is_none_or(due) {
            self.measuring.looked = Some(now);
            self.hear_herdr_1(&recorder);
            self.tell_questions(&recorder);
        }
        hand::rest(&recorder);
    }

    fn tell_changes(&mut self, recorder: &Recorder) {
        let device = self.measured_device();
        if self.measuring.device != Some(device) {
            self.measuring.device = Some(device);
            recorder.write(now(), Line::Device(device));
        }
        let new = is_new();
        if self.measuring.new != new {
            self.measuring.new = new;
            recorder.write(now(), Line::Screen { new });
        }
        let shows = self.measured_agent(recorder).map(|(agent, _)| agent);
        if self.measuring.shows != shows {
            self.measuring.shows = shows;
            // Not when one is only away for a moment, as its host is.
            if shows.is_some() && self.measuring.shown != shows {
                self.measuring.shown = shows;
                hand::turns(recorder);
            }
            recorder.write(now(), Line::Shows { agent: shows });
        }
    }

    /// The agent whose terminal takes the keys, and what it waits for.
    fn measured_agent(&self, recorder: &Recorder) -> Option<(u32, Option<Wait>)> {
        let view = &self.terminal;
        let snapshot = crate::board::snapshot(&view.live)?;
        let pane = snapshot.focused_pane_id.as_deref()?;
        let session = view.core.as_ref().map_or(HERDR_1, Session::name);
        recorder.agent(&view.reconnect.target, session, pane)
    }

    /// Input left for the terminal on the screen. What the pointer does there
    /// answers nobody.
    pub(crate) fn measure_typing(&self, event: &ClientPaneInputEvent) {
        let recorder = here();
        if recorder.is_on()
            && !matches!(event, ClientPaneInputEvent::Mouse { .. })
            && let Some((_, Some(wait))) = self.measured_agent(&recorder)
        {
            hand::sent(&recorder, wait);
        }
    }

    /// An answer was given beside the terminal.
    pub(crate) fn measure_answer(&self, id: &crate::shell::sidebar::AgentIdentity) {
        let recorder = here();
        if recorder.is_on()
            && let Some((_, Some(wait))) = hand::number(&recorder, id)
        {
            hand::sent(&recorder, wait);
        }
    }

    /// Herdr 1 tells of its agents with everything else it shows.
    fn hear_herdr_1(&self, recorder: &Recorder) {
        let first = |view: &&TerminalView| view.core.is_none() && view.live.connected;
        let mut connected = BTreeSet::new();
        for view in self.board.terminals(&self.terminal).filter(first) {
            let host = view.reconnect.target.as_str();
            connected.insert(host);
            let Some(snapshot) = crate::board::snapshot(&view.live) else {
                continue;
            };
            let agents = snapshot.agents.iter().map(|agent| {
                let waits = agent.agent_status == AgentStatus::Blocked;
                (agent.pane_id.as_str(), waits)
            });
            let watch = Watch::looking(recorder.clone(), host, HERDR_1);
            watch.connected(&snapshot.boot_id);
            watch.says(now(), agents.collect());
        }
        recorder.lost_but(&connected, HERDR_1);
    }

    /// What those who wait ask, and how many ask the same.
    fn tell_questions(&mut self, recorder: &Recorder) {
        let waiting = recorder.waiting();
        let read = |(host, session, address, number): &(String, String, String, u32)| {
            let core = self.terminal_for(host, HerdrKind::Herdr2)?.core.as_ref()?;
            let core = (core.name() == session).then_some(core)?;
            let ask = core.ask(address)?;
            let kind = kind(&ask, wants_permission(core, address));
            Some((*number, kind, ask))
        };
        let asks: Vec<(u32, Kind, Ask)> = waiting.iter().filter_map(read).collect();
        let told = &mut self.measuring.questions;
        told.retain(|agent, _| waiting.iter().any(|(.., number)| number == agent));
        for (agent, kind, ask) in &asks {
            let others = asks.iter().filter(|(other, ..)| other != agent);
            let same = others.filter(|(.., other)| other.same(ask)).count();
            let same = u32::try_from(same).unwrap_or(u32::MAX);
            let (known, times) = told
                .get(agent)
                .map_or((None, 0), |(known, times)| (Some(*known), *times));
            if known != Some((*kind, same)) && times < TOLD {
                told.insert(*agent, ((*kind, same), times + 1));
                let question = Line::Question {
                    agent: *agent,
                    kind: *kind,
                    same,
                };
                recorder.write(now(), question);
            }
        }
    }

    /// The app comes to the front, or leaves it.
    pub(crate) fn measure_phase(&mut self, phase: AppLifecyclePhase) {
        let front = phase == AppLifecyclePhase::Active;
        if phase == AppLifecyclePhase::Foreground || self.measuring.away != front {
            return;
        }
        self.measuring.away = !front;
        let recorder = here();
        hand::tell(&recorder);
        recorder.write(now(), Line::Front { front });
    }

    /// For the root of the window, first in it and last: who listens to the
    /// touches, and the mark. Nothing while it is off.
    pub(crate) fn measure_layer(&mut self, window: &Window) -> Option<[AnyElement; 2]> {
        let scale = crate::text_scale::content_scale(window);
        let viewport = window.viewport_size();
        let points = |length: gpui::Pixels| (f32::from(length) * scale).round() as i32;
        self.measuring.window = (points(viewport.width), points(viewport.height));
        here().is_on().then(|| [hand::listener(), lit(scale)])
    }
}

/// The mark: it takes no touch and no room, and lies over every sheet.
fn lit(scale: f32) -> AnyElement {
    let bar = canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let of = size(px(MARK.0 / scale), px(MARK.1 / scale));
            let left = (window.viewport_size().width - of.width) / 2.;
            window.paint_quad(quad(
                Bounds::new(point(left, px(0.)), of),
                of.height / 2.,
                rgb(color::RED),
                px(0.),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        },
    );
    let bar = bar.absolute().top_0().left_0().size_0();
    deferred(bar).with_priority(usize::MAX).into_any_element()
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
