//! Acts of the person that meet the reader with the state in its hands. Each
//! was dropped with "Host state busy", and what was typed next went into the
//! terminal the person meant to leave.
use super::LIMIT;
use crate::{
    app::Smoke,
    board::{Target, snapshot},
    input_port::tests::support::{Desk, terminal, terminal_on, texts},
    shell::{HerdrKind, rename::RenameObject, sidebar::view::SidebarTap, space_close::CloseTarget},
};
use gpui::{Context, TestAppContext, Window};
use sheprd_client::ClientEvent;
use sheprd_commands::Command;
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

/// The reader applies a publication, which takes it some frames. Meanwhile the
/// person does `act` and types `k`.
fn while_it_reads(desk: &mut Desk<'_>, act: impl FnOnce(&mut Desk<'_>)) {
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    act(desk);
    desk.press("k");
    desk.frames();
    drop(reader);
}

/// Does `act` as its button does: a failure is told in the status line.
fn tap(
    desk: &mut Desk<'_>,
    act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> crate::Result<()>,
) {
    desk.update(|this, window, cx| {
        act(this, window, cx).unwrap_or_else(|e| panic!("refused at once: {e}"));
        cx.notify();
    });
}

/// The peer answers what it was asked for, and nothing waits any more.
fn answered(desk: &mut Desk<'_>, pane: &str) {
    desk.until("the answer", |this| {
        let shown = snapshot(&this.terminal.live).and_then(|s| s.focused_pane_id.as_deref());
        !this.kept.waits()
            && this.terminal.navigating.is_none()
            && !this.typing_waits()
            && shown == Some(pane)
    });
}

fn generation(desk: &mut Desk<'_>) -> u64 {
    desk.update(|this, _, _| this.terminal.link.generation)
}

/// The keys of `command`, as UIKit names them.
fn shortcut(desk: &mut Desk<'_>, command: Command) -> &'static str {
    let keys = desk.update(|this, _, _| {
        let rows = crate::actions::catalog(&this.terminal);
        let row = rows.iter().find(|row| row.info.command == command);
        row.and_then(|row| row.shortcuts.first().copied())
    });
    let keys = keys.unwrap_or_else(|| panic!("no shortcut"));
    // It names the character that Shift makes of the key.
    keys.replace("shift-]", "}").leak()
}

/// A second tab, which has the focus. The name of its pane.
fn second_tab(desk: &mut Desk<'_>) -> String {
    tap(desk, |this, _, _| this.run_action(Command::Tab));
    desk.until("the tab", |this| this.terminal.navigating.is_none());
    assert_eq!(desk.requests(), ["tab.create"]);
    desk.update(|this, _, _| snapshot(&this.terminal.live)?.focused_pane_id.clone())
        .unwrap_or_else(|| panic!("no pane"))
}

#[gpui::test]
fn a_shortcut_waits_for_the_reader_and_the_letter_behind_it_follows(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let shortcut = shortcut(&mut desk, Command::NextPane);
    while_it_reads(&mut desk, |desk| desk.press(shortcut));
    answered(&mut desk, "w1:p3");
    assert_eq!(desk.requests(), ["pane.focus"], "once");
    assert_eq!(desk.received(), ["w1:p3:k"]);
    assert_eq!(desk.notice(), None);
}

/// It does not wait for the next poll, which is four frames later.
#[gpui::test]
fn an_act_runs_with_the_next_frame(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    while_it_reads(&mut desk, |desk| {
        tap(desk, |this, _, _| this.run_action(Command::NextPane));
    });
    desk.cx.update(Window::simulate_next_frame);
    desk.update(|this, _, _| {
        assert!(!this.kept.waits());
        assert!(this.terminal.navigating.is_some(), "it was sent");
    });
}

#[gpui::test]
fn a_tap_in_the_sidebar_waits_for_the_reader(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let generation = generation(&mut desk);
    let (host, boot) = (String::from("sandbox"), String::from("boot-v1"));
    for (row, asked, pane) in [
        (
            SidebarTap::Space {
                host: host.clone(),
                id: "w2".into(),
                boot: boot.clone(),
                generation,
            },
            "workspace.focus",
            "w2:p2",
        ),
        (
            SidebarTap::Agent {
                host,
                pane: "w1:p1".into(),
                boot,
                generation,
            },
            "pane.focus",
            "w1:p1",
        ),
    ] {
        while_it_reads(&mut desk, |desk| {
            tap(desk, |this, _, _| this.sidebar_tap(row));
        });
        answered(&mut desk, pane);
        assert_eq!(desk.requests(), [asked], "once");
        assert_eq!(desk.received(), [format!("{pane}:k")]);
        assert_eq!(desk.notice(), None);
    }
}

#[gpui::test]
fn a_tap_on_a_tab_waits_for_the_reader(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let generation = generation(&mut desk);
    second_tab(&mut desk);
    while_it_reads(&mut desk, |desk| {
        tap(desk, |this, _, _| {
            this.focus_tab("sandbox", "w1:t1", "boot-v1", generation)
        });
    });
    answered(&mut desk, "w1:p1");
    assert_eq!(desk.requests(), ["tab.focus"], "once");
    assert_eq!(desk.received(), ["w1:p1:k"]);
}

/// The × of the tab that is shown and of another one, and Close of a space.
/// What is typed behind it waits only if the terminal shown goes with it.
#[gpui::test]
fn a_close_waits_for_the_reader_and_is_sent_once(cx: &mut TestAppContext) {
    for (shown, asked) in [(true, "tab.close"), (false, "tab.close"), (true, "space")] {
        let mut desk = terminal(cx);
        let generation = generation(&mut desk);
        let second = second_tab(&mut desk);
        let tab = desk.update(|this, _, _| {
            let focused = snapshot(&this.terminal.live)?.focused_tab_id.clone()?;
            Some(if shown { focused } else { "w1:t1".into() })
        });
        let tab = tab.unwrap_or_else(|| panic!("no tab"));
        while_it_reads(&mut desk, |desk| {
            tap(desk, |this, _, _| match asked {
                "space" => this.close_space_now(&CloseTarget {
                    host: "sandbox".into(),
                    kind: HerdrKind::Herdr1,
                    boot: "boot-v1".into(),
                    generation,
                    space: "w1".into(),
                    name: "repo".into(),
                    asked: Vec::new(),
                    listed: None,
                }),
                _ => this.close_tab_by_id("sandbox", &tab, "boot-v1", generation),
            });
            desk.press("j");
            assert_eq!(desk.update(|this, _, _| this.typing_waits()), shown);
        });
        let pane = match (asked, shown) {
            ("space", _) => "w2:p2",
            (_, true) => "w1:p1",
            (_, false) => second.as_str(),
        };
        if shown {
            answered(&mut desk, pane);
        } else {
            // This peer moves the focus as it closes any tab.
            desk.until("the close", |this| {
                !this.kept.waits() && this.terminal.navigating.is_none()
            });
        }
        let method = if asked == "space" {
            "workspace.close"
        } else {
            asked
        };
        assert_eq!(desk.requests(), [method], "once");
        let typed = ["j", "k"].map(|key| format!("{pane}:{key}"));
        assert_eq!(desk.received(), typed, "{method}, {shown}");
        assert_eq!(desk.notice(), None);
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// A new name moves nobody: what is typed behind it goes out at once.
#[gpui::test]
fn a_new_name_waits_for_the_reader_and_is_sent_once(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let target = desk.update(|this, _, _| this.rename_target(RenameObject::Space("w1".into())));
    let target = target.unwrap_or_else(|| panic!("no space to rename"));
    while_it_reads(&mut desk, |desk| {
        desk.update(|this, _, cx| this.send_rename(&target, "ship", cx));
        desk.press("k");
        assert!(!desk.update(|this, _, _| this.typing_waits()), "k waits");
    });
    desk.until("the name", |this| !this.kept.waits());
    assert_eq!(desk.requests(), ["workspace.rename"], "once");
    assert_eq!(desk.received(), ["w1:p1:k", "w1:p1:k"]);
    assert_eq!(desk.notice(), None);
}

/// It runs before a request that was asked for after it, whose letters go on
/// waiting for their own answer.
#[gpui::test]
fn a_new_name_ends_no_other_wait(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let target = desk.update(|this, _, _| this.rename_target(RenameObject::Space("w1".into())));
    let target = target.unwrap_or_else(|| panic!("no space to rename"));
    for (frames, pane, back) in [(0, "w1:p3", "w1:p1"), (1, "w1:p1", "w1:p3")] {
        while_it_reads(&mut desk, |desk| {
            desk.update(|this, _, cx| this.send_rename(&target, ["ship", "boat"][frames], cx));
            tap(desk, |this, _, _| this.run_action(Command::NextPane));
            // However often the reader is asked, the order holds.
            for _ in 0..frames {
                desk.cx.update(Window::simulate_next_frame);
            }
        });
        answered(&mut desk, pane);
        assert_eq!(desk.requests(), ["workspace.rename", "pane.focus"]);
        assert_eq!(desk.received(), [format!("{pane}:k")], "not {back}");
    }
}

/// The reader is done, and the first act waits for its frame still.
#[gpui::test]
fn a_later_act_stays_behind_one_that_waits(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let target = desk.update(|this, _, _| this.rename_target(RenameObject::Space("w1".into())));
    let target = target.unwrap_or_else(|| panic!("no space to rename"));
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    desk.before_a_frame(|desk| {
        desk.update(|this, _, cx| this.send_rename(&target, "ship", cx));
        drop(reader);
        tap(desk, |this, _, _| this.run_action(Command::NextPane));
    });
    answered(&mut desk, "w1:p3");
    assert_eq!(desk.requests(), ["workspace.rename", "pane.focus"]);
}

/// Zoom is a request as well, and leaves the cursor in its terminal.
#[gpui::test]
fn a_zoom_waits_for_the_reader_and_no_letter_for_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    while_it_reads(&mut desk, |desk| {
        tap(desk, |this, _, _| this.run_action(Command::Zoom));
        desk.press("j");
        assert!(!desk.update(|this, _, _| this.typing_waits()), "j waits");
    });
    desk.until("the zoom", |this| !this.kept.waits());
    assert_eq!(desk.requests(), ["pane.zoom"], "once");
    assert_eq!(desk.received(), ["w1:p1:j", "w1:p1:k"]);
}

/// Two in a row while the reader is busy are what they are while it is free:
/// one request at a time, and the second is refused at once. The person sees
/// that until the next key, and what is typed goes where the first one leads.
#[gpui::test]
fn a_second_act_is_refused_as_ever_and_the_first_one_counts(cx: &mut TestAppContext) {
    for busy in [false, true] {
        let mut desk = terminal(cx);
        let first = shortcut(&mut desk, Command::NextPane);
        let second = shortcut(&mut desk, Command::Tab);
        let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
        let reader = busy.then(|| inbox.lock().unwrap_or_else(PoisonError::into_inner));
        desk.press(first);
        desk.press("j");
        desk.press(second);
        let told = desk.notice();
        let words = told.as_deref().unwrap_or_else(|| panic!("nobody was told"));
        assert!(words.starts_with("New Tab: "), "busy: {busy}: {words}");
        desk.frames();
        drop(reader);
        answered(&mut desk, "w1:p3");
        assert_eq!(desk.notice(), told, "busy: {busy}");
        desk.press("k");
        assert_eq!(desk.notice(), None);
        assert_eq!(desk.requests(), ["pane.focus"], "busy: {busy}");
        assert_eq!(desk.received(), ["w1:p3:j", "w1:p3:k"], "busy: {busy}");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// Refused aloud, with what was typed behind it, and not done after all.
fn it_is_over(desk: &mut Desk<'_>, why: &str) {
    assert!(desk.notice().is_some(), "{why}: nobody was told");
    desk.update(|this, _, _| {
        assert!(!this.kept.waits(), "{why}: the act waits");
        assert!(!this.typing_waits(), "{why}: the letter waits");
        assert!(this.input_port.core.is_idle(), "{why}: the core holds it");
    });
}

/// No letter waits for ever: not for a reader that hangs, and not for a frame
/// that does not come. Either way the poll ends it, and what was asked for is
/// not done minutes later.
#[gpui::test]
fn an_act_waits_for_some_seconds_only(cx: &mut TestAppContext) {
    for hangs in [true, false] {
        let mut desk = terminal(cx);
        let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
        let mut reader = Some(inbox.lock().unwrap_or_else(PoisonError::into_inner));
        let mut pressed = Instant::now();
        let act = |desk: &mut Desk<'_>| {
            tap(desk, |this, _, _| this.run_action(Command::NextPane));
            desk.press("k");
            Instant::now()
        };
        if hangs {
            pressed = act(&mut desk);
            desk.frames(); // each asks the reader once more
        }
        desk.before_a_frame(|desk| {
            if !hangs {
                pressed = act(desk);
                reader = None;
            }
            let soon = pressed + LIMIT - Duration::from_secs(1);
            desk.update(|this, _, cx| this.poll_input_transport(soon, cx));
            assert!(desk.update(|this, _, _| this.kept.waits()), "given up");
            assert_eq!(desk.notice(), None);
            desk.update(|this, _, cx| {
                this.poll_input_transport(pressed + LIMIT, cx);
                this.sync_input(None, cx); // as `poll_terminal` does
            });
            it_is_over(desk, if hangs { "a hang" } else { "no frame" });
        });
        drop(reader);
        desk.frames();
        desk.press("a");
        assert_eq!(desk.received(), ["w1:p1:a"]);
        assert_eq!(desk.requests(), [""; 0]);
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// The connection ends while the act waits: the host closes it, or the app goes
/// to the background. The next one is not asked for what the last one was.
#[gpui::test]
fn an_act_ends_with_its_connection(cx: &mut TestAppContext) {
    for background in [false, true] {
        let mut desk = terminal(cx);
        let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
        let mut reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
        tap(&mut desk, |this, _, _| this.run_action(Command::NextPane));
        desk.press("k");
        if background {
            desk.update(|this, _, _| this.suspend_links());
        } else {
            reader.apply(ClientEvent::Disconnected {
                reason: "the host went away".into(),
                ssh: None,
            });
        }
        drop(reader);
        desk.view.update(desk.cx, |this, cx| this.poll_terminal(cx));
        desk.frames();
        it_is_over(&mut desk, if background { "background" } else { "lost" });
        let (client, wire) = desk.next_peer_keeping_the_old();
        desk.update(|this, _, _| this.terminal.reconnect.suspended = false);
        desk.install(client);
        desk.until("the connection", Smoke::typing_is_live);
        desk.press("a");
        assert_eq!(desk.received(), ["w1:p1:a"]);
        assert_eq!(desk.requests(), [""; 0]);
        assert_eq!(texts(&wire), [""; 0], "the old one");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// The person goes to another host before the reader is done. The act was for
/// the host that is left: it is refused aloud with what was typed for it, and
/// neither host is asked for anything.
#[gpui::test]
fn an_act_is_refused_once_another_host_is_shown(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    while_it_reads(&mut desk, |desk| {
        tap(desk, |this, _, _| this.run_action(Command::NextPane));
        desk.press("j");
        assert!(desk.update(|this, _, _| this.typing_waits()));
        assert_eq!(desk.notice(), None);
        desk.update(|this, _, cx| {
            this.select_host("other-host");
            cx.notify();
        });
        desk.frames();
        assert!(desk.notice().is_some(), "nobody was told");
    });
    let (client, left) = desk.next_peer_keeping_the_old();
    desk.install(client);
    desk.until("the other host", Smoke::typing_is_live);
    assert_eq!(desk.received(), ["w1:p1:k"], "typed for the other host");
    assert_eq!(desk.requests(), [""; 0]);
    assert_eq!(texts(&left), [""; 0], "the host that was left");
}

/// A row of one host is tapped and then one of another, whose reader is busy as
/// well. The second is no second request to the first host: it counts, and the
/// first one is over.
#[gpui::test]
fn an_act_for_another_host_takes_the_place_of_the_first(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let first = generation(&mut desk);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    desk.update(|this, _, _| this.select_host("other-host"));
    let (client, wire) = desk.next_peer_keeping_the_old();
    desk.install(client);
    desk.until("the other host", Smoke::typing_is_live);
    let second = generation(&mut desk);
    let row = |host: &'static str, generation| {
        move |this: &mut Smoke, _: &mut Window, _: &mut Context<Smoke>| {
            let target = Target::Agent("w2:p2".into());
            this.navigate_board(host, target, "boot-v1", generation)
        }
    };
    let reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    while_it_reads(&mut desk, |desk| {
        desk.cx.update(|window, cx| {
            desk.view.update(cx, |this, cx| {
                for act in [row("other-host", second), row("sandbox", first)] {
                    act(this, window, cx).unwrap_or_else(|e| panic!("refused: {e}"));
                }
                cx.notify();
            });
        });
    });
    drop(reader);
    desk.until("the first host", |this| {
        !this.kept.waits() && this.terminal.navigating.is_none() && !this.typing_waits()
    });
    let other = std::mem::replace(&mut desk.wire, wire);
    assert_eq!(desk.received(), ["w2:p2:k"]);
    assert_eq!(desk.requests(), ["pane.focus"]);
    assert_eq!(texts(&other), [""; 0]);
}

/// What the reader was busy with: another client moved the focus. A shortcut
/// is about the tab the person saw, and closes no other one.
#[gpui::test]
fn a_shortcut_does_nothing_to_what_the_person_did_not_see(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let mut reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    tap(&mut desk, |this, _, _| this.run_action(Command::CloseTab));
    desk.press("k");
    if let Some(shown) = reader.snapshot.as_mut() {
        let shown = Arc::make_mut(shown);
        shown.focused_workspace_id = Some("w2".into());
        shown.focused_tab_id = Some("w2:t1".into());
        shown.focused_pane_id = Some("w2:p2".into());
    }
    reader.dirty = true;
    drop(reader);
    desk.until("the end of it", |this| !this.kept.waits());
    assert!(desk.notice().is_some(), "nobody was told");
    assert!(!desk.update(|this, _, _| this.typing_waits()));
    assert_eq!(desk.requests(), [""; 0]);
    assert_eq!(desk.received(), [""; 0], "k was for what the act leads to");
}

/// It is refused for its own reasons as well, in the same words as at once.
#[gpui::test]
fn an_act_that_waited_is_refused_in_its_own_words(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let generation = generation(&mut desk);
    let gone = Target::Agent("w9:p9".into());
    let at_once = desk.update(|this, _, _| {
        this.navigate_board("sandbox", gone.clone(), "boot-v1", generation)
            .err()
            .map(|error| error.to_string())
    });
    while_it_reads(&mut desk, |desk| {
        tap(desk, |this, _, _| {
            this.navigate_board("sandbox", gone, "boot-v1", generation)
        });
    });
    desk.until("the end of it", |this| !this.kept.waits());
    let status = desk.update(|this, _, _| this.terminal.live.status.clone());
    assert_eq!(Some(status), at_once);
    assert!(desk.notice().is_some(), "k was lost in silence");
    desk.press("a");
    assert_eq!(desk.received(), ["w1:p1:a"], "typing goes on here");
    assert_eq!(desk.requests(), [""; 0]);
}

/// With nothing typed behind it as well: a shortcut says so where every one
/// does, and that does not go with the next frame.
#[gpui::test]
fn an_act_that_waited_in_vain_is_told(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let keys = shortcut(&mut desk, Command::NextPane);
    let mut reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    desk.press(keys);
    assert_eq!(desk.notice(), None);
    reader.connected = false;
    drop(reader);
    desk.frames();
    desk.update(|this, _, _| assert!(!this.kept.waits()));
    let told = desk.notice();
    assert!(told.is_some_and(|told| told.contains("Host unavailable")));
}

/// Find waits no longer than the others, and says so. The query typed for it
/// does not fall through to the program.
#[gpui::test]
fn find_waits_for_some_seconds_only(cx: &mut TestAppContext) {
    let (client, wire) = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = terminal_on(cx, client, wire);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let reader = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    desk.update(|this, window, cx| this.open_find(window, cx));
    desk.press("k");
    desk.update(|this, _, cx| {
        assert!(this.find_asked());
        this.poll_input_transport(Instant::now() + LIMIT, cx);
    });
    desk.frames();
    drop(reader);
    desk.frames();
    desk.update(|this, _, _| assert!(!this.find_asked()));
    assert!(desk.notice().is_some(), "nobody was told");
    assert_eq!(desk.received(), [""; 0]);
}

/// A reader that broke down never lets go of the state: nothing waits for it.
#[gpui::test]
fn an_act_does_not_wait_for_a_reader_that_broke_down(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let broken = std::thread::spawn(move || {
        let _state = inbox.lock();
        panic!("a reader breaks down, as this test wants");
    });
    assert!(broken.join().is_err());
    desk.update(|this, _, _| {
        assert!(this.run_action(Command::NextPane).is_err());
        assert!(!this.kept.waits());
    });
}
