//! One recording in the player: the latest picture and time line from the
//! worker, and what the owner does with them. A drag sends one wish per move;
//! the worker answers the latest, so the time line follows the finger while
//! the screen follows as fast as it can.
use super::{
    feed::Reel,
    scrub::{Drag, Rail, Track},
    stage::Zoom,
};
use crate::{
    app::Smoke,
    recordings::{
        play::{Command, Direction, Picture, Stage, Timeline},
        state::{HostState, Shown},
    },
};
use gpui::{Bounds, Context, Pixels, ScrollHandle};
use std::{cell::Cell, rc::Rc, sync::Arc};
use yebisu_recall::{
    model::{Moment, Place, TerminalUid},
    sync::Action,
};

pub(super) const SPEEDS: [f32; 3] = [1., 8., 60.];

/// A card over the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Card {
    Menu,
    /// Forgetting is asked once more: it cannot be undone.
    Forget,
}

pub(crate) struct PlayerView {
    pub(super) reel: Reel,
    pub(super) stage: Stage,
    pub(super) picture: Option<Arc<Picture>>,
    pub(super) timeline: Option<Arc<Timeline>>,
    /// The sentence of the report that led here.
    pub(super) said: Option<String>,
    /// Where a quote was looked for, for a recording that is only text.
    asked: Option<(Place, Option<Arc<str>>)>,
    pub(super) speed: f32,
    pub(super) drag: Option<Drag>,
    /// The latest wish and the moment it named, until a picture follows it.
    sought: Option<(u64, Moment)>,
    /// Whether it plays, until the worker's pictures say so.
    wanted: Option<(u64, bool)>,
    pub(super) card: Option<Card>,
    pub(super) zoom: Zoom,
    /// Whether the last frame drew the screen enlarged.
    pub(super) enlarged: Cell<bool>,
    pub(super) pan: ScrollHandle,
    /// The rows of the last marks that the enlarged screen was moved to.
    pub(super) revealed: Rc<Cell<Option<u64>>>,
    /// The time line as painted last.
    pub(super) rail: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl PlayerView {
    pub(super) fn new(reel: Reel, first: Command, said: Option<String>) -> Self {
        let asked = match &first {
            Command::SeekPlace { place, quote } => Some((*place, quote.clone())),
            Command::Seek(at) => Some((
                Place {
                    uid: reel.uid(),
                    at: *at,
                    seq: 0,
                },
                None,
            )),
            _ => None,
        };
        let mut view = Self {
            stage: reel.stage(),
            reel,
            picture: None,
            timeline: None,
            said,
            asked: asked.clone(),
            speed: SPEEDS[0],
            drag: None,
            sought: None,
            wanted: None,
            card: None,
            zoom: Zoom::default(),
            enlarged: Cell::new(false),
            pan: ScrollHandle::new(),
            revealed: Rc::default(),
            rail: Rc::default(),
        };
        let sent = view.reel.send(first);
        view.sought = asked.map(|(place, _)| (sent, place.at));
        view
    }

    pub(super) fn uid(&self) -> TerminalUid {
        self.reel.uid()
    }

    /// The words that were looked for when it opened.
    pub(super) fn quote(&self) -> Option<Arc<str>> {
        self.asked.as_ref().and_then(|(_, quote)| quote.clone())
    }

    /// Takes what the worker has; whether anything is new.
    pub(super) fn poll(&mut self) -> bool {
        let stage = self.reel.stage();
        let mut changed = std::mem::replace(&mut self.stage, stage) != stage;
        let picture = self.reel.picture();
        if !same(&picture, &self.picture) {
            self.picture = picture;
            changed = true;
        }
        if let Some(picture) = &self.picture {
            let after = |sent: u64| picture.generation >= sent;
            if self.sought.is_some_and(|(sent, _)| after(sent)) {
                self.sought = None;
            }
            if self.wanted.is_some_and(|(sent, _)| after(sent)) {
                self.wanted = None;
            }
        }
        let timeline = self.reel.timeline();
        if !same(&timeline, &self.timeline) {
            self.timeline = timeline;
            changed = true;
        }
        changed
    }

    /// The whole recording, as soon as anything of it is known.
    pub(super) fn track(&self) -> Option<Track> {
        let span = match (&self.timeline, &self.picture) {
            (Some(timeline), _) => timeline.span,
            (None, Some(picture)) => picture.span,
            (None, None) => return None,
        };
        Some(Track::new(span.from, span.to))
    }

    /// The moment to show: under the finger, asked for, or on the screen.
    pub(super) fn at(&self) -> Option<Moment> {
        if let (Some(drag), Some(track)) = (&self.drag, self.track()) {
            return Some(drag.at(track));
        }
        self.sought
            .map(|(_, at)| at)
            .or_else(|| self.picture.as_ref().map(|picture| picture.at))
    }

    pub(super) fn playing(&self) -> bool {
        self.wanted.map_or_else(
            || {
                self.picture
                    .as_ref()
                    .is_some_and(|picture| picture.playing.is_some())
            },
            |(_, playing)| playing,
        )
    }

    fn seek(&mut self, at: Moment) {
        self.sought = Some((self.reel.send(Command::Seek(at)), at));
    }

    pub(super) fn play(&mut self) {
        // At the end there is nothing left: it starts over.
        if let (Some(track), Some(at)) = (self.track(), self.at())
            && at >= track.to
        {
            self.seek(track.from);
        }
        let sent = self.reel.send(Command::Play { speed: self.speed });
        self.wanted = Some((sent, true));
    }

    pub(super) fn pause(&mut self) {
        if self.playing() {
            self.wanted = Some((self.reel.send(Command::Pause), false));
        }
    }

    pub(super) fn toggle(&mut self) {
        if self.playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub(super) fn choose_speed(&mut self, speed: f32) {
        self.speed = speed;
        if self.playing() {
            self.wanted = Some((self.reel.send(Command::Play { speed }), true));
        }
    }

    pub(super) fn step(&mut self, direction: Direction) {
        self.sought = None;
        self.wanted = Some((self.reel.send(Command::Step(direction)), false));
    }

    pub(super) fn toggle_zoom(&mut self) {
        self.zoom = if self.enlarged.get() {
            Zoom::Whole
        } else {
            Zoom::Legible
        };
        self.revealed.set(None);
    }

    fn rail(&self) -> Option<Rail> {
        self.rail.get().map(|bounds| Rail {
            left: bounds.left().into(),
            width: bounds.size.width.into(),
            middle: bounds.center().y.into(),
        })
    }

    /// A finger or the pointer came down on the time line.
    pub(super) fn grab(&mut self, x: f32) {
        let (Some(track), Some(rail)) = (self.track(), self.rail()) else {
            return;
        };
        let before = self.at().unwrap_or(track.from);
        let drag = Drag::start(track, rail, x, before);
        self.drag = Some(drag);
        self.seek(drag.at(track));
    }

    pub(super) fn drag_to(&mut self, x: f32, y: f32) {
        let (Some(track), Some(rail)) = (self.track(), self.rail()) else {
            return;
        };
        let Some(drag) = &mut self.drag else { return };
        let before = drag.at(track);
        let at = drag.follow(track, rail, x, y);
        if at != before {
            self.seek(at);
        }
    }

    pub(super) fn let_go(&mut self) {
        self.drag = None;
    }

    /// The system took the finger away: back to where it was.
    pub(super) fn give_up(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.seek(drag.before);
        }
    }
}

fn same<T>(one: &Option<Arc<T>>, other: &Option<Arc<T>>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => Arc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

impl Smoke {
    /// The host and the terminal of the open recording, as they are listed.
    pub(super) fn played(&self) -> Option<(&HostState, &Shown)> {
        let uid = self.shell.night.player()?.uid();
        self.shell.night.state.hosts.iter().find_map(|host| {
            let shown = host.terminals.iter().find(|shown| shown.uid == uid)?;
            Some((host, shown))
        })
    }

    pub(super) fn with_player(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut PlayerView),
    ) {
        if let Some(player) = self.shell.night.player_mut() {
            change(player);
            cx.notify();
        }
    }

    pub(super) fn player_key(&mut self, key: &str, held: bool, cx: &mut Context<Self>) {
        self.with_player(cx, |player| match key {
            "space" if !held => player.toggle(),
            "left" => player.step(Direction::Before),
            "right" => player.step(Direction::After),
            "up" | "down" if !held => {
                let now = SPEEDS
                    .iter()
                    .position(|speed| *speed == player.speed)
                    .unwrap_or(0);
                let next = if key == "up" {
                    (now + 1).min(SPEEDS.len() - 1)
                } else {
                    now.saturating_sub(1)
                };
                player.choose_speed(SPEEDS[next]);
            }
            _ => {}
        });
    }

    /// Closes the menu or the question; whether one was open.
    pub(super) fn close_player_card(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self
            .shell
            .night
            .player_mut()
            .and_then(|player| player.card.take())
            .is_some();
        if open {
            cx.notify();
        }
        open
    }

    pub(super) fn paused_by_owner(&self) -> bool {
        self.played().is_some_and(|(_, shown)| shown.paused)
    }

    pub(super) fn control_recording(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some((target, uid)) = self
            .played()
            .map(|(host, shown)| (host.target.clone(), shown.uid))
        else {
            return;
        };
        let night = &mut self.shell.night;
        night.feed.control(&self.recordings, &target, uid, action);
        if let Some(player) = night.player_mut() {
            player.card = None;
        }
        cx.notify();
    }

    /// The same recording as text, around the moment shown.
    pub(super) fn read_as_text(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(player) = self.shell.night.player() else {
            return;
        };
        let shown = player.picture.as_ref().and_then(|picture| picture.place);
        let quote = |place: &Place| {
            player
                .asked
                .as_ref()
                .filter(|(asked, _)| asked == place)
                .and_then(|(_, quote)| quote.clone())
        };
        let (place, quote) = match shown {
            Some(place) => (place, quote(&place)),
            None => match player.asked.clone() {
                Some(asked) => asked,
                None => return,
            },
        };
        self.open_text(place, quote, window, cx);
    }

    /// An imported record has no screens: what was asked for opens as text.
    pub(super) fn text_instead(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let only_text = self
            .shell
            .night
            .player()
            .is_some_and(|player| matches!(player.stage, Stage::Text(_)));
        if only_text {
            self.read_as_text(window, cx);
        }
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
