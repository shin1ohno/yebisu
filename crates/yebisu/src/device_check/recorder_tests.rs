//! The recorder over the real view and the mock Herdr 1 peer. The input
//! callbacks are the ones GPUI calls for UIKit; no test here shows how UIKit
//! itself behaves.
use super::{keys::Press, *};
use crate::{
    app::Smoke,
    device_check::{practice, tap::Tape},
    mock_peer,
};
use gpui::{
    Bounds, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput,
    TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::protocol::ClientMessage;
use std::{
    cell::Cell,
    ops::Range,
    sync::{MutexGuard, mpsc::Receiver},
    time::{Duration, Instant},
};
use yebisu_check::{
    checks::{Check, Pattern, Seen, Verdict},
    event::{KeyPhase, LinkState, Origin, Outcome, Stamped},
};

thread_local! {
    static PASTEBOARD: Cell<i64> = const { Cell::new(0) };
}

/// The test platform does not count what is put on its pasteboard.
pub(crate) fn wrote_pasteboard() {
    PASTEBOARD.set(PASTEBOARD.get() + 1);
}

/// The recorder's stand-in for `UIPasteboard.changeCount`.
pub(crate) fn pasteboard_count() -> Option<i64> {
    Some(PASTEBOARD.get())
}

/// A connected terminal with a running tape.
pub(crate) struct Rig<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) wire: Receiver<ClientMessage>,
    pub(crate) tape: Tape,
    _turn: Option<MutexGuard<'static, ()>>,
}

pub(crate) const FIELD: Field = Field::Terminal;

pub(crate) fn h1() -> String {
    practice::address("h1")
}

impl<'a> Rig<'a> {
    pub(crate) fn new(cx: &'a mut TestAppContext, address: &str) -> Self {
        let turn = tap::tests::turn();
        Self {
            _turn: Some(turn),
            ..Self::in_turn(cx, address)
        }
    }

    /// As [`Self::new`] for a caller that holds the turn.
    pub(crate) fn in_turn(cx: &'a mut TestAppContext, address: &str) -> Self {
        let peer = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        Self::with(cx, address, peer)
    }

    pub(crate) fn with(
        cx: &'a mut TestAppContext,
        address: &str,
        (client, wire): (sheprd_client::Client, Receiver<ClientMessage>),
    ) -> Self {
        PASTEBOARD.set(0);
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        view.update(cx, |this, _| {
            this.select_host(address);
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
            this.terminal.needs_focus = true;
        });
        cx.update(|window, _| window.activate_window());
        let mut rig = Self {
            view,
            cx,
            wire,
            tape: Tape::start(),
            _turn: None,
        };
        rig.until("ready", |this| {
            this.terminal.input.ready && this.handoff.stamp.is_some()
        });
        rig.cx.update(|window, _| window.refresh());
        rig.cx.run_until_parked();
        rig
    }

    #[track_caller]
    pub(crate) fn until(&mut self, what: &str, mut ready: impl FnMut(&mut Smoke) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.cx.run_until_parked();
            if self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                ready(this)
            }) {
                self.cx.run_until_parked();
                return;
            }
            assert!(Instant::now() < deadline, "timeout: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Runs `f` as one callback of UIKit would run, then draws.
    pub(crate) fn ui<R>(
        &mut self,
        f: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        let result = self
            .cx
            .update(|window, cx| view.update(cx, |this, cx| f(this, window, cx)));
        self.cx.run_until_parked();
        result
    }

    pub(crate) fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    pub(crate) fn mark(&mut self, text: &str, clause: Range<usize>) {
        self.ui(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, Some(clause), window, cx);
        });
    }

    pub(crate) fn commit(&mut self, text: &str) {
        self.ui(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
    }

    /// `firstRectForRange:` of UIKit.
    pub(crate) fn ask(&mut self, range: Range<usize>) -> Option<Bounds<gpui::Pixels>> {
        self.ui(|this, window, cx| this.bounds_for_range(range, Bounds::default(), window, cx))
    }

    pub(crate) fn down(&mut self, key: &'static str, held: bool) {
        let keystroke = Keystroke::parse(key)
            .unwrap_or_else(|e| panic!("key: {e}"))
            .with_simulated_ime();
        self.cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: held,
                    prefer_character_input: false,
                }),
                cx,
            );
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("key: {e}"));
        self.cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
        self.cx.run_until_parked();
    }

    /// What was recorded since the last call, without what the test machine's
    /// speed decides.
    pub(crate) fn events(&mut self) -> Vec<Event> {
        self.tape
            .take()
            .into_iter()
            .map(|(_, event)| event)
            .filter(|event| !matches!(event, Event::Stall { .. }))
            .collect()
    }

    /// The same without facts that last.
    pub(crate) fn acts(&mut self) -> Vec<Event> {
        self.events()
            .into_iter()
            .filter(|event| {
                !matches!(
                    event,
                    Event::Screen { .. }
                        | Event::Geometry { .. }
                        | Event::Keyboard { .. }
                        | Event::Link { .. }
                        | Event::Focus { .. }
                )
            })
            .collect()
    }

    /// Another controller moves the host's focus.
    pub(crate) fn switch_pane(&mut self, pane: &str) {
        let pane = pane.to_owned();
        self.view.update(self.cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut snapshot = live
                .snapshot
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            snapshot.focused_pane_id = Some(pane);
            live.snapshot = Some(std::sync::Arc::new(snapshot));
            live.dirty = true;
        });
        self.until("the other pane", |this| this.handoff.stamp.is_some());
    }

    pub(crate) fn disconnect(&mut self) {
        self.view.update(self.cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            live.apply(sheprd_client::ClientEvent::Disconnected {
                reason: "test".into(),
                ssh: None,
            });
        });
        self.until("disconnected", |this| !this.terminal.live.connected);
        self.frame();
    }
}

impl Rig<'_> {
    /// A finished selection over the first five cells of the screen.
    pub(crate) fn select_first_word(&mut self) {
        self.ui(|this, _, cx| {
            this.sync_handoff();
            let surface = this.terminal.live.surface.as_ref();
            let frame = surface.unwrap_or_else(|| panic!("surface")).frame.clone();
            this.handoff.selection = Some(crate::handoff::Selection {
                frame: std::sync::Arc::new(frame),
                anchor: (0, 0),
                end: (4, 0),
                dragging: false,
            });
            cx.notify();
        });
        self.frame();
    }
}

/// `events` as a gesture's record.
pub(crate) fn judge(check: &Check, events: &[Event]) -> Verdict {
    let record: Vec<Stamped> = events
        .iter()
        .zip(1..)
        .map(|(event, seq)| Stamped {
            ms: seq,
            seq,
            event: event.clone(),
        })
        .collect();
    check.judge(&Seen::new(&record, 0))
}

fn key(phase: KeyPhase, chord: &str, outcome: Outcome) -> Event {
    Event::Key {
        phase,
        chord: chord.into(),
        origin: Origin::Synthetic,
        outcome,
    }
}

fn mark(text: &str, clause: (usize, usize), accepted: bool) -> Event {
    Event::Mark {
        field: FIELD,
        text: text.into(),
        selected: Some(clause),
        accepted,
    }
}

fn commit(text: &str, composing: bool, accepted: bool) -> Event {
    Event::Commit {
        field: FIELD,
        text: text.into(),
        composing,
        accepted,
    }
}

fn dropped_key(why: &str) -> Outcome {
    Outcome::Dropped(why.into())
}

const SENTENCE: &str = "今日は日本語を";

#[gpui::test]
fn a_sentence_with_a_moved_clause_is_recorded_from_kana_to_commit(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("きょうはにほんごを", 9..9);
    rig.mark(SENTENCE, 0..3);
    rig.mark(SENTENCE, 3..6);
    rig.commit(SENTENCE);
    let events = rig.acts();
    assert_eq!(
        events,
        [
            mark("きょうはにほんごを", (9, 9), true),
            mark(SENTENCE, (0, 3), true),
            mark(SENTENCE, (3, 6), true),
            commit(SENTENCE, true, true),
        ]
    );
    let middle = Check::MiddleClause { field: FIELD };
    assert_eq!(judge(&middle, &events), Verdict::Pass);
    assert_eq!(judge(&middle, &events[..2]), Verdict::Pending);
}

#[gpui::test]
fn text_without_a_composition_is_a_commit_of_its_own(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.commit("a");
    rig.commit("dictated words");
    assert_eq!(
        rig.acts(),
        [
            commit("a", false, true),
            commit("dictated words", false, true)
        ]
    );
}

/// UIKit deletes and retypes inside the marked text with plain replacements,
/// and takes a composition back with an empty one.
#[gpui::test]
fn an_edit_inside_the_marked_text_is_no_commit(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("かなな", 3..3);
    rig.ui(|this, window, cx| this.replace_text_in_range(Some(2..3), "", window, cx));
    rig.commit("");
    assert_eq!(
        rig.acts(),
        [
            mark("かなな", (3, 3), true),
            mark("かな", (2, 2), true),
            Event::Mark {
                field: FIELD,
                text: String::new(),
                selected: None,
                accepted: true
            },
        ]
    );
}

/// The headless text system gives Japanese next to no width, so the clause is
/// Latin here; the glyphs are the painter's either way.
const ROMAJI: &str = "kyouhanihongowo";

fn on_clause() -> Check {
    Check::CandidateOnClause { slack: 2.0 }
}

fn candidates(events: &[Event]) -> Vec<&Event> {
    events
        .iter()
        .filter(|event| matches!(event, Event::Candidate { .. }))
        .collect()
}

#[gpui::test]
fn a_clause_is_offered_where_its_glyphs_were_painted(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark(ROMAJI, 4..6);
    let offered = rig.ask(4..6).unwrap_or_else(|| panic!("no place"));
    rig.ask(4..4); // GPUI's own question about the caret
    rig.ask(4..6); // the same answer again
    let events = rig.acts();
    let [
        Event::Candidate {
            range,
            offered: told,
            painted: Some(painted),
            area,
        },
    ] = candidates(&events)[..]
    else {
        panic!("one place expected: {events:?}");
    };
    assert_eq!(*range, (4, 6));
    assert_eq!(told.x, f32::from(offered.left()));
    assert!(told.near(painted, 0.5) && painted.w > 1.0, "{events:?}");
    assert!(area.holds(told, 0.0) && area.w > 500.0);
    assert_eq!(judge(&on_clause(), &events), Verdict::Pass);
}

/// UIKit asks in the callback that set the text, before it is painted.
#[gpui::test]
fn a_question_before_the_paint_waits_for_it(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.mark("ky", 2..2);
    rig.events();
    rig.ui(|this, window, cx| {
        this.replace_and_mark_text_in_range(None, ROMAJI, Some(4..6), window, cx);
        this.bounds_for_range(4..6, Bounds::default(), window, cx);
    });
    let events = rig.acts();
    assert_eq!(judge(&on_clause(), &events), Verdict::Pass, "{events:?}");
}

/// The place is computed from other coordinates than the paint: the offered
/// and the painted rectangle must not agree with each other just because one
/// function made both.
#[gpui::test]
fn a_wrong_place_is_recorded_once_it_had_time_to_be_corrected(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.mark(ROMAJI, 4..6);
    rig.events();
    rig.ui(|this, window, cx| {
        this.terminal.geometry.grid.origin.x += px(40.);
        this.bounds_for_range(4..6, Bounds::default(), window, cx);
    });
    assert!(candidates(&rig.acts()).is_empty(), "UIKit may ask again");
    std::thread::sleep(place::SETTLE);
    rig.frame();
    let events = rig.acts();
    assert!(
        matches!(judge(&on_clause(), &events), Verdict::Fail { .. }),
        "{events:?}"
    );
}

#[gpui::test]
fn a_composition_is_discarded_when_the_host_moves_to_another_pane(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("にほん", 0..3);
    rig.switch_pane("w1:p2");
    rig.commit("日本");
    let events = rig.acts();
    assert_eq!(
        events,
        [
            mark("にほん", (0, 3), true),
            Event::Discard {
                field: FIELD,
                why: "pane changed".into()
            },
            commit("日本", false, false),
        ]
    );
    let discarded = Check::CompositionDiscarded { field: FIELD };
    assert_eq!(judge(&discarded, &events), Verdict::Pass);
    let across = Pattern::Discarded { field: None };
    assert!(matches!(
        judge(&Check::CompositionSurvives { across }, &events),
        Verdict::Fail { .. } | Verdict::Pending
    ));
}

#[gpui::test]
fn control_c_is_recorded_before_what_it_does_to_a_composition(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.down("ctrl-c", false);
    rig.up("ctrl-c");
    rig.mark("にほん", 3..3);
    rig.down("ctrl-c", false);
    rig.up("c"); // Control was let go first
    assert_eq!(
        rig.acts(),
        [
            key(KeyPhase::Down, "ctrl-c", Outcome::Terminal),
            key(KeyPhase::Up, "ctrl-c", Outcome::Swallowed),
            mark("にほん", (3, 3), true),
            key(KeyPhase::Down, "ctrl-c", Outcome::Terminal),
            Event::Discard {
                field: FIELD,
                why: "control key".into()
            },
            key(KeyPhase::Up, "ctrl-c", Outcome::Swallowed),
        ]
    );
}

#[gpui::test]
fn a_held_arrow_repeats_until_its_release(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    // The host asks for key reports, so the release goes to it too.
    rig.view.update(rig.cx, |this, _| {
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        live.keyboard_report_all = true;
        live.dirty = true;
    });
    rig.until("key reports", |this| this.terminal.input.report_all);
    rig.events();
    rig.down("up", false);
    rig.down("up", true);
    rig.down("up", true);
    rig.up("up");
    let events = rig.acts();
    assert_eq!(
        events,
        [
            key(KeyPhase::Down, "up", Outcome::Terminal),
            key(KeyPhase::Repeat, "up", Outcome::Terminal),
            key(KeyPhase::Repeat, "up", Outcome::Terminal),
            key(KeyPhase::Up, "up", Outcome::Terminal),
        ]
    );
    let repeats = Check::RepeatsUntilRelease {
        chord: "up".into(),
        min: 2,
    };
    assert_eq!(judge(&repeats, &events), Verdict::Pass);
    assert_eq!(judge(&repeats, &events[..3]), Verdict::Pending);
}

#[gpui::test]
fn a_key_nothing_can_take_says_why(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.disconnect();
    rig.events();
    rig.down("enter", false);
    rig.down("ctrl-d", false);
    rig.down("a", false);
    rig.commit("a"); // UIKit types it all the same
    let gone = dropped_key("key_dropped_no_destination");
    assert_eq!(
        rig.acts(),
        [
            key(KeyPhase::Down, "enter", gone.clone()),
            key(KeyPhase::Down, "ctrl-d", gone.clone()),
            key(KeyPhase::Down, "a", gone),
            commit("a", false, false),
        ]
    );
}

#[gpui::test]
fn a_printable_key_is_left_to_uikit_and_arrives_as_text(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.down("a", false);
    rig.commit("a");
    rig.up("a");
    assert_eq!(
        rig.acts(),
        [
            key(KeyPhase::Down, "a", Outcome::InputMethod),
            commit("a", false, true),
            key(KeyPhase::Up, "a", Outcome::InputMethod),
        ]
    );
}

#[gpui::test]
fn a_command_is_named_and_a_field_of_yebisu_keeps_its_keys(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.down("cmd-shift-p", false);
    rig.frame();
    rig.down("down", false);
    let events = rig.events();
    let keys: Vec<_> = events
        .iter()
        .filter(|event| matches!(event, Event::Key { .. }))
        .cloned()
        .collect();
    assert_eq!(
        keys,
        [
            key(
                KeyPhase::Down,
                "cmd-shift-p",
                Outcome::Command("command_palette".into())
            ),
            key(KeyPhase::Down, "down", Outcome::Field),
        ]
    );
    let focus = |field, takes_text| Event::Focus { field, takes_text };
    assert!(events.contains(&focus(Field::Palette, true)), "{events:?}");
}

/// Rule 5, over the same events that carry text for a practice host.
#[gpui::test]
fn a_real_host_yields_no_text(cx: &mut TestAppContext) {
    const ADDRESS: &str = "somebody@secret-host.example";
    let mut rig = Rig::new(cx, ADDRESS);
    rig.view.update(rig.cx, |this, _| {
        this.setup.hosts = vec![ADDRESS.into()];
    });
    rig.frame();
    rig.mark("ひみつの", 0..4);
    rig.ask(0..4);
    rig.commit("秘密の");
    rig.commit("password");
    rig.down("p", false);
    rig.up("p");
    rig.down("ctrl-c", false);
    rig.select_first_word();
    rig.ui(|this, _, cx| this.copy_selection(cx));
    rig.disconnect();
    rig.commit("password");
    let events = rig.events();
    let texts = events.iter().filter(|event| {
        matches!(
            event,
            Event::Mark { .. }
                | Event::Commit { .. }
                | Event::Candidate { .. }
                | Event::Selection { text: Some(_), .. }
                | Event::Clipboard { text: Some(_), .. }
        )
    });
    assert_eq!(texts.count(), 0, "{events:?}");
    let record = format!("{events:?}");
    for secret in ["ひみつ", "秘密", "password", "secret-host", "somebody"] {
        assert!(!record.contains(secret), "{secret} in {record}");
    }
    // Its keys that are no text, its link and its geometry are still there.
    assert!(events.contains(&key(KeyPhase::Down, "ctrl-c", Outcome::Terminal)));
    assert!(!events.iter().any(|event| matches!(event,
        Event::Key { chord, .. } if chord == "p")));
    assert!(events.iter().any(|event| matches!(event,
        Event::Link { host, state: LinkState::Connected, .. } if host == "saved")));
    assert!(events.contains(&Event::Screen {
        key: "host".into(),
        value: "withheld".into()
    }));
}

#[test]
fn only_a_practice_host_and_yebisus_own_fields_may_be_recorded() {
    use super::privacy::may_record;
    let saved = ["me@studio.example".to_owned(), "studio".to_owned()];
    let shown = ["test@practice.invalid".to_owned()];
    let may = |field, target: &str, text: &str| may_record(field, target, text, &shown, &saved);
    let (practice, real) = (h1(), "me@studio.example");
    for field in [Field::Terminal, Field::Find, Field::Rename, Field::Nowhere] {
        assert!(may(field, &practice, "text"), "{field:?}");
        assert!(!may(field, real, "text"), "{field:?}");
        assert!(!may(field, "", "text"), "{field:?} without a host");
    }
    assert!(!may(Field::Terminal, "h1@practice.invalid.example", "x"));
    for field in [Field::Palette, Field::Search, Field::Settings] {
        assert!(may(field, real, "split"), "{field:?}");
        assert!(!may(field, real, "open studio"), "{field:?} names a host");
    }
    for field in [Field::HostForm, Field::SettingsFile] {
        assert!(may(field, &practice, "にほん"), "{field:?}");
        assert!(may(field, &practice, "test@pra"), "{field:?} as asked");
        assert!(
            !may(field, &practice, "practice"),
            "{field:?} not its start"
        );
        assert!(!may(field, &practice, "me@other"), "{field:?}");
    }
}

#[test]
fn a_saved_host_is_known_by_every_name_it_has() {
    use super::privacy::{names_saved, saved_names};
    let hosts = [
        ("me@studio.home.example", "Atelier"),
        ("h1@practice.invalid", "h1"),
    ];
    let names = saved_names(hosts.map(|(at, name)| (at, name.to_owned())).into_iter());
    assert_eq!(
        names,
        [
            "me@studio.home.example",
            "studio.home.example",
            "studio",
            "Atelier"
        ]
    );
    assert!(names_saved("{\"title\":\"Close Atelier\"}", &names));
    assert!(!names_saved("h1@practice.invalid", &names));
}

/// The table in the module's header.
#[test]
fn only_a_new_press_in_the_ledger_is_a_hardware_key() {
    use super::keys::origin;
    let press = Press {
        fresh: true,
        ..Press::default()
    };
    let keyed = |keyed, before| Press {
        keyed,
        before,
        ..press
    };
    assert_eq!(origin(keyed(1, 0)), Origin::Hardware);
    assert_eq!(origin(keyed(2, 1)), Origin::Hardware, "a second key");
    // The software keyboard's Return: no press, or only one lost long ago.
    assert_eq!(origin(keyed(0, 0)), Origin::Software);
    assert_eq!(origin(keyed(1, 1)), Origin::Software);
    let edit = |press| Press {
        native_edit: true,
        chord: true,
        ..press
    };
    assert_eq!(
        origin(edit(keyed(0, 0))),
        Origin::Menu,
        "picked by a finger"
    );
    assert_eq!(origin(edit(keyed(1, 1))), Origin::Hardware, "Command held");
    let lost = Press {
        fresh: false,
        ..edit(keyed(1, 1))
    };
    assert_eq!(
        origin(lost),
        Origin::Menu,
        "a Command whose release was lost"
    );
    let unseen = Press {
        key_state_only: true,
        ..press
    };
    assert_eq!(origin(unseen), Origin::Menu);
}

#[gpui::test]
fn the_ledger_is_compared_with_what_it_held_before_the_key(cx: &mut TestAppContext) {
    use super::keys::pretend;
    let ledger = |keyed| {
        pretend::set(Some(Press {
            keyed,
            fresh: true,
            ..Press::default()
        }))
    };
    let mut rig = Rig::new(cx, &h1());
    let origins = |rig: &mut Rig| -> Vec<(KeyPhase, Origin)> {
        rig.acts()
            .into_iter()
            .filter_map(|event| match event {
                Event::Key { phase, origin, .. } => Some((phase, origin)),
                _ => None,
            })
            .collect()
    };
    ledger(0);
    rig.down("enter", false);
    rig.up("enter");
    rig.events();
    // A press in the ledger, repeated and released.
    ledger(1);
    rig.down("up", false);
    rig.down("up", true);
    ledger(0);
    rig.up("up");
    // Return of the software keyboard, with a press lost before it.
    ledger(1);
    rig.up("f13");
    rig.down("enter", false);
    rig.up("enter");
    assert_eq!(
        origins(&mut rig),
        [
            (KeyPhase::Down, Origin::Hardware),
            (KeyPhase::Repeat, Origin::Hardware),
            (KeyPhase::Up, Origin::Hardware),
            // A release alone: UIKit kept the press for its input method.
            (KeyPhase::Up, Origin::Hardware),
            (KeyPhase::Down, Origin::Software),
            (KeyPhase::Up, Origin::Software),
        ]
    );
    pretend::set(None);
}

#[gpui::test]
fn a_new_tape_gets_every_fact_once_and_then_only_changes(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = Tape::start();
    rig.frame();
    rig.frame(); // Who takes text is known once a frame was drawn.
    let first = rig.events();
    let count = |events: &[Event], kind: fn(&Event) -> bool| {
        events.iter().filter(|event| kind(event)).count()
    };
    let facts: [(&str, fn(&Event) -> bool); 5] = [
        (
            "geometry",
            |e| matches!(e, Event::Geometry { columns, rows, .. } if *columns > 20 && *rows > 10),
        ),
        ("focus", |e| {
            matches!(
                e,
                Event::Focus {
                    field: Field::Terminal,
                    ..
                }
            )
        }),
        ("keyboard", |e| matches!(e, Event::Keyboard { .. })),
        (
            "link",
            |e| matches!(e, Event::Link { host, state: LinkState::Connected, .. } if host == "h1"),
        ),
        ("selection", |e| {
            matches!(e, Event::Selection { text: None, .. })
        }),
    ];
    for (name, kind) in facts {
        assert!(count(&first, kind) >= 1, "{name} missing in {first:?}");
    }
    assert!(
        count(&first, |e| matches!(e, Event::Screen { .. })) > 20,
        "{first:?}"
    );
    rig.frame();
    let again = rig.events();
    assert_eq!(again, [], "nothing changed");
    rig.cx.simulate_resize(size(px(700.), px(1000.)));
    rig.frame();
    let turned = rig.events();
    let rotated = |events: &[Event]| {
        judge(
            &Check::Seen {
                what: Pattern::Rotated,
                times: yebisu_check::checks::Times::Exactly(1),
            },
            events,
        )
    };
    let both: Vec<Event> = first.into_iter().chain(turned).collect();
    assert_eq!(rotated(&both), Verdict::Pass, "{both:?}");
}
