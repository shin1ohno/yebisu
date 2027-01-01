//! The hand at the session's card: it starts the session, goes through the
//! setup pages, answers the questions and reads what the session wrote.
use super::{
    ipad::{Bends, Ipad},
    keyboard::Confirms,
};
use crate::{
    app::Smoke,
    device_check::{
        auto::changed,
        bench_tests::{json, scratch},
        runner_step::Phase,
        store::{EVENTS, RESULTS},
        view_model::Card,
    },
    settings::SettingsHost,
};
use gpui::{TestAppContext, TouchPhase, point, px};
use std::{path::PathBuf, time::Duration};
use yebisu_check::{
    catalog::{Catalog, Gesture},
    result::{Build, ClaimResult},
    session::Standing,
};

/// A finger that lies still for longer than this does not flick.
const RESTS: Duration = Duration::from_millis(120);

/// Who plays, and what is wrong.
#[derive(Clone, Copy, Default)]
pub(super) struct Player {
    /// The input comes from a test, with no press and no finger behind it.
    pub(super) synthetic: bool,
    pub(super) bends: Bends,
    /// How iPadOS hands over what it composed.
    pub(super) confirms: Confirms,
    /// Another iPad, upright, in points.
    pub(super) screen: Option<(f32, f32)>,
    /// The owner changed every setting that the app has, and types `\` with
    /// Option and the key `¥`.
    pub(super) own_ways: bool,
}

pub(super) struct Hand<'a> {
    pub(super) ipad: Ipad<'a>,
    root: PathBuf,
}

/// What a session left in its `results.json`.
pub(super) struct Results {
    pub(super) build: Build,
    pub(super) claims: Vec<ClaimResult>,
    /// The session's directory, which goes with this.
    pub(super) dir: PathBuf,
    root: PathBuf,
}

impl Drop for Results {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl<'a> Hand<'a> {
    /// Opens the app with `catalog`, as the build with the session starts it,
    /// and begins the session with a finger.
    pub(super) fn begin(catalog: Catalog, player: Player, cx: &'a mut TestAppContext) -> Self {
        let root = scratch("hand");
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        let mut ipad = Ipad::new(view, cx, player.bends);
        ipad.keyboard.synthetic = player.synthetic;
        ipad.keyboard.confirms = player.confirms;
        ipad.ledger();
        ipad.keyboard.yen = player.own_ways;
        ipad.screen = player.screen.unwrap_or(ipad.screen);
        if player.own_ways {
            let values = changed();
            let zoom = values.text_scale.window_factor();
            ipad.screen = (ipad.screen.0 / zoom, ipad.screen.1 / zoom);
            ipad.app(|this, _, _| this.text_scale.platform = zoom);
            crate::settings::save_copy(&root.join("state"), &values)
                .unwrap_or_else(|error| panic!("settings: {error}"));
        }
        ipad.upright();
        let settings = SettingsHost::open(root.join("state"))
            .unwrap_or_else(|error| panic!("settings: {error}"));
        let sessions = root.join("sessions");
        ipad.app(|this, _, cx| {
            this.follow_lifecycle(cx);
            this.settings = Some(settings);
            this.setup.hosts = vec!["owner@own-host".into()];
            this.setup.loaded = true;
            this.start_device_check_in(sessions, Some(catalog), None, cx);
        });
        let mut hand = Self { ipad, root };
        hand.ipad.must(
            "the start page",
            |ipad| matches!(card(ipad), Some(Card::Start(start)) if start.ready),
        );
        hand.finger_on("device-check-begin");
        hand
    }

    /// Goes on to the next turn of the hand and returns its gesture; `None`
    /// at the end of the session.
    pub(super) fn turn(&mut self) -> Option<Gesture> {
        self.ipad.must("the next card", |ipad| {
            doing(ipad) || matches!(card(ipad), Some(Card::Setup(_) | Card::Summary(_)))
        });
        if matches!(card(&mut self.ipad), Some(Card::Setup(_))) {
            self.finger_on("device-check-ready");
            self.ipad.must("the hand's turn", doing);
        }
        let gesture = gesture(&mut self.ipad)?;
        self.ipad.count_texts_anew();
        self.ipad.keyboard.japanese = gesture.stage == "ime";
        // The card is read before a hand moves.
        self.ipad.wait(700);
        Some(gesture)
    }

    /// Answers a question of the card with a finger on the choice.
    #[track_caller]
    pub(super) fn answer(&mut self, question: &str, choice: &str) {
        let Some(Card::Step(step)) = card(&mut self.ipad) else {
            panic!("no card to answer {question}")
        };
        let mut before = 0;
        for asked in &step.questions {
            if asked.id == question {
                let at = asked.choices.iter().position(|offer| offer.id == choice);
                let at = at.unwrap_or_else(|| panic!("{question} offers no {choice}"));
                self.finger_on(&format!("device-check-choice-{}", before + at));
                let answered = self.ipad.app(|this, _, _| {
                    let run = this.device_check.run();
                    run.is_none_or(|run| run.answers.get(question).is_some_and(|a| a == choice))
                });
                assert!(answered, "the tap did not answer {question}");
                return;
            }
            before += asked.choices.len();
        }
        panic!("the card does not ask {question}");
    }

    /// A finger on a control of the card. It scrolls to one out of sight.
    #[track_caller]
    pub(super) fn finger_on(&mut self, control: &str) {
        let control: &'static str = Box::leak(control.to_owned().into_boxed_str());
        for _ in 0..40 {
            let at = self.ipad.cx.debug_bounds(control);
            let at = at.unwrap_or_else(|| panic!("{control} is not on the card"));
            let card = self.ipad.cx.debug_bounds("device-check-card");
            // The header and the buttons at the end do not scroll.
            let body = card.map(|card| (card.top() + px(52.), card.bottom() - px(64.)));
            let fixed = !control.starts_with("device-check-choice");
            match body {
                Some((_, bottom)) if !fixed && at.bottom() > bottom => self.pan(px(-60.)),
                Some((top, _)) if !fixed && at.top() < top => self.pan(px(60.)),
                _ => return self.ipad.touch(at.center()),
            }
        }
        panic!("{control} stays out of sight");
    }

    /// A finger moves the card's text by `by`.
    fn pan(&mut self, by: gpui::Pixels) {
        let Some(card) = self.ipad.cx.debug_bounds("device-check-card") else {
            return;
        };
        let from = card.center();
        self.ipad.contact(TouchPhase::Started, from);
        for step in 1..=4 {
            let at = from + point(px(0.), by * (step as f32 / 4.) * 1.5);
            self.ipad.contact(TouchPhase::Moved, at);
        }
        // GPUI tells a resting finger from a flick by its own clock. After a
        // flick the card still moves, and the next tap would only stop it.
        std::thread::sleep(RESTS);
        let end = from + point(px(0.), by * 1.5);
        self.ipad.contact(TouchPhase::Ended, end);
        self.ipad.wait(100);
    }

    /// Nobody does anything until the running gesture is over.
    pub(super) fn watch(&mut self) {
        let Some(gesture) = gesture(&mut self.ipad) else {
            return;
        };
        let limit = Duration::from_secs(u64::from(gesture.seconds) + 15);
        let patience = std::mem::replace(&mut self.ipad.patience, limit);
        let id = gesture.id;
        self.ipad.until(|ipad| {
            let now = self::gesture(ipad);
            now.is_none_or(|now| now.id != id)
        });
        self.ipad.patience = patience;
    }

    /// The hand is done: the gesture closes by itself, or the owner keeps its
    /// failure, or says that it did not work out.
    pub(super) fn close(&mut self, gesture: &Gesture) {
        // What the app does alone takes its own time.
        let patience = if gesture.alone {
            10 * (gesture.seconds + 15)
        } else {
            60
        };
        for _ in 0..patience {
            self.ipad.wait(100);
            if !self.still(gesture) {
                return;
            }
        }
        if self.standing() == Standing::Failed {
            self.finger_on("device-check-keep");
        } else {
            self.give_up(gesture);
        }
        assert!(!self.still(gesture), "{} stays", gesture.id);
    }

    /// 「今はできない」 with the first reason.
    pub(super) fn give_up(&mut self, gesture: &Gesture) {
        self.finger_on("device-check-cannot");
        self.finger_on("device-check-reason-0");
        assert!(!self.still(gesture), "{} stays", gesture.id);
    }

    /// Whether the card still shows `gesture`.
    fn still(&mut self, shown: &Gesture) -> bool {
        gesture(&mut self.ipad).is_some_and(|now| now.id == shown.id)
    }

    pub(super) fn standing(&mut self) -> Standing {
        self.ipad.app(|this, _, _| {
            let run = this.device_check.run();
            run.map_or(Standing::Finished, |run| run.session.standing())
        })
    }

    /// Reads what the finished session wrote.
    pub(super) fn results(mut self) -> Results {
        let sessions = self.root.join("sessions");
        let mut dir = PathBuf::new();
        self.ipad.must("the results", |_| {
            let found = std::fs::read_dir(&sessions).into_iter().flatten();
            dir = found
                .filter_map(|entry| Some(entry.ok()?.path()))
                .next()
                .unwrap_or_default();
            dir.join(RESULTS).is_file() && json(&dir.join(RESULTS))["finished"] == true
        });
        let all = json(&dir.join(RESULTS));
        let read = |part: &str| all[part].clone();
        let broken = |error: serde_json::Error| -> ! { panic!("results: {error}") };
        Results {
            build: serde_json::from_value(read("build")).unwrap_or_else(|error| broken(error)),
            claims: serde_json::from_value(read("claims")).unwrap_or_else(|error| broken(error)),
            dir,
            root: self.root,
        }
    }
}

impl Results {
    /// The session's log without the facts of the screen, for a failed test.
    pub(super) fn log(&self) -> String {
        let log = std::fs::read_to_string(self.dir.join(EVENTS)).unwrap_or_default();
        let told = log.lines().filter(|line| !line.contains(r#""k":"screen""#));
        told.collect::<Vec<_>>().join("\n")
    }
}

fn card(ipad: &mut Ipad<'_>) -> Option<Card> {
    ipad.app(|this, _, _| this.device_check.card.clone())
}

fn gesture(ipad: &mut Ipad<'_>) -> Option<Gesture> {
    ipad.app(|this, _, _| this.device_check.run()?.gesture().cloned())
}

/// The owner's turn, or the app could not arrange it: both end the waiting.
fn doing(ipad: &mut Ipad<'_>) -> bool {
    let phase = ipad.app(|this, _, _| this.device_check.run().map(|run| run.phase.clone()));
    match phase {
        Some(Phase::Broken(why)) => panic!("the app did not arrange the gesture: {why}"),
        phase => phase == Some(Phase::Doing),
    }
}
