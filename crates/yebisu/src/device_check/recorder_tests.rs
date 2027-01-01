//! Text, places and keys: what a session's record says of them.
use super::{
    rig::{FIELD, Rig, commit, dropped_key, h1, judge, key, mark},
    *,
};
use gpui::{Bounds, EntityInputHandler, TestAppContext, px, size};
use sheprd_client::protocol::ClientPaneInputEvent;
use yebisu_check::{
    checks::{Check, Pattern, Verdict},
    event::{KeyPhase, LinkState, Outcome},
};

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
        rig.received(),
        [ClientPaneInputEvent::TextCommit(SENTENCE.into())]
    );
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
                accepted: true,
                at: None,
                client: None,
                retired: false
            },
        ]
    );
}

/// The headless text system gives Japanese next to no width, so the clause is
/// Latin here; the glyphs are the painter's either way.
const ROMAJI: &str = "kyouhanihongowo";

fn on_clause() -> Check {
    Check::CandidateOnClause {
        slack: 2.0,
        after: None,
        edge: None,
        field: None,
        range: yebisu_check::checks::Span::Middle,
        shape: None,
    }
}

fn candidates(events: &[Event]) -> Vec<&Event> {
    events
        .iter()
        .filter(|event| {
            let uikit = yebisu_check::event::Asker::Uikit;
            matches!(event, Event::Candidate { asked_by, .. } if *asked_by == uikit)
        })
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
            ..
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
    assert_eq!(
        rig.received(),
        [],
        "accepted: false means that nothing went out"
    );
    let discarded = Check::CompositionDiscarded {
        field: FIELD,
        same_again: false,
    };
    assert_eq!(judge(&discarded, &events), Verdict::Pass);
    let across = Pattern::Discarded { field: None };
    assert!(matches!(
        judge(
            &Check::CompositionSurvives {
                across,
                times: 1,
                field: FIELD
            },
            &events
        ),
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
    let focus = |field, takes_text| Event::Focus {
        field,
        takes_text,
        client: None,
        responder: None,
    };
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

/// The clause moves on the screen after UIKit was told its place: no answer
/// was wrong, and the record says that the last one is old.
#[gpui::test]
fn a_place_that_moved_since_is_old_and_not_wrong(cx: &mut TestAppContext) {
    let place = |place: Option<&str>| Event::Screen {
        key: "candidate_place".into(),
        value: place.into(),
    };
    let mut rig = Rig::new(cx, &h1());
    rig.mark(ROMAJI, 4..6);
    rig.events();
    rig.ask(4..6);
    let asked = rig.events();
    assert!(asked.contains(&place(Some("current"))), "{asked:?}");
    // A program moves its cursor down two rows; the next frames follow it.
    rig.ui(|this, _, cx| {
        let shown = this.terminal.live.surface.as_deref();
        let mut surface = shown.cloned().unwrap_or_else(|| panic!("surface"));
        if let Some(cursor) = &mut surface.frame.cursor {
            cursor.y += 2;
        }
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        cx.notify();
    });
    std::thread::sleep(place::SETTLE);
    rig.frame();
    let moved = rig.events();
    assert!(moved.contains(&place(Some("old"))), "{moved:?}");
    assert!(candidates(&moved).is_empty(), "nobody asked: {moved:?}");
    rig.ask(4..6);
    rig.commit(ROMAJI);
    let events = rig.events();
    assert!(events.contains(&place(Some("current"))), "{events:?}");
    assert!(events.contains(&place(None)), "{events:?}");
    assert_eq!(judge(&on_clause(), &events), Verdict::Pending);
}

/// The prompt stands near the left top corner, so the clause has the same place
/// in both orientations. UIKit's question after the turn must be in the record
/// all the same, behind the turn, and the one from before it must not come back.
#[gpui::test]
fn a_question_after_a_rotation_is_recorded_though_the_answer_is_the_same(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.mark(ROMAJI, 4..6);
    rig.ask(4..6);
    rig.events();
    for (width, height) in [(1000., 1200.), (1200., 1000.)] {
        rig.cx.simulate_resize(size(px(width), px(height)));
        rig.frame();
        let turned = rig.events();
        assert!(candidates(&turned).is_empty(), "nobody asked: {turned:?}");
        rig.ask(4..6);
        rig.ask(4..6);
        assert_eq!(candidates(&rig.events()).len(), 1, "asked, and once again");
    }
}

/// UIKit may ask as soon as the window has its new size, before yebisu painted
/// in it: that question is one after the turn.
#[gpui::test]
fn a_question_between_a_rotation_and_its_paint_comes_after_the_turn(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.mark(ROMAJI, 4..6);
    rig.ask(4..6);
    rig.events();
    let _asks = rig.ui(|_, window, cx| {
        cx.observe_window_bounds(window, |this, window, cx| {
            this.bounds_for_range(4..6, Bounds::default(), window, cx);
        })
    });
    rig.cx.simulate_resize(size(px(1000.), px(1200.)));
    rig.frame();
    let events = rig.events();
    let at = |is: fn(&Event) -> bool| events.iter().position(is);
    let turn = at(|event| matches!(event, Event::Geometry { .. }));
    let place = at(|event| matches!(event, Event::Candidate { .. }));
    assert!(turn.is_some() && turn < place, "{events:?}");
}

/// The app zoom takes its keys before any element hears of them.
#[gpui::test]
fn a_key_taken_by_an_observer_still_repeats(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.down("cmd-=", false);
    rig.down("cmd-=", true);
    rig.up("=");
    let zoom = || Outcome::Command("zoom".into());
    assert_eq!(
        rig.acts(),
        [
            key(KeyPhase::Down, "cmd-=", zoom()),
            key(KeyPhase::Repeat, "cmd-=", zoom()),
            key(KeyPhase::Up, "cmd-=", Outcome::Swallowed),
        ]
    );
}

/// The late commit of a composition on a practice host can reach the real host
/// that was selected before a frame showed it.
#[gpui::test]
fn a_host_selected_since_the_last_frame_is_already_real(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.mark("にほん", 0..3);
    rig.events();
    let view = rig.view.clone();
    rig.cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.select_host("me@harbor.example");
            this.terminal_focus.focus(window, cx);
            this.replace_text_in_range(None, "日本", window, cx);
            this.replace_and_mark_text_in_range(None, "ひみつ", None, window, cx);
        });
        let keystroke = gpui::Keystroke::parse("p").unwrap_or_default();
        window.dispatch_keystroke(keystroke, cx);
    });
    let record = format!("{:?}", rig.acts());
    for text in ["日本", "ひみつ", "\"p\""] {
        assert!(!record.contains(text), "{text} in {record}");
    }
}
