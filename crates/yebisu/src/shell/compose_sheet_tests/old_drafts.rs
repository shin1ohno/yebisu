//! Every place for a draft is taken: Compose offers to delete the ones whose
//! terminals are gone, and no other.
use super::*;
use crate::shell::{close_ask::What, herdr2_frame::CoreStatus};
use std::collections::BTreeSet;
use yebisu_parity::compose::{DraftKey, MAX_DRAFTS, Msg};

fn draft(host: &str, target: &str) -> DraftKey {
    DraftKey {
        host: host.into(),
        target: target.into(),
    }
}

/// Fills the desk: `keys`, and then drafts for a host that is not connected.
fn fill(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, keys: &[DraftKey]) {
    let elsewhere =
        (keys.len()..MAX_DRAFTS).map(|n| draft("1:elsewhere", &format!("pane:w1:p{n}")));
    view.update(cx, |this, _| {
        for key in keys.iter().cloned().chain(elsewhere) {
            let desk = &mut this.shell.compose.desk;
            let sheet = desk.open(&key, true);
            let mut sheet = sheet.unwrap_or_else(|error| panic!("{key:?}: {error}"));
            sheet.update(Msg::Paste("not sent yet".into()));
            let kept = desk.keep(&sheet);
            kept.unwrap_or_else(|error| panic!("{key:?}: {error}"));
        }
        assert_eq!(desk_keys(this).len(), MAX_DRAFTS);
    });
}

fn desk_keys(this: &Smoke) -> BTreeSet<DraftKey> {
    let drafts = this.shell.compose.desk.drafts().iter();
    drafts.map(|(key, _)| key.clone()).collect()
}

/// The question on the screen: its title, and how many drafts it deletes.
fn question(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext) -> (String, usize) {
    assert!(cx.debug_bounds("close-ask").is_some(), "nothing is asked");
    view.read_with(cx, |this, _| {
        assert!(!this.compose_open());
        let ask = this.shell.close.ask.as_ref();
        let ask = ask.unwrap_or_else(|| panic!("no question"));
        let What::Drafts(keys) = &ask.what else {
            panic!("{:?}", ask.what);
        };
        (ask.title.clone(), keys.len())
    })
}

/// The terminals that a Herdr 2 host listed last; these fixtures do not poll.
fn list(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, addresses: &[&str]) {
    let listed = addresses.iter().map(|address| CoreStatus {
        address: (*address).into(),
        status: None,
    });
    view.read_with(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no core"));
        core.statuses_mailbox().publish(listed.collect());
    });
}

/// The draft's key of the terminal on the screen.
fn front(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext) -> DraftKey {
    view.read_with(cx, |this, _| {
        let front = this.compose_destination();
        let front = front.unwrap_or_else(|| panic!("no terminal"));
        this.compose_key(&target_of(&front))
    })
}

fn press_compose(cx: &mut gpui::VisualTestContext) {
    cx.simulate_keystrokes("cmd-e");
    cx.run_until_parked();
}

#[gpui::test]
fn only_drafts_of_terminals_that_are_gone_are_deleted_after_a_question(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        let (host, live, gone) = if core {
            ("2:compose-core", "pane:t2", ["pane:t90", "pane:t91"])
        } else {
            ("1:compose", "pane:w2:p2", ["pane:w1:p90", "pane:w9:p1"])
        };
        // A popup is on no list, and neither are the terminals of another
        // session or of a machine that the core cannot reach now.
        let mut stays = vec![draft(host, live), draft(host, "popup:x")];
        if core {
            stays.push(draft(host, "pane:box/t7"));
            stays.push(draft("2:compose-core\0work", "pane:t90"));
        }
        let gone = gone.map(|id| draft(host, id));
        fill(&view, cx, &[&stays[..], &gone[..]].concat());
        if core {
            list(&view, cx, &["t1", "t2"]);
        }

        press_compose(cx);
        assert_eq!(
            question(&view, cx),
            ("Delete 2 old drafts?".into(), 2),
            "core {core}"
        );
        // Cancel, and a tap beside the question, delete nothing.
        tap(cx, "close-ask-cancel");
        assert!(cx.debug_bounds("close-ask").is_none());
        view.read_with(cx, |this, _| {
            assert_eq!(desk_keys(this).len(), MAX_DRAFTS);
            assert!(!this.compose_open());
        });

        press_compose(cx);
        assert_eq!(question(&view, cx).1, 2);
        // A terminal came back while the question was read.
        let back = front(&view, cx);
        view.update(cx, |this, _| {
            let ask = this.shell.close.ask.as_mut();
            match ask.map(|ask| &mut ask.what) {
                Some(What::Drafts(keys)) => keys.extend([back, stays[0].clone()]),
                other => panic!("{other:?}"),
            }
        });
        tap(cx, "close-ask-confirm");
        until(&view, cx, |this| this.compose_open());
        view.read_with(cx, |this, _| {
            let left = desk_keys(this);
            assert_eq!(left.len(), MAX_DRAFTS - 2, "core {core}");
            assert!(stays.iter().all(|key| left.contains(key)), "{left:?}");
            assert!(gone.iter().all(|key| !left.contains(key)));
        });
        // There is room for this message now.
        type_text(&view, cx, "hello");
        press_return(&view, cx, false);
        send(&view, cx);
        assert_eq!(peer.wait(&view, cx, 1), ["paste:hello"], "core {core}");
    }
}

/// Return answers the question, as it does the ones about closing.
#[gpui::test]
fn return_deletes_the_old_drafts_and_opens_the_sheet(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    fill(&view, cx, &[draft("1:compose", "pane:w9:p1")]);
    press_compose(cx);
    assert_eq!(question(&view, cx), ("Delete 1 old draft?".into(), 1));
    cx.simulate_keystrokes("enter");
    until(&view, cx, |this| this.compose_open());
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

/// With no draft that is known to be useless, Compose says what to do and
/// offers nothing to delete.
#[gpui::test]
fn without_old_drafts_the_full_list_is_said_and_kept(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    fill(&view, cx, &[draft("1:compose", "pane:w2:p2")]);
    press_compose(cx);
    assert_eq!(
        question(&view, cx),
        ("No place for another draft".into(), 0)
    );
    assert!(cx.debug_bounds("close-ask-confirm").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.shell.close.ask.is_none() && !this.compose_open());
        assert_eq!(desk_keys(this).len(), MAX_DRAFTS);
    });
    // The keys are the terminal's again.
    until(&view, cx, |this| this.terminal.input.ready);
    cx.simulate_keystrokes("enter");
    assert_eq!(peer.wait(&view, cx, 1), ["key:enter"]);
}

/// What is not known is not gone: no list came yet, an empty one, or the
/// connection went.
#[gpui::test]
fn drafts_stay_while_the_host_does_not_say_what_it_has(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, true);
    let gone = draft("2:compose-core", "pane:t90");
    let old = |cx: &mut gpui::VisualTestContext| {
        view.update(cx, |this, _| {
            this.ask_about_old_drafts();
            match this.shell.close.ask.take().map(|ask| ask.what) {
                Some(What::Drafts(keys)) => keys,
                other => panic!("{other:?}"),
            }
        })
    };
    fill(&view, cx, std::slice::from_ref(&gone));
    assert_eq!(old(cx), [], "no list came");
    list(&view, cx, &[]);
    assert_eq!(old(cx), [], "an empty list");
    list(&view, cx, &["t1"]);
    assert_eq!(old(cx), [gone]);
    // The terminal on the screen is younger than the list.
    let young = front(&view, cx);
    view.update(cx, |this, _| {
        let desk = &mut this.shell.compose.desk;
        let discarded = desk.discard(&draft("1:elsewhere", "pane:w1:p5"));
        assert_eq!(discarded, Ok(()));
        let sheet = desk.open(&young, true);
        let mut sheet = sheet.unwrap_or_else(|error| panic!("{error}"));
        sheet.update(Msg::Paste("young".into()));
        assert_eq!(desk.keep(&sheet), Ok(()));
    });
    list(&view, cx, &["t77"]);
    assert_eq!(old(cx), [draft("2:compose-core", "pane:t90")]);
    view.update(cx, |this, _| this.terminal.live.connected = false);
    assert_eq!(old(cx), [], "not connected");
}

/// A terminal that has a draft opens its sheet however many there are.
#[gpui::test]
fn a_full_list_does_not_lock_the_drafts_in(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let front = front(&view, cx);
    fill(&view, cx, &[front, draft("1:compose", "pane:w9:p1")]);
    press_compose(cx);
    until(&view, cx, |this| this.compose_open());
    assert_eq!(text(&view, cx), "not sent yet");
}
