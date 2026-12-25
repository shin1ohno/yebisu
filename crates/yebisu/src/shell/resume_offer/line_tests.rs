//! A tap on the row while somebody else types in the same terminal.
use super::{open_menu, typed, wait, window};
use crate::{app::Smoke, core::resume::Agent, core_mock::Host};
use gpui::{Entity, KeyDownEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const LINE: &str = "Not resumed: clear the terminal's line first";

/// Offers claude in the focused pane.
fn offer(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    let pane = view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(&pane, Agent::Claude);
        pane
    });
    open_menu(view, cx);
    pane
}

/// The cursor's row up to the cursor.
fn row(this: &Smoke) -> String {
    let surface = this.terminal.live.surface.as_ref();
    let frame = &surface.unwrap_or_else(|| panic!("no frame")).frame;
    let Some(cursor) = &frame.cursor else {
        return String::new();
    };
    let start = usize::from(cursor.y) * usize::from(frame.width);
    let cells = &frame.cells[start..start + usize::from(cursor.x)];
    cells.iter().map(|cell| cell.symbol.as_str()).collect()
}

/// The terminal prints `bytes`; its cursor then stands behind `end`.
pub(super) fn prints(
    (view, host, pane): (&Entity<Smoke>, &Host, &str),
    cx: &mut VisualTestContext,
    bytes: &str,
    end: &str,
) {
    host.history().deliver_fixture(pane, bytes.as_bytes());
    wait(view, cx, |this| {
        this.terminal.input.ready && row(this) == end
    });
}

/// Taps the row; the status when that was refused.
fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |this, _| {
        this.accept_resume_offer();
        let refused = this.resume_offer().is_some();
        refused.then(|| this.terminal.live.status.clone())
    })
}

fn press(view: &Entity<Smoke>, cx: &mut VisualTestContext, key: &str, modifiers: Modifiers) {
    let press = KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            modifiers,
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    };
    view.update(cx, |this, _| {
        let input = this.terminal.input.key_down(&press, false);
        this.send_terminal(input.unwrap_or_else(|| panic!("the key was refused")));
    });
}

#[gpui::test]
fn issue_288_somebody_elses_half_typed_line_is_not_run(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = offer(&view, cx);
    let at = (&view, &host, pane.as_str());
    let half = "user@host:~$ rm -rf ./";
    prints(at, cx, &format!("\r\n{half}"), half);
    assert_eq!(tap(&view, cx).as_deref(), Some(LINE));
    prints(at, cx, "\x1b[9D", "user@host:~$ ");
    assert_eq!(
        tap(&view, cx).as_deref(),
        Some(LINE),
        "the cursor went back"
    );
    // They delete it. The offer still stands.
    host.history().deliver_fixture(&pane, b"\x1b[K");
    wait(&view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        let cells = surface.map_or(&[][..], |surface| &surface.frame.cells);
        let text = cells.iter().map(|cell| cell.symbol.as_str());
        !text.collect::<String>().contains("rm -rf")
    });
    assert_eq!(tap(&view, cx), None);
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    assert_eq!(typed(&probe), "claude --continue\r");
}

#[gpui::test]
fn issue_288_a_ctrl_c_makes_an_unknown_prompt_known(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = offer(&view, cx);
    let at = (&view, &host, pane.as_str());
    prints(at, cx, "\r\n:: dir foo", ":: dir foo");
    assert_eq!(tap(&view, cx).as_deref(), Some(LINE));
    // Return shows no prompt for sure: it can ask for the rest of a command.
    press(&view, cx, "enter", Modifiers::none());
    wait(&view, cx, |_| typed(&probe) == "\r");
    prints(at, cx, "\r\n:: dir ", ":: dir ");
    assert_eq!(tap(&view, cx).as_deref(), Some(LINE));
    press(&view, cx, "c", Modifiers::control());
    wait(&view, cx, |_| typed(&probe) == "\r\u{3}");
    prints(at, cx, "\r\n", "");
    prints(at, cx, ":: dir ", ":: dir ");
    prints(at, cx, "bar", ":: dir bar");
    assert_eq!(
        tap(&view, cx).as_deref(),
        Some(LINE),
        "somebody types again"
    );
    prints(at, cx, "\x08\x08\x08\x1b[K", ":: dir ");
    assert_eq!(tap(&view, cx), None);
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    assert_eq!(typed(&probe), "\r\u{3}claude --continue\r");
}

#[gpui::test]
fn issue_288_the_newest_frame_decides_and_a_stale_one_refuses(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = offer(&view, cx);
    let at = (&view, &host, pane.as_str());
    prints(at, cx, "\r\nuser@host:~$ ", "user@host:~$ ");
    // It arrived, and the view has not drawn it yet.
    host.history().deliver_fixture(&pane, b"rm");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, _| {
        let inbox = this.terminal.link.inbox.try_lock();
        inbox.is_ok_and(|live| live.dirty)
    }) {
        assert!(Instant::now() < deadline, "no newer frame");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(view.update(cx, |this, _| row(this)), "user@host:~$ ");
    assert_eq!(tap(&view, cx).as_deref(), Some(LINE));
    prints(at, cx, "\x08\x08\x1b[K", "user@host:~$ ");
    // The frame on the screen is another boot's.
    let stale = view.update(cx, |this, _| {
        let live = this.terminal.live.clone();
        if let Some(snapshot) = &mut this.terminal.live.snapshot {
            Arc::make_mut(snapshot).boot_id = "core-0".into();
        }
        if let Some(surface) = &mut this.terminal.live.surface {
            Arc::make_mut(surface).boot_id = "core-0".into();
        }
        this.accept_resume_offer();
        std::mem::replace(&mut this.terminal.live, live).status
    });
    assert_eq!(stale, "Not resumed: the terminal is still loading");
    assert!(typed(&probe).is_empty());
    assert_eq!(tap(&view, cx), None, "the frame is the terminal's again");
}
