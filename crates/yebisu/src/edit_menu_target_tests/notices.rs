//! A Paste chosen from the menu that reaches no program says so over the
//! terminal, on both Herdrs: the status line alone is hidden or replaced by
//! the next frame (herdr-app#810).
use super::*;
use crate::{edit_menu::target::STALE, paste_notice::NO_INPUT};

/// The notice, which is also drawn.
fn said(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    let text = view.read_with(cx, |this, _| this.paste_notice_text().map(str::to_owned));
    let drawn = cx.debug_bounds("paste-notice").is_some();
    assert_eq!(text.is_some(), drawn, "{text:?}");
    text
}

/// Nothing waits any more for the Paste.
fn settled(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    pump(view, cx, "the paste's end", |this| {
        this.handoff.workers == 0 && this.edit_menu.paste.is_none()
    });
}

fn typed(receipts: &Receiver<ClientMessage>) -> usize {
    std::iter::from_fn(|| receipts.recv_timeout(Duration::from_millis(200)).ok())
        .filter(|message| matches!(message, ClientMessage::ClientShellPaneInput { .. }))
        .count()
}

/// The pane the menu was opened on does not take the focus in time.
fn time_is_up(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        let Some(paste) = this.edit_menu.paste.as_mut() else {
            panic!("no paste waits");
        };
        paste.until = Instant::now();
    });
    settled(view, cx);
}

#[gpui::test]
fn a_menu_paste_whose_herdr1_pane_took_no_focus_says_so(cx: &mut TestAppContext) {
    let (view, receipts, _release, cx) = herdr1(cx);
    let (_, at) = pane(&view, cx, false);
    paste_at(&view, cx, at);
    assert_eq!(said(&view, cx), None, "it still waits");
    time_is_up(&view, cx);
    assert_eq!(said(&view, cx).as_deref(), Some(GONE));
    assert_eq!(typed(&receipts), 0);
}

#[gpui::test]
fn a_menu_paste_whose_herdr2_pane_was_left_says_so(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    let (_, at) = pane(&view, cx, false);
    paste_at(&view, cx, at);
    assert_eq!(said(&view, cx), None, "it still waits");
    // Another pane was chosen meanwhile.
    view.update(cx, |this, _| {
        let Some(paste) = this.edit_menu.paste.as_mut() else {
            panic!("no paste waits");
        };
        paste.board = paste.board.wrapping_add(1);
    });
    settled(&view, cx);
    assert_eq!(said(&view, cx).as_deref(), Some(GONE));
    assert_eq!(pasted(&probe), []);
}

/// The clipboard holds nothing a terminal takes.
#[gpui::test]
fn a_menu_paste_of_nothing_says_so_on_both_herdrs(cx: &mut TestAppContext) {
    let mut seen = Vec::new();
    {
        let (view, receipts, _release, cx) = herdr1(cx);
        let (_, at) = pane(&view, cx, true);
        cx.write_to_clipboard(ClipboardItem { entries: vec![] });
        paste_at(&view, cx, at);
        settled(&view, cx);
        seen.push(said(&view, cx));
        assert_eq!(typed(&receipts), 0);
    }
    let (view, probe, cx) = herdr2(cx);
    let (_, at) = pane(&view, cx, true);
    cx.write_to_clipboard(ClipboardItem { entries: vec![] });
    paste_at(&view, cx, at);
    settled(&view, cx);
    seen.push(said(&view, cx));
    assert_eq!(pasted(&probe), []);
    let words = || Some("No supported clipboard representation".to_owned());
    assert_eq!(seen, [words(), words()]);
}

/// The line is lost, and no frame has said so yet.
#[gpui::test]
fn a_menu_paste_into_a_lost_herdr1_line_says_so(cx: &mut TestAppContext) {
    let (view, _receipts, _release, cx) = herdr1(cx);
    let (_, at) = pane(&view, cx, true);
    open_menu(&view, cx, at);
    view.update(cx, |this, _| {
        let Some(handle) = this.terminal.link.handle.as_ref() else {
            panic!("no link");
        };
        handle.disconnect();
    });
    choose_paste(&view, cx);
    assert!(said(&view, cx).is_some());
}

#[gpui::test]
fn a_menu_paste_into_a_lost_herdr2_line_says_so(cx: &mut TestAppContext) {
    let (view, probe, line, cx) = herdr2_line(cx);
    let (_, at) = pane(&view, cx, true);
    open_menu(&view, cx, at);
    let shown = view.read_with(cx, |this, _| this.terminal.live.clone());
    line.core().disconnect();
    view.read_with(cx, |this, _| {
        let Some(core) = this.terminal.core.as_ref() else {
            panic!("no session");
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !core.finished() {
            assert!(Instant::now() < deadline, "the worker still runs");
            std::thread::sleep(Duration::from_millis(5));
        }
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => *live = shown,
            Err(_) => panic!("inbox"),
        }
    });
    choose_paste(&view, cx);
    assert_eq!(said(&view, cx).as_deref(), Some(NO_INPUT));
    assert_eq!(pasted(&probe), []);
}

/// The menu was made for a frame that is gone: its Paste is refused.
#[gpui::test]
fn a_menu_paste_that_is_no_longer_allowed_says_so(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    let (_, at) = pane(&view, cx, true);
    open_menu(&view, cx, at);
    // An upload has taken the place of the next paste.
    view.update(cx, |this, _| this.handoff.workers += 1);
    choose_paste(&view, cx);
    view.update(cx, |this, _| this.handoff.workers -= 1);
    assert_eq!(said(&view, cx).as_deref(), Some(STALE));
    assert_eq!(pasted(&probe), []);
}
