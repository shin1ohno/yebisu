//! Issue 89: Find in a Herdr 2 terminal, over the recorded core peer.
use super::*;
use crate::{
    core::{Session, SessionTarget},
    core_mock::{Host, history::Store},
    find::State,
};
use gpui::{EntityInputHandler, TestAppContext, VisualTestContext, px, size};
use sheprd_client::scrollback::SearchDirection::{Backward, Forward};
use std::sync::mpsc::Receiver;

pub(crate) type Opened<'a> = (
    gpui::Entity<Smoke>,
    Receiver<(u32, Vec<u8>)>,
    &'a mut VisualTestContext,
);

/// A Herdr 2 terminal that printed `lines` numbered lines (`t1:0000000`, …).
pub(crate) fn printed<'a>(cx: &'a mut TestAppContext, host: &Host, lines: u64) -> Opened<'a> {
    host.history().enable(100_000);
    host.history().print("t1", lines);
    let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(800.)));
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        this.terminal.live = Default::default();
        let target = SessionTarget {
            host: "pro-dev".into(),
            name: "yebisu".into(),
            focus: Some("t1".into()),
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let session = Session::start_named(
            target,
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            None,
            crate::shell::single_pane::Mailbox::detached(),
            Default::default(),
        );
        this.terminal.core = Some(session.unwrap_or_else(|e| panic!("{e}")));
    });
    let last = Store::marker("t1", lines - 1);
    wait(&view, cx, "the last line", |this| {
        shown(this).contains(&last)
    });
    settle(&view, cx);
    (view, wire, cx)
}

pub(crate) fn settle(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..30 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.poll_find(cx);
            cx.notify();
        });
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn wait(
    view: &gpui::Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(15);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.poll_find(cx);
        cx.notify();
        done(this)
    }) {
        let state = view.read_with(cx, |this, _| {
            let search = this.find.as_ref().map(|bar| (bar.search.state, label(bar)));
            let surface = this.terminal.live.surface.as_ref();
            let pane = surface.and_then(|surface| surface.panes.first());
            let view = pane.map(|pane| (pane.scroll, pane.inner_rect.height));
            let heading = this.find.as_ref().and_then(|bar| bar.core.as_ref());
            let heading = heading.and_then(|core| core.heading);
            format!(
                "{search:?} {view:?} {heading:?} {}",
                this.terminal.live.status
            )
        });
        assert!(Instant::now() < until, "{what}: {state}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

/// The text drawn, row by row.
pub(crate) fn shown(this: &Smoke) -> String {
    let Some(surface) = &this.terminal.live.surface else {
        return String::new();
    };
    let rows = surface.frame.cells.chunks(usize::from(surface.frame.width));
    let rows = rows.map(|row| row.iter().map(|cell| cell.symbol.as_str()).collect());
    rows.collect::<Vec<String>>().join("\n")
}

fn label(bar: &crate::find_view::FindBar) -> String {
    let result = bar.search.result.as_ref();
    result.map_or_else(String::new, |r| {
        let current = r.current_global.map_or(0, |index| index + 1);
        format!("{current} / {}", r.total)
    })
}

pub(crate) fn reads(this: &Smoke, expected: &str) -> bool {
    this.find.as_ref().is_some_and(|bar| label(bar) == expected)
}

/// The text of the row with the highlight of the current match.
pub(crate) fn marked(this: &Smoke) -> Option<String> {
    let surface = this.terminal.live.surface.clone()?;
    let marks = this.find_highlights();
    let mark = marks
        .iter()
        .find(|mark| mark.tint == crate::terminal_painter::Tint::CurrentMatch)?;
    let row = usize::from(mark.row) * usize::from(surface.frame.width);
    let cells = &surface.frame.cells[row..row + usize::from(surface.frame.width)];
    let text = cells.iter().map(|cell| cell.symbol.as_str());
    Some(text.collect::<String>().trim_end().to_owned())
}

pub(crate) fn type_query(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, query: &str) {
    let field = view.read_with(cx, |this, _| {
        let bar = this.find.as_ref().unwrap_or_else(|| {
            let live = &this.terminal;
            let open = crate::find_view::available(live);
            panic!("no find bar: {open} {}", live.live.status)
        });
        bar.field.clone()
    });
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.input.selected = 0..field.input.text.encode_utf16().count();
            field.replace_text_in_range(None, query, window, cx);
        });
    });
    cx.run_until_parked();
}

/// Whether the frame drawn has the size the app asked for last.
fn fits(this: &Smoke) -> bool {
    let frame = this.terminal.live.surface.as_ref().map(|s| &s.frame);
    let asked = this.terminal.size.map(|size| size.surface_size);
    frame
        .zip(asked)
        .is_some_and(|(frame, asked)| (frame.width, frame.height) == (asked.cols, asked.rows))
}

fn at_bottom(this: &Smoke) -> bool {
    let surface = this.terminal.live.surface.as_ref();
    let pane = surface.and_then(|surface| surface.panes.first());
    pane.and_then(|pane| pane.scroll)
        .is_some_and(|scroll| scroll.offset_from_bottom == 0)
}

fn step(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, backward: bool) {
    view.update(cx, |this, cx| {
        if let Some(bar) = &mut this.find {
            bar.search.step(if backward { Backward } else { Forward });
        }
        this.poll_find(cx);
    });
}

#[gpui::test]
fn issue_89_command_f_finds_steps_and_scrolls_in_a_herdr_2_terminal(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, wire, cx) = printed(cx, &host, 300);
    while wire.try_recv().is_ok() {}
    cx.update(|window, cx| {
        assert!(view.read(cx).terminal_focus.is_focused(window));
    });
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    // Lines 99, 199 and 299 (the last one) hold it.
    type_query(&view, cx, "99");
    wait(&view, cx, "the newest match", |this| {
        reads(this, "3 / 3") && marked(this).as_deref() == Some("t1:0000299")
    });
    step(&view, cx, true);
    wait(&view, cx, "the match before", |this| {
        reads(this, "2 / 3") && marked(this).as_deref() == Some("t1:0000199")
    });
    step(&view, cx, true);
    wait(&view, cx, "the first match", |this| {
        reads(this, "1 / 3") && marked(this).as_deref() == Some("t1:0000099")
    });
    step(&view, cx, false);
    wait(&view, cx, "forward again", |this| {
        reads(this, "2 / 3") && marked(this).as_deref() == Some("t1:0000199")
    });
    cx.simulate_keystrokes("escape");
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.find.is_none()));
    let sent = wire.try_iter().map(|(_, bytes)| bytes).collect::<Vec<_>>();
    assert!(sent.is_empty(), "the terminal got {sent:?}");
}

/// The history is read by one observer, and only once a search is asked for.
#[gpui::test]
fn issue_89_only_an_open_find_bar_reads_the_history(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 300);
    let attaches = || host.history().attaches("t1");
    let before = attaches().len();
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    settle(&view, cx);
    assert_eq!(attaches().len(), before, "read before anything was typed");
    for (query, count) in [("9", "60 / 60"), ("99", "3 / 3"), ("nothing", "0 / 0")] {
        type_query(&view, cx, query);
        wait(&view, cx, query, |this| reads(this, count));
    }
    let all = attaches();
    assert_eq!(all.len(), before + 1, "one reader for one bar: {all:?}");
    assert!(all[before].observe, "{all:?}");
    let state = view.read_with(cx, |this, _| this.find.as_ref().map(|bar| bar.search.state));
    assert_eq!(state, Some(State::NoMatch));
}

/// Output that arrives while the bar is open is found too.
#[gpui::test]
fn issue_89_find_sees_what_is_printed_meanwhile(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 300);
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    type_query(&view, cx, "99");
    // The open bar leaves fewer rows. A turn that the new size overtakes ends
    // some rows off, and a view above the bottom does not follow the output.
    wait(&view, cx, "three", |this| {
        reads(this, "3 / 3") && fits(this)
    });
    step(&view, cx, true);
    wait(&view, cx, "a step", |this| {
        reads(this, "2 / 3") && marked(this).as_deref() == Some("t1:0000199")
    });
    step(&view, cx, false);
    wait(&view, cx, "a step back", |this| {
        reads(this, "3 / 3") && at_bottom(this)
    });
    host.history().print("t1", 100);
    let last = Store::marker("t1", 399);
    wait(&view, cx, "more lines", |this| shown(this).contains(&last));
    step(&view, cx, false);
    wait(&view, cx, "the new match", |this| {
        reads(this, "4 / 4") && marked(this).as_deref() == Some(last.as_str())
    });
}

/// The mark stays on its match while the terminal prints on.
#[gpui::test]
fn issue_89_the_current_match_keeps_its_mark_while_output_goes_on(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 300);
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    type_query(&view, cx, "99");
    wait(&view, cx, "the newest", |this| reads(this, "3 / 3"));
    step(&view, cx, true);
    let on_199 = |this: &Smoke| marked(this).as_deref() == Some("t1:0000199");
    wait(&view, cx, "the match before", on_199);
    let rows = |this: &Smoke| {
        let pane = this
            .terminal
            .live
            .surface
            .as_ref()
            .map(|s| s.panes[0].clone());
        pane.map_or(0, |pane| all_rows(&pane))
    };
    let before = view.read_with(cx, |this, _| rows(this));
    host.history().print("t1", 5);
    wait(&view, cx, "five more rows", |this| rows(this) == before + 5);
    view.read_with(cx, |this, _| {
        assert!(shown(this).contains("t1:0000199"), "fixture: still drawn");
        assert!(on_199(this), "the mark is on {:?}", marked(this));
    });
}

/// Two quick steps: the second counts from where the first one leads, not
/// from the view still drawn.
#[gpui::test]
fn issue_89_a_step_before_the_last_one_is_drawn_still_arrives(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 300);
    let pane = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map(|surface| surface.panes[0].clone())
    });
    let pane = pane.unwrap_or_else(|| panic!("no pane"));
    let last = u32::try_from(all_rows(&pane)).unwrap_or(0) - 1;
    let mut find = CoreFind::default();
    let offset = find.offset(&pane);
    let (_, up) = wheel_to(&pane, offset, 20).unwrap_or_else(|| panic!("row 20 is far up"));
    find.heading = Some((up, Instant::now()));
    // Still drawn at the bottom, where the last row is; it will not stay.
    let offset = find.offset(&pane);
    let down = wheel_to(&pane, offset, last);
    assert!(
        matches!(&down, Some((ClientPaneInputEvent::Mouse {
            kind: ClientMouseKind::ScrollDown, lines, ..
        }, 0)) if u64::from(*lines) == up),
        "{down:?} from {up}"
    );
    // Only a row that is drawn needs no turn: not the one under the pane.
    let top = last + 1 - u32::from(pane.inner_rect.height) - u32::try_from(up).unwrap_or(0);
    let bottom = top + u32::from(pane.inner_rect.height) - 1;
    let turns = [top - 1, top, bottom, bottom + 1].map(|row| wheel_to(&pane, up, row).is_some());
    assert_eq!(turns, [true, false, false, true]);
    find.heading = Some((offset, Instant::now() - ARRIVES));
    assert_eq!(find.offset(&pane), 0, "a turn that never came");
}

/// The same in the app: the second step is answered before the first turn is
/// drawn, and still lands on its match.
#[gpui::test]
fn issue_89_two_quick_steps_land_on_the_second_match(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 300);
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    type_query(&view, cx, "99");
    wait(&view, cx, "the newest match", |this| reads(this, "3 / 3"));
    settle(&view, cx);
    for label in ["2 / 3", "1 / 3"] {
        step(&view, cx, true);
        let until = Instant::now() + Duration::from_secs(15);
        // Only Find is polled, so no turn is drawn meanwhile.
        while !view.update(cx, |this, cx| {
            this.poll_find(cx);
            reads(this, label)
        }) {
            assert!(Instant::now() < until, "no answer {label}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    wait(&view, cx, "the first match", |this| {
        marked(this).as_deref() == Some("t1:0000099")
    });
}
