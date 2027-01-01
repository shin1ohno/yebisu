//! A terminal's address in a pane's text (parity #15), on a view whose
//! private Herdr 2 core runs `t1` and `t2`.
use super::{
    core_open::at,
    tap::{command, press},
    touch::{card, hold, lift, pane_context, tap_button},
};
use crate::{app::Smoke, palette::tests::support::connected, terminal_links::Target};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) fn focused(this: &Smoke) -> Option<String> {
    let snapshot = this.terminal.live.snapshot.as_ref()?;
    snapshot.focused_pane_id.clone()
}

/// Polls as the app does until `t1` is in front.
pub(super) fn wait_focused(view: &Entity<Smoke>, cx: &mut VisualTestContext, address: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let now = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            focused(this)
        });
        if now.as_deref() == Some(address) {
            return;
        }
        assert!(Instant::now() < deadline, "{address}: still {now:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Puts `t1` in front, tells the view what the core runs, and shows `text`
/// on row 2 from column 1.
pub(super) fn show(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    text: &str,
    live: &[(&str, &str)],
) {
    view.update(cx, |this, _| {
        this.try_core_command(crate::core::Command::FocusAddress("t1".into()))
            .unwrap_or_else(|error| panic!("{error}"));
    });
    wait_focused(view, cx, "t1");
    let listed: Vec<_> = live
        .iter()
        .map(|(address, title)| {
            serde_json::json!({"address": address, "state": "live", "title": title})
        })
        .chain([serde_json::json!({"address": "t9", "state": "finished"})])
        .map(|terminal| {
            serde_json::from_value(terminal).unwrap_or_else(|error| panic!("{error}"))
        })
        .collect();
    view.update(cx, |this, cx| {
        let Some(core) = this.terminal.core.as_ref() else {
            panic!("no core");
        };
        core.statuses_mailbox().publish_list(&listed);
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("no surface");
        };
        let mut surface = (**shown).clone();
        let row = usize::from(surface.frame.width) * 2;
        // Nothing of the fixture's own row follows the text.
        let end = row + usize::from(surface.frame.width);
        for cell in &mut surface.frame.cells[row..end] {
            cell.symbol = " ".into();
        }
        for (index, ch) in text.chars().enumerate() {
            surface.frame.cells[row + 1 + index].symbol = ch.to_string();
        }
        let surface = Arc::new(surface);
        // A poll takes the newest frame again: it must have the text too.
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.surface = Some(surface.clone());
        }
        this.terminal.live.surface = Some(surface);
        cx.notify();
    });
    cx.run_until_parked();
}

pub(super) const TEXT: &str = "sent to t2, not t9 or at2, t1.";

pub(super) fn cell_of(word: &str) -> (u16, u16) {
    let at = TEXT.find(word).unwrap_or_else(|| panic!("{word}"));
    (u16::try_from(at).unwrap_or(0) + 2, 2)
}

#[gpui::test]
fn issue_15_a_terminals_address_goes_to_that_terminal(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    let live = [("t1", "shell"), ("t2", "Codex - Revamp")];
    show(&view, cx, TEXT, &live);
    // An ended one, one inside a word, and the pane the text stands in.
    for word in ["t9", "at2", "t1."] {
        let point = at(&view, cx, cell_of(word));
        press(cx, point, command());
        assert!(card(&view, cx).is_none(), "{word}: a card");
        view.update(cx, |this, _| this.end_selection());
    }
    let point = at(&view, cx, cell_of("t2"));
    // The line under it says that the press would do something.
    cx.simulate_mouse_move(point, None, command());
    cx.run_until_parked();
    let line = view.update(cx, |this, _| this.terminal.link_hover.underlined().to_vec());
    let (column, row) = cell_of("t2");
    assert_eq!(line, [(row, column - 1..column + 1)]);
    press(cx, point, command());
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.ready_terminal(), Some("t2"));
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.terminal_line("t2"), "t2 · Codex - Revamp");
        assert_eq!(focused(this).as_deref(), Some("t1"), "moved unasked");
    });
    tap_button(cx, "url-card-go");
    wait_focused(&view, cx, "t2");
    assert_eq!(cx.opened_url(), None);
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "", "the terminal got input");
}

/// The finger's way, a terminal of an added machine, and one that ended
/// while the card was open.
#[gpui::test]
fn issue_15_a_held_address_that_ended_goes_nowhere(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    let live = [("t1", ""), ("box/t2", "remote")];
    show(&view, cx, "see box/t2 there", &live);
    let point = at(&view, cx, (6, 2));
    hold(cx, point);
    let held = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(held.ready_terminal(), None, "ready while held");
    assert!(
        matches!(&pane_context(&held).link, Some(link)
            if link.target == Target::Terminal("box/t2".into()) && link.columns == (5..11)),
        "{:?}",
        pane_context(&held).link
    );
    lift(cx, point);
    let ready = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(ready.ready_terminal(), Some("box/t2"));
    let token = held.token;
    view.update(cx, |this, _| {
        if let Some(core) = this.terminal.core.as_ref() {
            core.statuses_mailbox().publish_list(&[]);
        }
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_go(token, window, cx)));
    assert!(card(&view, cx).is_none());
    view.read_with(cx, |this, _| {
        assert_eq!(focused(this).as_deref(), Some("t1"));
        assert_eq!(
            this.terminal_status(),
            crate::terminal_links::touch::CHANGED
        );
    });
}

/// A helper that is in no tab: its AGENTS row looks at it, since opening it
/// would make a tab and give it this iPad's size. So does its address.
#[gpui::test]
fn issue_15_a_helper_in_no_tab_is_looked_at_and_gets_no_tab(cx: &mut TestAppContext) {
    use crate::core::kin::{Fact, Facts};
    let (view, cx, _wire) = connected(cx, true);
    show(
        &view,
        cx,
        "see t2 there",
        &[("t1", "shell"), ("t2", "helper")],
    );
    let tabs = view.update(cx, |this, _| {
        let helper = Fact {
            parent: Some("t1".into()),
            ..Fact::default()
        };
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("no core")).statuses_mailbox();
        mailbox.publish_facts(Facts::from([
            ("t1".to_owned(), Fact::default()),
            ("t2".to_owned(), helper),
        ]));
        this.core_tabs().len()
    });
    let point = at(&view, cx, (6, 2));
    press(cx, point, command());
    tap_button(cx, "url-card-go");
    cx.run_until_parked();
    let until = Instant::now() + Duration::from_millis(150);
    while Instant::now() < until {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    view.read_with(cx, |this, _| {
        assert!(this.pane_map_open(), "it is not shown");
        assert_eq!(focused(this).as_deref(), Some("t1"), "the view moved");
        assert_eq!(this.core_tabs().len(), tabs, "it got a tab");
    });
}

/// The end of a longer word that the terminal wrapped is no address.
#[test]
fn issue_15_the_wrapped_end_of_a_word_is_no_address() {
    let word = |s: &_, column, row| {
        crate::terminal_links::terminal::word_at(s, column, row).map(|(word, _)| word)
    };
    let mut s = super::surface();
    super::write(&mut s, super::WIDTH - 4, 1, "src/");
    super::write(&mut s, 0, 2, "t7 done");
    assert_eq!(word(&s, 0, 2).as_deref(), Some("t7"), "a line of its own");
    let last = usize::from(super::WIDTH) * 2 - 1;
    s.frame.cells[last].modifier |= crate::terminal_links::SOFT_WRAP;
    assert_eq!(word(&s, 0, 2), None);
    assert_eq!(word(&s, 4, 2).as_deref(), Some("done"));
    // A line that wrapped between two words.
    s.frame.cells[last].symbol = " ".into();
    assert_eq!(word(&s, 0, 2).as_deref(), Some("t7"));
}
