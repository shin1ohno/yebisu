//! The keys after a prefix in a window: the chip that says one is awaited
//! (#1488), moves that repeat (#53), and pane keys that Vim gets (#679).
use super::*;
use crate::{
    palette::tests::support::{Wire, connected},
    shell::close_ask::tests::{bounds, draw, list},
};
use sheprd_commands::Command;

fn chip(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    let label = view.read_with(cx, |this, _| {
        this.actions.host_keys.waiting_label(&this.terminal)
    });
    let painted = bounds(cx, "prefix-pending").is_some_and(|b| b.size.width > px(40.));
    assert_eq!(painted, label.is_some(), "{label:?}");
    label
}

#[gpui::test]
fn issue_1488_a_waiting_prefix_shows_until_its_key(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    assert_eq!(chip(&view, cx), None);
    press(&view, cx, "ctrl-a");
    assert_eq!(chip(&view, cx).as_deref(), Some("ctrl+a …"));
    // An unbound key ends it too.
    press(&view, cx, "u");
    assert_eq!(chip(&view, cx), None);
    press(&view, cx, "ctrl-a");
    assert!(chip(&view, cx).is_some());
    press(&view, cx, "r");
    assert_eq!(chip(&view, cx).as_deref(), Some("Resize: h j k l · Esc"));
    press(&view, cx, "escape");
    assert_eq!(chip(&view, cx), None);
    press(&view, cx, "ctrl-a");
    press(&view, cx, "c");
    assert_eq!(chip(&view, cx), None);
    assert_eq!(receive(&receipts, QUIET), new_tab());
}

/// Two panes on Herdr 2, with the prefix style and `config` as host keys.
fn herdr2<'a>(
    cx: &'a mut TestAppContext,
    config: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.run_action(Command::SplitRight)
            .unwrap_or_else(|e| panic!("split: {e}"));
    });
    wait_until(&view, cx, "two panes", |this| {
        this.core_tabs().iter().any(|tab| tab.panes.len() == 2) && this.terminal.input.ready
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.actions.herdr_prefix = true;
            this.actions
                .host_keys
                .set_test_config(&this.terminal, config);
        });
    });
    draw(&view, cx);
    (view, cx, wire)
}

fn focused(this: &Smoke) -> usize {
    this.core_tabs()
        .iter()
        .find(|tab| tab.active)
        .map_or(99, |tab| tab.focused_pane)
}

/// What was typed into any pane so far, up to a quiet time.
fn typed_bytes(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<u8> {
    let Wire::Core(wire) = wire else {
        panic!("Herdr 2")
    };
    for _ in 0..40 {
        draw(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    wire.try_iter()
        .filter(|(channel, _)| *channel != 0)
        .flat_map(|(_, bytes)| bytes)
        .collect()
}

/// A repeat before Herdr 1 answered the last move is not typed into the pane
/// that comes next, and the repeat goes on.
#[gpui::test]
fn issue_53_a_repeat_during_the_answer_is_not_typed(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    view.update(cx, |this, _| this.actions.key_style.repeat = true);
    press(&view, cx, "ctrl-a");
    press(&view, cx, "n");
    let pending = view.read_with(cx, |this, _| {
        this.terminal.navigating.is_some() && this.actions.host_keys.armed()
    });
    press(&view, cx, "n");
    if pending {
        assert!(
            view.read_with(cx, |this, _| this.actions.host_keys.repeating().is_some()),
            "the repeat ended"
        );
    }
    loop {
        let got = receive(&receipts, QUIET);
        assert!(got.keys.is_empty() && got.text.is_empty(), "{got:?}");
        match got.rpc.as_deref() {
            Some(rpc) => assert_eq!(rpc, "tab.focus"),
            None => break,
        }
    }
}

/// Moves there with the prefix, then presses the way back without it.
/// False when the machine took the whole half second to get there.
fn there_and_back(cx: &mut TestAppContext, repeat: bool) -> bool {
    let (view, cx, wire) = herdr2(cx, "[keys]\nprefix = 'ctrl+a'\n");
    view.update(cx, |this, _| this.actions.key_style.repeat = repeat);
    typed_bytes(&view, cx, &wire);
    let start = view.read_with(cx, |this, _| focused(this));
    let (there, back) = if start == 0 { ("l", "h") } else { ("h", "l") };
    press(&view, cx, "ctrl-a");
    press(&view, cx, there);
    wait_until(&view, cx, "the first move", |this| {
        focused(this) != start && this.terminal.input.ready
    });
    let armed = view.read_with(cx, |this, _| this.actions.host_keys.armed());
    if !repeat {
        assert!(!armed, "the prefix is for one key");
        assert_eq!(chip(&view, cx), None);
        // UIKit types a printable key the app does not take.
        typed(&view, cx, back);
        assert_eq!(typed_bytes(&view, cx, &wire), back.as_bytes());
        return true;
    }
    if !armed {
        return false;
    }
    press(&view, cx, back);
    wait_until(&view, cx, "the second move", |this| focused(this) == start);
    assert_eq!(typed_bytes(&view, cx, &wire), [0_u8; 0]);
    true
}

#[gpui::test]
fn issue_53_the_second_move_needs_no_prefix(cx: &mut TestAppContext) {
    assert!(there_and_back(cx, false));
    assert!(
        (0..5).any(|_| there_and_back(cx, true)),
        "never within the half second"
    );
}

#[gpui::test]
fn issue_679_vim_gets_a_direct_pane_key_and_a_shell_does_not(cx: &mut TestAppContext) {
    let config =
        "[keys]\nprefix = 'ctrl+a'\nfocus_pane_left = 'ctrl+h'\nfocus_pane_right = 'ctrl+l'";
    for (vim, chosen) in [(true, true), (false, true), (true, false)] {
        let (view, cx, wire) = herdr2(cx, config);
        view.update(cx, |this, _| this.actions.key_style.vim_moves = chosen);
        let panes = view.read_with(cx, |this, _| this.core_tabs()[0].panes.clone());
        let start = view.read_with(cx, |this, _| focused(this));
        let states: Vec<_> = panes
            .iter()
            .enumerate()
            .map(|(at, pane)| {
                let here = at == start && vim;
                (pane.as_str(), if here { "program" } else { "shell" })
            })
            .collect();
        list(&view, cx, &states);
        typed_bytes(&view, cx, &wire);
        let (key, byte) = if start == 0 {
            ("ctrl-l", 0x0c)
        } else {
            ("ctrl-h", 0x08)
        };
        press(&view, cx, key);
        if vim && chosen {
            assert_eq!(typed_bytes(&view, cx, &wire), [byte]);
            assert_eq!(view.read_with(cx, |this, _| focused(this)), start);
        } else {
            wait_until(&view, cx, "the pane move", |this| focused(this) != start);
            assert_eq!(typed_bytes(&view, cx, &wire), [0_u8; 0], "vim {vim}");
        }
    }
}
