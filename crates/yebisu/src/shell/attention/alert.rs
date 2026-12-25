//! Calls the owner when an agent of Herdr 2 begins to wait while the app is
//! open: Herdr 1 sends a notification for it, Herdr 2 only a status. The
//! sound is the one of the notifications and obeys their settings; the flash
//! shows where the question stands.
use super::{Waiting, inbox::unanswered, state::AttentionState};
use crate::{
    app::Smoke,
    core::ask::Ask,
    shell::{
        HerdrKind,
        design::{self, Alert},
        sidebar::AgentIdentity,
        style::color,
    },
};
use gpui::{Context, Div, Hsla, Styled as _, div, rgb};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Agents that begin to wait within this time make one sound.
const TOGETHER: Duration = Duration::from_secs(2);
/// An agent that worked this long asks something new, whatever its words.
const WORKED: Duration = Duration::from_secs(3);
/// The flash: two soft pulses, slower than anything that harms an eye.
const FLASH: Duration = Duration::from_millis(1200);
const PULSES: f32 = 2.;
const BRIGHTEST: f32 = 0.4;
const FRAME: Duration = Duration::from_millis(33);
/// The most agents remembered.
const MOST: usize = 256;

/// What an agent that waited last was heard with.
#[derive(Debug, Default)]
struct Heard {
    ask: Option<Ask>,
    /// Since when it waits no more.
    left: Option<Instant>,
}

/// An agent that waits now.
#[derive(Debug)]
pub(super) struct Asking<'a> {
    pub(super) id: &'a AgentIdentity,
    pub(super) ask: Option<&'a Ask>,
}

#[derive(Debug, Default)]
pub(super) struct Alerts {
    /// Hosts whose agents are known; whoever waits when a host is first seen
    /// did not begin just now.
    hosts: BTreeSet<String>,
    heard: BTreeMap<AgentIdentity, Heard>,
    sounded: Option<Instant>,
    flash: Option<(Instant, BTreeSet<AgentIdentity>)>,
}

impl Alerts {
    /// Who began to wait since the last call. `live` are the hosts that
    /// report now: of the others nobody knows whether they still wait.
    pub(super) fn begins(
        &mut self,
        waiting: &[Asking],
        live: &[String],
        now: Instant,
    ) -> Vec<AgentIdentity> {
        let mut fresh = Vec::new();
        for asking in waiting {
            let first = !self.hosts.contains(&asking.id.host);
            let ask = || asking.ask.cloned();
            let Some(heard) = self.heard.get_mut(asking.id) else {
                self.heard.insert(
                    asking.id.clone(),
                    Heard {
                        ask: ask(),
                        left: None,
                    },
                );
                if !first {
                    fresh.push(asking.id.clone());
                }
                continue;
            };
            let worked = heard
                .left
                .is_some_and(|left| now.saturating_duration_since(left) >= WORKED);
            // Until its terminal was read it may be the same question.
            let other = match (&heard.ask, asking.ask) {
                (Some(old), Some(new)) => !new.choices.is_empty() && !new.same(old),
                _ => false,
            };
            if worked || other {
                fresh.push(asking.id.clone());
            }
            if worked || asking.ask.is_some() {
                heard.ask = ask();
                heard.left = None;
            }
        }
        for (id, heard) in &mut self.heard {
            let waits = waiting.iter().any(|asking| asking.id == id);
            if !waits && heard.left.is_none() && live.contains(&id.host) {
                heard.left = Some(now);
            }
        }
        self.hosts.extend(live.iter().cloned());
        while self.heard.len() > MOST {
            let oldest = self.heard.iter().min_by_key(|(_, heard)| heard.left);
            let Some(oldest) = oldest.map(|(id, _)| id.clone()) else {
                break;
            };
            self.heard.remove(&oldest);
        }
        fresh
    }

    /// Whether the agents that began to wait now make a sound of their own.
    pub(super) fn sounds(&mut self, now: Instant) -> bool {
        let quiet = self
            .sounded
            .is_none_or(|at| now.saturating_duration_since(at) >= TOGETHER);
        if quiet {
            self.sounded = Some(now);
        }
        quiet
    }

    fn flashes(&mut self, ids: Vec<AgentIdentity>, now: Instant) {
        self.flash = Some((now, ids.into_iter().collect()));
    }

    /// How bright the place of `id`, or of any of them, is now.
    fn brightness(&self, id: Option<&AgentIdentity>, now: Instant) -> Option<f32> {
        let (since, ids) = self.flash.as_ref()?;
        let part = now.saturating_duration_since(*since).as_secs_f32() / FLASH.as_secs_f32();
        let mine = id.is_none_or(|id| ids.contains(id));
        let wave = (std::f32::consts::TAU * PULSES * part).cos();
        (mine && part < 1.).then_some(BRIGHTEST * (1. - wave) / 2.)
    }
}

impl AttentionState {
    /// The light over the place where the question of `id` stands, or over
    /// the place of all questions. It takes no touch.
    pub(crate) fn flash(&self, id: Option<&AgentIdentity>) -> Option<Div> {
        let bright = self.alerts.brightness(id, Instant::now())?;
        let light = Hsla::from(rgb(color::YELLOW)).opacity(bright);
        Some(div().absolute().inset_0().bg(light))
    }
}

impl Smoke {
    /// Sounds and flashes for whoever began to wait. Runs with the other
    /// notifications, many times a second.
    pub(crate) fn alert_waiting(&mut self, cx: &mut Context<Self>) {
        let alert = design::current().alert;
        if alert == Alert::None {
            return;
        }
        let now = Instant::now();
        let waiting = self.waiting_agents();
        let mine = |to: &&Waiting| to.line.row.identity.kind == HerdrKind::Herdr2;
        let waiting: Vec<&Waiting> = waiting.iter().filter(mine).collect();
        let asking: Vec<Asking> = waiting
            .iter()
            .filter(|to| unanswered(to))
            .map(|to| Asking {
                id: &to.line.row.identity,
                ask: to.ask.as_ref(),
            })
            .collect();
        let live = |view: &crate::terminal_view::TerminalView| {
            let core = view.core.as_ref().filter(|_| view.live.connected);
            core.and_then(crate::core::Session::statuses)
                .map(|_| view.reconnect.target.clone())
        };
        let live: Vec<String> = self
            .board
            .terminals(&self.terminal)
            .filter_map(live)
            .collect();
        let mut fresh = self.shell.attention.alerts.begins(&asking, &live, now);
        // Its question is what the owner looks at already.
        let hidden = self.inbox_covers_terminal() || !self.terminal.open;
        fresh.retain(|id| hidden || !self.shows_agent(id));
        let Some(first) = fresh.first() else {
            return;
        };
        let active = self
            .terminal_for(&first.host, first.kind)
            .map(|view| view.link.notification_active.clone());
        if let Some(active) = active
            && self.shell.attention.alerts.sounds(now)
        {
            self.notifications.request_sound(active);
        }
        if alert == Alert::SoundAndFlash {
            self.shell.attention.alerts.flashes(fresh, now);
            cx.spawn(async move |weak, cx| {
                let frames = FLASH.as_millis() / FRAME.as_millis() + 2;
                for _ in 0..frames {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                    cx.background_executor().timer(FRAME).await;
                }
            })
            .detach();
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "alert_tests.rs"]
mod tests;
