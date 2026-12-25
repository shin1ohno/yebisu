//! Send feedback with a finger on both layouts and both Herdrs: what the
//! page draws is what the browser gets, and nothing a host sent is in it.
use crate::{
    app::Smoke,
    settings_pages::{
        Page,
        feedback::{CUT_NOTE, MAX_TEXT_BYTES, MAX_URL_BYTES, tests::read},
    },
    settings_sheet::view::feedback_field::FeedbackField,
};
use gpui::{
    Bounds, ClipboardItem, Context, Entity, EntityInputHandler, Pixels, Point, Size,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, point, px, size,
};
use std::{sync::Arc, time::Duration};

const WIDE: Size<Pixels> = size(px(1200.), px(1000.));
const COMPACT: Size<Pixels> = size(px(320.), px(834.));

fn tap_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(46),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
}

/// Scrolls the page until the middle of `id` can be tapped, then taps it.
fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &'static str) {
    let at = bounds(cx, id).center();
    view.update(cx, |this, cx| {
        let scroll = this.shell.indicators.settings_content.handle();
        let page = scroll.bounds();
        if !page.contains(&at) {
            let y = (scroll.offset().y + page.center().y - at.y)
                .min(px(0.))
                .max(-scroll.max_offset().y);
            scroll.set_offset(point(px(0.), y));
            cx.notify();
        }
    });
    cx.run_until_parked();
    let at = bounds(cx, id).center();
    tap_at(cx, at);
}

fn open_settings(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    cx.run_until_parked();
}

/// Settings > About > Send feedback, by its row.
fn open_page(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    open_settings(view, cx);
    view.update(cx, |this, cx| {
        this.settings_page = Page::General;
        cx.notify();
    });
    cx.run_until_parked();
    tap(view, cx, "settings-feedback");
    assert_eq!(
        view.read_with(cx, |this, _| this.settings_page),
        Page::Feedback
    );
}

fn app(cx: &mut TestAppContext, size: Size<Pixels>) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size);
    open_page(&view, cx);
    (view, cx)
}

fn field(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Entity<FeedbackField> {
    view.read_with(cx, |this, _| this.feedback.field.clone())
        .unwrap_or_else(|| panic!("no field"))
}

fn with_field<R>(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut FeedbackField, &mut Window, &mut Context<FeedbackField>) -> R,
) -> R {
    let field = field(view, cx);
    let result = cx.update(|window, cx| field.update(cx, |field, cx| act(field, window, cx)));
    cx.run_until_parked();
    result
}

/// UIKit's `insertText:`.
fn insert(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    with_field(view, cx, |field, window, cx| {
        field.replace_text_in_range(None, text, window, cx);
    });
}

fn compose(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    with_field(view, cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

fn typed(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    field(view, cx).read_with(cx, |field, _| field.text().to_owned())
}

/// The title and body the last frame drew, read back from the laid out text.
fn drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |this, _| {
        let (title, body) = this
            .feedback
            .drawn
            .as_ref()
            .unwrap_or_else(|| panic!("no preview"));
        (title.text(), body.text())
    })
}

/// Taps Open on GitHub and returns what the browser was given, decoded.
fn opened(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, String) {
    tap(view, cx, "feedback-open");
    let url = cx.opened_url().unwrap_or_else(|| panic!("nothing opened"));
    assert!(url.len() <= MAX_URL_BYTES, "{}", url.len());
    read(&url)
}

fn opens_what_it_shows(cx: &mut TestAppContext, size: Size<Pixels>) {
    let (view, cx) = app(cx, size);
    tap(&view, cx, "feedback-field");
    compose(&view, cx, "にほんご");
    assert_eq!(
        with_field(&view, cx, |field, window, cx| field
            .marked_text_range(window, cx)),
        Some(0..4)
    );
    assert!(drawn(&view, cx).1.starts_with("にほんご\n\n- App: yebisu "));
    compose(&view, cx, "日本語");
    insert(&view, cx, "日本語 & #1 +2 100%");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("a=b? ~");
    assert_eq!(typed(&view, cx), "日本語 & #1 +2 100%\na=b? ~");
    assert_eq!(cx.opened_url(), None, "opened before the tap");
    let shown = drawn(&view, cx);
    assert_eq!(shown.0, "日本語 & #1 +2 100%");
    assert!(
        shown
            .1
            .starts_with("日本語 & #1 +2 100%\na=b? ~\n\n- App: ")
    );
    assert!(
        shown.1.contains(if size == WIDE {
            ", wide, "
        } else {
            ", compact, "
        }),
        "{}",
        shown.1
    );
    assert_eq!(opened(&view, cx), shown);

    tap(&view, cx, "feedback-details-leave-out");
    let shown = drawn(&view, cx);
    assert_eq!(shown.1, "日本語 & #1 +2 100%\na=b? ~");
    assert_eq!(opened(&view, cx), shown);
}

#[gpui::test]
fn the_browser_gets_exactly_the_text_shown(cx: &mut TestAppContext) {
    opens_what_it_shows(cx, WIDE);
}

#[gpui::test]
fn a_compact_window_opens_exactly_the_text_shown(cx: &mut TestAppContext) {
    opens_what_it_shows(cx, COMPACT);
}

#[gpui::test]
fn nothing_opens_or_is_copied_without_words(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    tap(&view, cx, "feedback-open");
    tap(&view, cx, "feedback-copy");
    assert_eq!(cx.opened_url(), None);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("before".into())
    );
}

/// Every name and text a host or the person's own setup put in the app.
const PRIVATE: [&str; 8] = [
    "zq-host-7f",
    "zq-user-7f",
    "zq-space-7f",
    "zq-pane-7f",
    "zq-terminal-7f",
    "zq-status-7f",
    "zq-version-7f",
    "zq-error-7f",
];

fn no_name_or_terminal_text(cx: &mut TestAppContext, core: bool) {
    let (view, cx, _wire) = crate::palette::tests::support::connected(cx, core);
    view.update(cx, |this, cx| {
        let target = format!("{}@{}", PRIVATE[1], PRIVATE[0]);
        this.setup.hosts.push(target.clone());
        this.terminal.reconnect.target = target;
        // Herdr 2 keeps its spaces here, Herdr 1 in the snapshot.
        this.terminal.listed.current = PRIVATE[2].into();
        let live = &mut this.terminal.live;
        let snapshot = Arc::make_mut(live.snapshot.as_mut().unwrap_or_else(|| panic!("snapshot")));
        for space in &mut snapshot.workspaces {
            space.label = PRIVATE[2].into();
        }
        for pane in &mut snapshot.panes {
            pane.label = Some(PRIVATE[3].into());
        }
        let surface = Arc::make_mut(live.surface.as_mut().unwrap_or_else(|| panic!("surface")));
        surface.frame.cells[0].symbol = PRIVATE[4].into();
        live.status = PRIVATE[5].into();
        live.version = PRIVATE[6].into();
        this.settings_error = Some(PRIVATE[7].into());
        this.notifications.set_status(PRIVATE[5]);
        cx.notify();
    });
    open_page(&view, cx);
    // The fixture is still what the app holds while the page is drawn.
    view.read_with(cx, |this, _| {
        let live = &this.terminal.live;
        let held = format!(
            "{:?} {:?} {:?} {} {} {:?} {:?} {:?}",
            this.setup.hosts,
            live.snapshot,
            live.surface,
            live.status,
            live.version,
            this.settings_error,
            this.terminal.reconnect.target,
            this.terminal.listed
        );
        for name in PRIVATE {
            assert!(held.contains(name), "fixture: {name} is not in the app");
        }
        assert!(live.connected);
    });
    tap(&view, cx, "feedback-field");
    insert(&view, cx, "Keys stop after rotate");
    let shown = drawn(&view, cx);
    let opened = opened(&view, cx);
    assert_eq!(opened, shown);
    tap(&view, cx, "feedback-copy");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_else(|| panic!("nothing copied"));
    assert_eq!(copied, shown.1);
    for name in PRIVATE {
        assert!(!shown.0.contains(name) && !shown.1.contains(name), "{name}");
    }
    let herdr = if core { 2 } else { 1 };
    // The whole text, so a new detail has to be judged here too.
    assert_eq!(
        shown.1,
        format!(
            "Keys stop after rotate\n\n- App: yebisu {} (build unknown)\n- iPadOS: unknown\n\
             - Device: iPad\n- Herdr: {herdr} (protocol 1)\n- Window: 1200 x 1000, wide, zoom 100%",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[gpui::test]
fn herdr1_names_and_terminal_text_stay_out(cx: &mut TestAppContext) {
    no_name_or_terminal_text(cx, false);
}

#[gpui::test]
fn herdr2_names_and_terminal_text_stay_out(cx: &mut TestAppContext) {
    no_name_or_terminal_text(cx, true);
}

#[gpui::test]
fn a_long_text_is_cut_with_a_notice_and_copied_whole(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    let long = "長い文章。".repeat(400);
    insert(&view, cx, &long);
    assert!(cx.debug_bounds("feedback-cut").is_some());
    let shown = drawn(&view, cx);
    assert!(shown.1.contains(CUT_NOTE));
    assert_eq!(opened(&view, cx), shown);
    tap(&view, cx, "feedback-copy");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_else(|| panic!("nothing copied"));
    assert!(copied.starts_with(&format!("{long}\n\n- App: ")));

    assert!(cx.debug_bounds("feedback-full").is_none());
    insert(&view, cx, &"a".repeat(MAX_TEXT_BYTES));
    assert_eq!(typed(&view, cx), long, "a refused paste changed the text");
    assert!(cx.debug_bounds("feedback-full").is_some());
    insert(&view, cx, "b");
    assert!(cx.debug_bounds("feedback-full").is_none());
}

#[gpui::test]
fn the_draft_stays_and_the_terminal_gets_its_keyboard_back(cx: &mut TestAppContext) {
    let (view, cx, wire) = crate::palette::tests::support::connected(cx, false);
    open_page(&view, cx);
    tap(&view, cx, "feedback-field");
    insert(&view, cx, "下書き");
    compose(&view, cx, "みてい");
    let done = bounds(cx, "settings-close").center();
    tap_at(cx, done);
    let focused = cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window));
    assert!(focused, "the terminal has no focus");
    // A commit UIKit delivers late reaches neither the draft nor Herdr.
    with_field(&view, cx, |field, window, cx| {
        assert_eq!(field.marked_text_range(window, cx), None);
        field.replace_text_in_range(None, "late", window, cx);
    });
    open_settings(&view, cx);
    assert_eq!(typed(&view, cx), "下書きみてい");
    // The composition ended as typed: UIKit has none to take up again.
    let marked = with_field(&view, cx, |field, window, cx| {
        field.marked_text_range(window, cx)
    });
    assert_eq!(marked, None);
    assert!(drawn(&view, cx).1.starts_with("下書きみてい\n\n"));
    std::thread::sleep(Duration::from_millis(50));
    let crate::palette::tests::support::Wire::Legacy(wire) = wire else {
        panic!("a Herdr 1 peer")
    };
    let received = format!("{:?}", wire.try_iter().collect::<Vec<_>>());
    assert!(!received.contains("late") && !received.contains("下書き"));
}

#[gpui::test]
fn another_page_takes_the_keyboard_and_about_leads_back(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    insert(&view, cx, "draft");
    let about = bounds(cx, "settings-page-general").center();
    tap_at(cx, about);
    assert_eq!(
        view.read_with(cx, |this, _| this.settings_page),
        Page::General
    );
    assert!(cx.debug_bounds("feedback-field").is_none());
    assert!(cx.update(|window, cx| view.read(cx).settings_focus.is_focused(window)));
    tap(&view, cx, "settings-feedback");
    assert_eq!(typed(&view, cx), "draft");
}

#[gpui::test]
fn the_caret_and_candidates_stay_in_sight_above_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, COMPACT);
    tap(&view, cx, "feedback-field");
    // What the keyboard leaves of the window.
    cx.simulate_resize(size(px(320.), px(430.)));
    cx.run_until_parked();
    insert(&view, cx, &"もう一行の文章です。\n".repeat(12));
    compose(&view, cx, "へんかん");
    cx.run_until_parked();
    let end = typed(&view, cx).encode_utf16().count();
    let (caret, candidates) = with_field(&view, cx, |field, window, cx| {
        let whole = Bounds::default();
        (
            field.bounds_for_range(end..end, whole, window, cx),
            field.bounds_for_range(end - 4..end, whole, window, cx),
        )
    });
    let page = view.read_with(cx, |this, _| {
        this.shell.indicators.settings_content.handle().bounds()
    });
    let (Some(caret), Some(candidates)) = (caret, candidates) else {
        panic!("no caret or candidate bounds");
    };
    assert!(
        page.top() <= caret.top() && caret.bottom() <= page.bottom(),
        "caret {caret:?} outside {page:?}"
    );
    assert_eq!(candidates.right(), caret.left());
    assert!(candidates.left() < candidates.right());
    let field = bounds(cx, "feedback-field");
    assert!(field.contains(&candidates.center()));
}

#[gpui::test]
fn a_tap_and_the_arrows_move_the_caret_by_drawn_rows(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    insert(&view, cx, "abcdef\n日本語\nxyz");
    let caret = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        with_field(view, cx, |field, window, cx| {
            field
                .selected_text_range(false, window, cx)
                .map(|selection| selection.range.end)
        })
    };
    let at = with_field(&view, cx, |field, window, cx| {
        field.bounds_for_range(2..2, Bounds::default(), window, cx)
    })
    .unwrap_or_else(|| panic!("no place for the caret"));
    tap_at(cx, at.center());
    assert_eq!(caret(&view, cx), Some(2));
    cx.simulate_keystrokes("down");
    let second = caret(&view, cx);
    assert!(
        second.is_some_and(|at| (7..=10).contains(&at)),
        "{second:?}"
    );
    cx.simulate_keystrokes("down down");
    assert_eq!(caret(&view, cx), Some(14));
    cx.simulate_keystrokes("up up up");
    assert_eq!(caret(&view, cx), Some(0));
    cx.simulate_keystrokes("right backspace");
    assert_eq!(typed(&view, cx), "bcdef\n日本語\nxyz");
}

/// The narrowest window that holds a terminal, so also the narrowest zoomed one.
#[gpui::test]
fn every_control_of_a_narrow_page_can_be_seen_and_tapped(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, size(px(280.), px(417.)));
    tap(&view, cx, "feedback-field");
    insert(&view, cx, &"a".repeat(300));
    // The frame the field asks for after it scrolled to the caret.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    for id in [
        "feedback-field",
        "feedback-details-include",
        "feedback-details-leave-out",
        "feedback-preview",
        "feedback-open",
        "feedback-copy",
    ] {
        let page = view.read_with(cx, |this, _| {
            this.shell.indicators.settings_content.handle().bounds()
        });
        let at = bounds(cx, id);
        assert!(
            page.left() <= at.left() && at.right() <= page.right(),
            "{id} {at:?} outside {page:?}"
        );
    }
    tap(&view, cx, "feedback-details-leave-out");
    let shown = drawn(&view, cx);
    assert_eq!(shown.1, "a".repeat(300));
    assert_eq!(opened(&view, cx), shown);
}

/// The preview must not hide a part of what it sends.
#[gpui::test]
fn characters_nobody_would_see_do_not_enter_the_field(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    let hidden: String = "zq-host-7f"
        .bytes()
        .filter_map(|byte| char::from_u32(0xe0000 + u32::from(byte)))
        .collect();
    cx.write_to_clipboard(ClipboardItem::new_string(format!(
        "a{hidden}b\u{202e}c\u{2066}d\u{200b}e\u{feff}\u{2028}f\u{1b}\0"
    )));
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(typed(&view, cx), "abcde\nf");
    // Joined emoji and joiners of a script are text.
    let joined = "👩\u{200d}💻 ❤\u{fe0f} می\u{200c}خواهم";
    insert(&view, cx, joined);
    assert_eq!(typed(&view, cx), format!("abcde\nf{joined}"));
}

#[gpui::test]
fn issue_196_the_feedback_field_edits_with_control_chords(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    let field = field(&view, cx);
    crate::input::tests::line_edit::check_keys(&field, cx, "4321");
}

/// A double tap on Open on GitHub opens one page.
#[gpui::test]
fn a_double_tap_opens_the_report_once(cx: &mut TestAppContext) {
    let (view, cx) = app(cx, WIDE);
    tap(&view, cx, "feedback-field");
    insert(&view, cx, "words");
    opened(&view, cx);
    let position = cx
        .debug_bounds("feedback-open")
        .unwrap_or_else(|| panic!("no button"))
        .center();
    cx.update(|_, cx| cx.open_url("https://example.com/between"));
    cx.simulate_event(gpui::MouseDownEvent {
        position,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_event(gpui::MouseUpEvent {
        position,
        click_count: 2,
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/between")
    );
}
