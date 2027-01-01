//! Quote and the draft that is there already (herdr-app #1110, #691): its
//! text, its limit, a message on its way and an input method at work.
use super::quote::{assert_draft, draft, drag, offered, showing, tap};
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{clipboard, pump, range, ready, received},
};
use gpui::{Entity, EntityInputHandler, TestAppContext, VisualTestContext};
use std::time::Duration;
use yebisu_parity::compose::{DraftKey, MAX_DRAFTS, MAX_TEXT_BYTES, Msg};

/// Closes the sheet as a tap beside it does, waits until a second tap is a new
/// one, and lets the terminal go on.
fn close(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_compose(window, cx)));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    ready(view, cx);
    pump(view, cx, |this| this.handoff.stamp.is_some());
    ready(view, cx);
}

/// Opens the sheet and gives its field `msg`.
fn compose(view: &Entity<Smoke>, cx: &mut VisualTestContext, msg: Msg) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
    cx.run_until_parked();
    let field = view
        .read_with(cx, |this, _| this.compose_field())
        .unwrap_or_else(|| panic!("the sheet did not open"));
    cx.update(|window, cx| field.update(cx, |field, cx| field.update(msg, window, cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn issue_691_a_quote_follows_the_draft_and_a_second_quote_the_first(cx: &mut TestAppContext) {
    let rows = [(5, "100 records"), (6, "done")];
    let (view, cx, wire) = showing(cx, "quote-twice", &rows);
    compose(&view, cx, Msg::Paste("Look at this:".into()));
    close(&view, cx);
    drag(&view, cx, (0, 5), (10, 5));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "Look at this:\n\n> 100 records\n\n");
    close(&view, cx);
    drag(&view, cx, (0, 6), (3, 6));
    tap(cx, "edit-bar-quote");
    let twice = "Look at this:\n\n> 100 records\n\n> done\n\n";
    assert_draft(&view, cx, twice);
    cx.simulate_input("ok");
    close(&view, cx);
    drag(&view, cx, (0, 6), (3, 6));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, &format!("{twice}ok\n\n> done\n\n"));
    assert_eq!(received(&view, cx, &wire), []);
}

/// As after Copy the selection stays; a sheet gives it back as the highlight
/// that does not pause typing.
#[gpui::test]
fn issue_1110_the_selection_comes_back_after_the_sheet(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-keeps", &[(5, "done")]);
    drag(&view, cx, (0, 5), (3, 5));
    let selected = range(&view, cx);
    assert!(selected.is_some());
    tap(cx, "edit-bar-quote");
    close(&view, cx);
    assert_eq!(range(&view, cx), selected);
    assert!(!view.read_with(cx, |this, _| this.is_selecting()));
}

#[gpui::test]
fn issue_1110_a_quote_over_the_limit_leaves_the_draft_and_says_why(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-limit", &[(5, "done")]);
    // Room for the quote alone, but not for the line ends around it.
    let full = "a line of the draft\n".repeat(MAX_TEXT_BYTES / 20 - 1);
    let full = format!("{full}{}", "x".repeat(MAX_TEXT_BYTES - full.len() - 6));
    compose(&view, cx, Msg::Paste(full.clone()));
    close(&view, cx);
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    assert!(draft(&view, cx).0 == full, "the draft changed");
    assert!(cx.debug_bounds("compose-notice").is_some(), "no reason");
    let reason = view.read_with(cx, |this, cx| {
        let field = this.compose_field()?;
        let reason = field.read(cx).composer().view().notice?.to_string();
        Some(reason)
    });
    assert!(reason.is_some_and(|text| text.contains("text") && text.len() < 80));
}

#[gpui::test]
fn issue_1110_blank_rows_are_no_quote(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-blank", &[(5, "done")]);
    drag(&view, cx, (0, 7), (6, 8));
    assert!(offered(&view, cx));
    tap(cx, "edit-bar-quote");
    view.read_with(cx, |this, _| {
        assert!(!this.compose_open());
        assert_eq!(this.terminal.live.status, "Nothing to quote");
        assert!(this.handoff.selection.is_some());
    });
}

/// Compose does not open for a pane whose message is on its way, so its draft
/// takes no quote either.
#[gpui::test]
fn issue_1110_no_quote_goes_into_a_message_on_its_way(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-sending", &[(5, "done")]);
    compose(&view, cx, Msg::Paste("on its way".into()));
    let field = view
        .read_with(cx, |this, _| this.compose_field())
        .unwrap_or_else(|| panic!("closed"));
    cx.update(|window, cx| field.update(cx, |field, cx| field.send(window, cx)));
    let sending = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.compose.desk.sending().is_some())
    };
    assert!(sending(cx), "the fixture: a message on its way");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.refresh_terminal_input();
            this.select_shown(cx);
            assert!(this.handoff.selection.is_some());
            assert!(this.shell.compose.desk.sending().is_some());
            this.quote_selection(window, cx);
            assert!(!this.compose_open());
            let drafts = this.shell.compose.desk.drafts();
            let texts: Vec<_> = drafts.iter().map(|(_, draft)| draft.text.clone()).collect();
            assert_eq!(texts, ["on its way"]);
        })
    });
}

#[gpui::test]
fn issue_691_text_that_an_input_method_composes_stays_where_it_is(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "quote-ime", &[(5, "done")]);
    // In the draft: the sheet closed over it, and it is part of the draft.
    compose(
        &view,
        cx,
        Msg::Mark {
            range: None,
            text: "にほん".into(),
            selected: None,
        },
    );
    close(&view, cx);
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "にほん\n\n> done\n\n");
    close(&view, cx);

    // In the terminal: the selection ended it, and the draft gets none of it.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.input.fresh_gesture();
            this.refresh_terminal_input();
            this.replace_and_mark_text_in_range(None, "かな", None, window, cx);
        })
    });
    let marked = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.terminal.input.composition.text.clone())
    };
    assert_eq!(marked(cx), "かな", "the fixture: a composition");
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "にほん\n\n> done\n\n> done\n\n");
    assert_eq!(marked(cx), "");
    assert_eq!(received(&view, cx, &wire), []);
    assert_eq!(clipboard(cx).as_deref(), Some("old"));
}

/// The caret after a long draft and its quote is in the visible part.
#[gpui::test]
fn issue_1110_the_end_of_a_long_draft_is_in_view_after_a_quote(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-long", &[(5, "done")]);
    compose(&view, cx, Msg::Paste("a line\n".repeat(60)));
    close(&view, cx);
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let scrolled = view.read_with(cx, |this, cx| {
        this.compose_field().map(|field| field.read(cx).scrolled())
    });
    // 62 lines of 22 pt, of which at most twelve are seen.
    assert!(
        scrolled.is_some_and(|y| y <= gpui::px(-50. * 22.)),
        "{scrolled:?}"
    );
}

/// Compose has no place for another draft and asks about the old ones. Once
/// they are deleted, the quote that the sheet was opened for is in it; after
/// Cancel it is forgotten.
#[gpui::test]
fn a_quote_waits_for_the_question_about_old_drafts(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "quote-full", &[(5, "100 records")]);
    let fill = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            for n in 0..MAX_DRAFTS {
                let key = DraftKey {
                    host: "1:quote-full".into(),
                    target: format!("pane:w9:p{n}"),
                };
                let desk = &mut this.shell.compose.desk;
                let sheet = desk.open(&key, true);
                let mut sheet = sheet.unwrap_or_else(|error| panic!("{error}"));
                sheet.update(Msg::Paste("old".into()));
                assert_eq!(desk.keep(&sheet), Ok(()));
            }
        });
    };
    fill(&view, cx);
    drag(&view, cx, (0, 5), (10, 5));
    tap(cx, "edit-bar-quote");
    tap(cx, "close-ask-cancel");
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
    cx.run_until_parked();
    tap(cx, "close-ask-confirm");
    assert_draft(&view, cx, "");
    close(&view, cx);

    fill(&view, cx);
    drag(&view, cx, (0, 5), (10, 5));
    tap(cx, "edit-bar-quote");
    tap(cx, "close-ask-confirm");
    assert_draft(&view, cx, "> 100 records\n\n");
    assert_eq!(received(&view, cx, &wire), []);
}
