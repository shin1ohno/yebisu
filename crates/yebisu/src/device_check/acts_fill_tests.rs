//! What the app does in place of the hand before a gesture begins: a field with a
//! text, a selected text, a card, a page of the settings. On real practice hosts and
//! through the same functions as the hand's.
use super::super::{
    acts_run::tests::{Stage, View, launch, wait},
    bench_tests::turn,
    guard,
    prepared::{self, Prepared},
};
use super::*;
use crate::discard_recovery_tests::has_destination;
use gpui::{AppLifecyclePhase, TestAppContext, VisualTestContext};
use yebisu_check::event::{Event, Field, Origin, Outcome};

const H1: &str = r#"{"do":"open","host":"h1"}"#;
const H2: &str = r#"{"do":"open","host":"h2"}"#;

fn run(command: &str) -> String {
    format!(r#"{{"do":"run","command":"{command}"}}"#)
}

/// Opens `h1` and draws it, which the acts that look for a text need.
fn on_h1<'a>(stage: &Stage, cx: &'a mut TestAppContext) -> (View, &'a mut VisualTestContext) {
    let (view, cx) = launch(cx);
    stage.act(&view, cx, H1);
    wait(&view, cx, "the terminal", has_destination);
    (view, cx)
}

/// Waits until `text` is painted and can be found on the terminal.
#[track_caller]
fn painted(view: &View, cx: &mut VisualTestContext, text: &str) {
    wait(view, cx, text, |_| recorder::cells_of(text).is_some());
}

fn held_by(view: &View, cx: &mut VisualTestContext, field: Fillable) -> String {
    let held = view.read_with(cx, |this, cx| held(this, field, cx));
    held.unwrap_or_else(|error| panic!("{error}"))
}

/// The field holds the text with its caret behind it, whatever it held before, and
/// nothing in the record looks like a hand that typed it.
#[gpui::test]
fn a_field_is_filled_without_a_hand(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let start = stage.rig.events().len();
    stage.act(&view, cx, &run("find"));
    stage.act(&view, cx, r#"{"do":"fill","field":"find","text":"pre:"}"#);
    assert_eq!(held_by(&view, cx, Fillable::Find), "pre:");
    let caret = view.read_with(cx, |this, cx| {
        let bar = this.find.as_ref().unwrap_or_else(|| panic!("no Find"));
        bar.field.read(cx).input.selected.clone()
    });
    assert_eq!(caret, 4..4);
    // The same field again, with a text in it.
    stage.act(&view, cx, r#"{"do":"fill","field":"find","text":"末尾"}"#);
    assert_eq!(held_by(&view, cx, Fillable::Find), "末尾");
    stage.act(&view, cx, H1);
    stage.act(&view, cx, &run("command_palette"));
    for text in ["split", "分割"] {
        let act = format!(r#"{{"do":"fill","field":"palette","text":"{text}"}}"#);
        stage.act(&view, cx, &act);
        assert_eq!(held_by(&view, cx, Fillable::Palette), text);
    }
    stage.act(&view, cx, H1);
    stage.act(&view, cx, &run("edit_host"));
    for (field, text) in [
        ("form_name", "mikan momo"),
        ("form_ssh_options", "-J mikan@momo"),
    ] {
        let act = format!(r#"{{"do":"fill","field":"{field}","text":"{text}"}}"#);
        stage.act(&view, cx, &act);
    }
    assert_eq!(held_by(&view, cx, Fillable::FormName), "mikan momo");
    assert_eq!(
        held_by(&view, cx, Fillable::FormSshOptions),
        "-J mikan@momo"
    );
    let events = stage.rig.events().split_off(start);
    for event in &events {
        match event {
            Event::Mark { .. } | Event::Commit { .. } => panic!("a hand typed: {event:?}"),
            Event::Key { origin, .. } => assert_eq!(*origin, Origin::Synthetic, "{event:?}"),
            Event::Received { .. } => panic!("the terminal got {event:?}"),
            _ => {}
        }
    }
    let filled = events.iter().filter(|event| {
        matches!(event, Event::Key { outcome: Outcome::Command(name), .. }
            if name.starts_with("fill_"))
    });
    assert_eq!(filled.count(), 6);
}

/// The address of the prepared host is the owner's: it stands in the field and in no
/// event.
#[gpui::test]
fn the_prepared_hosts_address_reaches_the_field_and_no_event(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(&view, cx, &run("add_host"));
    let fill = r#"{"do":"fill","field":"form_host","text":"@x1"}"#;
    assert!(stage.try_act(&view, cx, fill).is_err(), "there is none yet");
    prepared::tests::pretend(Some(Prepared {
        x1: "somebody@mac-of-the-owner:4022".into(),
        ..Prepared::default()
    }));
    stage.act(&view, cx, fill);
    assert_eq!(
        held_by(&view, cx, Fillable::FormHost),
        "somebody@mac-of-the-owner:4022"
    );
    wait(&view, cx, "the form's facts", |_| {
        let told = |event: &Event| {
            matches!(event, Event::Screen { key, value }
                if key == "form.host.query" && value == "other")
        };
        stage.rig.events().iter().any(told)
    });
    let record = serde_json::to_string(&stage.rig.events()).unwrap_or_default();
    assert!(!record.contains("mac-of-the-owner"), "{record}");
    prepared::tests::pretend(None);
}

#[gpui::test]
fn a_field_that_is_not_open_is_not_filled(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    for field in [
        "find",
        "palette",
        "form_name",
        "form_ssh_options",
        "form_host",
    ] {
        let act = format!(r#"{{"do":"fill","field":"{field}","text":"x"}}"#);
        assert!(stage.try_act(&view, cx, &act).is_err(), "{field}");
    }
}

/// A word that the pane wraps, and one in the middle of the screen: what is selected
/// is exactly the text, as after a drag.
#[gpui::test]
fn a_printed_text_is_selected_as_by_a_pointer(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let wrapped = "mikan".repeat(60);
    for (text, place) in [
        ("日本語 ABC", r#","at":{"row":"middle","column":"centre"}"#),
        (wrapped.as_str(), r#","at":{}"#),
    ] {
        let print = format!(r#"{{"do":"print","host":"h1","text":"{text}"{place}}}"#);
        stage.act(&view, cx, &print);
        painted(&view, cx, text);
        let select = format!(r#"{{"do":"select","host":"h1","text":"{text}"}}"#);
        stage.act(&view, cx, &select);
        let copied = view.update(cx, |this, _| {
            let selection = this.handoff.selection.as_ref();
            let selection = selection.unwrap_or_else(|| panic!("nothing is selected"));
            assert!(!selection.dragging);
            let surface = this.terminal.live.surface.clone();
            selection.surface_text(&surface.unwrap_or_else(|| panic!("no surface")), false)
        });
        let copied = copied.unwrap_or_default().replace('\n', "");
        assert_eq!(copied, text);
    }
    let gone = r#"{"do":"select","host":"h1","text":"nowhere"}"#;
    assert!(stage.try_act(&view, cx, gone).is_err());
}

/// A surface that was still on its way takes a selection back. The gesture begins with
/// one all the same, and not before it is there again.
#[gpui::test]
fn a_selection_that_was_taken_back_is_made_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(
        &view,
        cx,
        r#"{"do":"print","host":"h1","text":"mikan momo","at":{}}"#,
    );
    painted(&view, cx, "mikan momo");
    let (turn, _alive) = turn();
    let done = view.update(cx, |_, cx| select("h1", "mikan momo", &turn, cx));
    let selected = |this: &Smoke| {
        let selection = this.handoff.selection.as_ref();
        selection.is_some_and(|selection| !selection.dragging)
    };
    wait(&view, cx, "a selection", selected);
    view.update(cx, |this, _| this.handoff.selection = None);
    assert!(!view.read_with(cx, |this, _| selected(this)));
    let mut answer = None;
    wait(&view, cx, "an answer", |_| {
        answer = done.try_recv().ok();
        answer.is_some()
    });
    assert!(matches!(answer, Some(Ok(()))), "{answer:?}");
    assert!(view.read_with(cx, |this, _| selected(this)));
}

fn card(view: &View, cx: &mut VisualTestContext) -> Option<u64> {
    let card = |this: &Smoke| {
        this.terminal
            .url_actions
            .card
            .as_ref()
            .map(|card| card.token)
    };
    view.read_with(cx, |this, _| card(this))
}

/// The card comes up again and again for the same address, and with `stay_here` an
/// address is recorded and not opened.
#[gpui::test]
fn a_link_card_is_shown_and_its_address_stays_here(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(
        &view,
        cx,
        r#"{"do":"shell","host":"h1","line":"links plain"}"#,
    );
    painted(&view, cx, "http://127.0.0.1:47156/plain?q=1");
    for stays in [true, false] {
        if stays {
            stage.act(&view, cx, r#"{"do":"stay_here"}"#);
        } else {
            guard::lift();
        }
        stage.act(&view, cx, &run("link_card"));
        let token = card(&view, cx).unwrap_or_else(|| panic!("no card"));
        let before = stage.rig.events().len();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.url_card_open(token, window, cx));
        });
        let opened = stage.rig.events().split_off(before);
        let opened = opened.iter().find_map(|event| match event {
            Event::Opened {
                address, accepted, ..
            } => Some((address.clone(), *accepted)),
            _ => None,
        });
        let address = "http://127.0.0.1:47156/plain?q=1".to_owned();
        assert_eq!(
            opened,
            Some((Some(address.clone()), stays.then_some(false)))
        );
        assert_eq!(cx.opened_url(), (!stays).then_some(address));
    }
}

/// How much of a long address the card hides: at its beginning below, after the finger
/// moved it above, and nothing any more when the card is gone.
#[gpui::test]
fn the_card_tells_how_much_of_an_address_it_cuts_off(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let shell = r#"{"do":"shell","host":"h1","line":"links long 1200"}"#;
    stage.act(&view, cx, shell);
    painted(&view, cx, "/long/");
    let cut = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let events = stage.rig.events();
        let of = |name: &str| {
            let told = events.iter().rev().find_map(|event| match event {
                Event::Screen { key, value } if key == name => Some(value.as_f64()),
                _ => None,
            });
            told.unwrap_or_else(|| panic!("nothing of {name}"))
        };
        (of("link_card.cut_above"), of("link_card.cut_below"))
    };
    stage.act(&view, cx, &run("link_card"));
    let (above, below) = cut(cx);
    assert_eq!(above, Some(0.0));
    assert!(below.is_some_and(|below| below > 20.0), "{below:?}");
    let address = cx.debug_bounds("url-card-target");
    let position = address.unwrap_or_else(|| panic!("no address")).center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-20.))),
        ..Default::default()
    });
    let (moved, left) = cut(cx);
    assert_eq!(moved, Some(20.0));
    assert_eq!(left, below.map(|below| below - 20.0));
    stage.act(&view, cx, H1);
    assert!(card(&view, cx).is_none(), "the card is gone");
    assert_eq!(cut(cx), (None, None));
}

/// The pages, the sheets and the modes that a gesture begins with. Each is there when
/// its act is done, and the next `open` finds the terminal as it was.
#[gpui::test]
fn the_app_shows_what_a_gesture_begins_with(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let is = |view: &View, cx: &mut VisualTestContext, what: &str, seen: fn(&Smoke) -> bool| {
        assert!(view.read_with(cx, |this, _| seen(this)), "{what}");
    };
    stage.act(&view, cx, &run("hosts"));
    is(&view, cx, "the sheet", |this| {
        this.shell.hosts_sheet.list_open
    });
    stage.act(&view, cx, &run("close_hosts"));
    is(&view, cx, "no sheet", |this| {
        !this.shell.hosts_sheet.visible()
    });
    for page in crate::settings_pages::Page::ALL {
        stage.act(&view, cx, &run(&format!("settings:{}", page.id())));
        let shown = view.read_with(cx, |this, _| (this.settings_modal, this.settings_page));
        assert_eq!(shown, (true, page));
    }
    stage.act(&view, cx, H1);
    is(&view, cx, "no settings", |this| !this.settings_modal);
    // Whatever it is now, it is on and then off.
    for _ in 0..2 {
        stage.act(&view, cx, &run("select_text_on"));
        is(&view, cx, "on", |this| this.handoff.select_mode);
    }
    for _ in 0..2 {
        stage.act(&view, cx, &run("select_text_off"));
        is(&view, cx, "off", |this| !this.handoff.select_mode);
    }
    stage.act(&view, cx, &run("hosts_screen"));
    is(&view, cx, "no terminal", |this| !this.terminal.open);
    stage.act(&view, cx, H1);
    is(&view, cx, "the terminal", |this| this.terminal.open);
    assert!(
        stage.try_act(&view, cx, &run("close_search")).is_err(),
        "none is open"
    );
}

/// A host that is there already comes to the front over its old link.
#[gpui::test]
fn a_host_is_shown_and_not_dialed(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    assert!(stage.try_act(&view, cx, &run("show_host:h2")).is_err());
    stage.act(&view, cx, H2);
    let dials = |stage: &Stage| {
        let events = stage.rig.events();
        let attached =
            |event: &&Event| matches!(event, Event::Request { method, .. } if method == "attach");
        events.iter().filter(attached).count()
    };
    let before = dials(&stage);
    for host in ["h1", "h2"] {
        stage.act(&view, cx, &run(&format!("show_host:{host}")));
        wait(&view, cx, host, |this| {
            this.terminal.live.connected
                && this.terminal.reconnect.target == practice::address(host)
        });
    }
    assert_eq!(dials(&stage), before);
}

/// The gestures with the prepared host go on from each other, and one that is repeated,
/// or comes after a pause, has to find it in front again. It is never dialed for that.
#[gpui::test]
fn the_prepared_host_is_shown_by_its_name(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let show = run("show_host:x1");
    assert!(
        stage.try_act(&view, cx, &show).is_err(),
        "there is none yet"
    );
    let address = "somebody@mac-of-the-owner:4022";
    prepared::tests::pretend(Some(Prepared {
        x1: address.into(),
        ..Prepared::default()
    }));
    let unknown = stage.try_act(&view, cx, &show).err();
    let why = unknown.map(|error| error.to_string()).unwrap_or_default();
    assert!(why.contains("x1 was not opened"), "{why}");
    view.update(cx, |this, _| {
        let hidden = crate::terminal_view::TerminalView::default();
        this.board.hidden.insert(address.into(), hidden);
    });
    stage.act(&view, cx, &show);
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, address);
        assert!(!this.terminal.live.connected);
    });
    prepared::tests::pretend(None);
}

/// The keyboard goes as by its own key: the terminal keeps the focus, so the next
/// letter of a hardware keyboard needs no tap.
#[gpui::test]
fn the_keyboard_goes_and_the_focus_stays(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(&view, cx, &run("focus_terminal"));
    stage.act(&view, cx, &run("hide_keyboard"));
    let focused = cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window));
    assert!(focused);
}

/// A composition that the gesture before threw away leaves the input paused until a
/// tap. The next gesture begins with a terminal that takes text.
#[gpui::test]
fn a_gesture_begins_with_an_input_that_is_not_paused(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    view.update(cx, |this, _| {
        this.terminal.input.mark("に", None);
        this.terminal.input.detach();
        assert!(this.terminal.input.requires_gesture());
    });
    stage.act(&view, cx, H1);
    wait(&view, cx, "an input that goes on", |this| {
        !this.terminal.input.requires_gesture()
    });
    view.update(cx, |this, _| this.terminal.input.hold_until_tap("held"));
    stage.act(&view, cx, H1);
    wait(&view, cx, "an input that is not held", |this| {
        this.terminal.input.held_until_tap().is_none()
    });
}

/// iPadOS counts the time once yebisu is away, and forgets the call when it is back
/// or the gesture is over.
#[gpui::test]
fn the_owner_is_called_back_only_while_he_is_away(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let told = || guard::tests::CALLED.take();
    recorder::lifecycle(AppLifecyclePhase::Background);
    assert_eq!(told(), [], "no gesture asked for it");
    stage.act(&view, cx, r#"{"do":"call_back","after_ms":25000}"#);
    recorder::lifecycle(AppLifecyclePhase::Inactive);
    assert_eq!(told(), []);
    recorder::lifecycle(AppLifecyclePhase::Background);
    assert_eq!(told(), [Some(Duration::from_secs(25))]);
    recorder::lifecycle(AppLifecyclePhase::Active);
    assert_eq!(told(), [None]);
    guard::lift();
    assert_eq!(told(), [None]);
    recorder::lifecycle(AppLifecyclePhase::Background);
    assert_eq!(told(), [], "the gesture is over");
    for wrong in [0, 600_000] {
        let act = format!(r#"{{"do":"call_back","after_ms":{wrong}}}"#);
        assert!(stage.try_act(&view, cx, &act).is_err());
    }
}

/// Without his permission the owner would wait on the Home screen for nothing. The app
/// says so before it sends him there.
#[gpui::test]
fn a_call_that_ipados_does_not_show_is_refused(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let call = r#"{"do":"call_back","after_ms":25000}"#;
    guard::tests::ALLOWED.set(false);
    let refused = stage.try_act(&view, cx, call);
    guard::tests::ALLOWED.set(true);
    let why = refused.err().map(|error| error.to_string());
    assert!(
        why.as_ref().is_some_and(|why| why.contains("notification")),
        "{why:?}"
    );
    stage.act(&view, cx, call);
    guard::lift();
}

/// The focus that the recorder names after a text was filled in is the field's.
#[gpui::test]
fn a_filled_field_has_the_focus(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(&view, cx, &run("find"));
    stage.act(&view, cx, r#"{"do":"fill","field":"find","text":"pre:"}"#);
    wait(&view, cx, "the focus of Find", |_| {
        let focus = |event: &Event| {
            matches!(
                event,
                Event::Focus {
                    field: Field::Find,
                    takes_text: true,
                    ..
                }
            )
        };
        stage.rig.events().iter().any(focus)
    });
}

/// A field that holds the text already, as in a repeated gesture, gets the focus and its
/// caret at the end all the same.
#[gpui::test]
fn a_field_that_has_the_text_already_gets_the_focus(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let fill = r#"{"do":"fill","field":"find","text":"pre:"}"#;
    stage.act(&view, cx, &run("find"));
    stage.act(&view, cx, fill);
    let caret = |view: &View, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let bar = this.find.as_ref().unwrap_or_else(|| panic!("no Find"));
                let field = bar.field.read(cx);
                (field.focus.is_focused(window), field.input.selected.clone())
            })
        })
    };
    assert_eq!(caret(&view, cx), (true, 4..4));
    stage.act(&view, cx, &run("focus_terminal"));
    view.update(cx, |this, cx| {
        let bar = this.find.as_ref().unwrap_or_else(|| panic!("no Find"));
        bar.field.update(cx, |field, _| field.input.selected = 0..0);
    });
    assert_eq!(caret(&view, cx), (false, 0..0));
    stage.act(&view, cx, fill);
    assert_eq!(held_by(&view, cx, Fillable::Find), "pre:");
    assert_eq!(caret(&view, cx), (true, 4..4));
}

/// The direction of the next split belongs to the gesture that chose it.
#[gpui::test]
fn a_split_direction_goes_back_with_the_gesture(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let direction = |view: &View, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let session = crate::actions::current_core_session(&this.terminal);
            let session = session.unwrap_or_else(|| panic!("no session"));
            let tab = session.tabs.iter().find(|tab| tab.active);
            tab.unwrap_or_else(|| panic!("no tab")).vertical
        })
    };
    stage.act(&view, cx, H2);
    let first = direction(&view, cx);
    stage.act(&view, cx, &run("toggle_split_direction"));
    wait(&view, cx, "the other direction", |this| {
        let session = crate::actions::current_core_session(&this.terminal);
        session.is_some_and(|session| session.tabs.iter().any(|tab| tab.vertical != first))
    });
    stage.act(&view, cx, H2);
    assert_eq!(direction(&view, cx), first);
}

/// A selection that the app made is none of the next gesture's, also where that one
/// prints nothing.
#[gpui::test]
fn a_selection_goes_with_its_gesture(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    let print = r#"{"do":"print","host":"h1","text":"mikan momo","at":{}}"#;
    stage.act(&view, cx, print);
    painted(&view, cx, "mikan momo");
    let select = r#"{"do":"select","host":"h1","text":"mikan momo"}"#;
    stage.act(&view, cx, select);
    view.update(cx, |_, cx| super::super::acts_run::tidy(cx));
    wait(&view, cx, "no selection", |this| {
        this.handoff.selection.is_none()
    });
}

/// A host that yebisu was never connected to: the act is done when the failure is on
/// the screen, and the host answers once it is back. The next gesture finds it there.
#[gpui::test]
fn a_host_that_was_never_there_is_opened_as_such(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1c","away":true}"#);
    let links = |stage: &Stage| {
        let events = stage.rig.events();
        let attached = |event: &&Event| matches!(event, Event::Request { host, method, .. } if host == "h1c" && method == "attach");
        events.iter().filter(attached).count()
    };
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, practice::address("h1c"));
        assert!(!this.terminal.live.connected && this.terminal.live.surface.is_none());
    });
    assert_eq!(links(&stage), 0);
    stage.act(&view, cx, r#"{"do":"restore","host":"h1c"}"#);
    stage.rig.wait("the host is back", |events| {
        events
            .iter()
            .any(|event| matches!(event, Event::Host { did, .. } if did == "restore"))
    });
    view.update(cx, |this, cx| {
        this.reset_redials();
        this.start_host_connection(practice::address("h1c"), cx);
    });
    wait(&view, cx, "the first link", |this| {
        this.terminal.live.connected
    });
    stage.act(&view, cx, r#"{"do":"open","host":"h1c"}"#);
    assert!(links(&stage) >= 1);
}

/// What the hand does before the host is back is the gesture, so the app goes on while a
/// dial is held, here as on the iPad, and the cue lets it go.
#[gpui::test]
fn a_dial_that_is_held_back_leaves_the_app_running(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    for act in [
        r#"{"do":"drop","host":"h1"}"#,
        r#"{"do":"fault","host":"h1","kind":{"slow_dial":60000}}"#,
        r#"{"do":"restore","host":"h1"}"#,
    ] {
        stage.act(&view, cx, act);
    }
    wait(&view, cx, "the link's end", |this| {
        !this.terminal.live.connected
    });
    view.update(cx, |this, cx| {
        this.reset_redials();
        this.start_host_connection(practice::address("h1"), cx);
    });
    wait(&view, cx, "the slow dial", |_| {
        let held =
            |event: &Event| matches!(event, Event::Host { did, .. } if did == "fault slow_dial");
        stage.rig.events().iter().any(held)
    });
    assert!(!view.read_with(cx, |this, _| this.terminal.live.connected));
    stage.act(&view, cx, r#"{"do":"let_go","host":"h1"}"#);
    wait(&view, cx, "the new link", |this| {
        this.terminal.live.connected
    });
}

/// A host that hangs looks connected to yebisu. The next gesture dials it anew.
#[gpui::test]
fn a_gesture_begins_behind_a_host_that_hung(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = on_h1(&stage, cx);
    for (open, host) in [(H1, "h1"), (H2, "h2")] {
        stage.act(&view, cx, open);
        let old = view.read_with(cx, |this, _| this.terminal.link.generation);
        stage.act(
            &view,
            cx,
            &format!(r#"{{"do":"fault","host":"{host}","kind":"silent"}}"#),
        );
        stage.act(&view, cx, open);
        let new = view.read_with(cx, |this, _| this.terminal.link.generation);
        assert_ne!(old, new, "{host}");
    }
}
