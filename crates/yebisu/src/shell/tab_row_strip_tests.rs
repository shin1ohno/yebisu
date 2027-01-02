//! The tab strip in a real window: the focused tab stays on screen (#802)
//! and a tab with a short name is still wide enough to tap (#377).
use super::*;
use crate::{
    core::{Session, herdr_doc_sync},
    core_mock::Host,
    shell::single_pane::Mailbox,
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, size};
use serde_json::json;
use std::time::{Duration, Instant};

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn redraw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

/// A Herdr 1 window whose focused space has 31 tabs, the first one focused.
fn many_tabs(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, _) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host("tab-strip-focus");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    wait(&view, cx, "tabs", |this| !this.row_tabs().is_empty());
    change_tabs(&view, cx, |tabs| {
        let first = tabs[0].clone();
        tabs.truncate(1);
        tabs.extend((1..31).map(|n| {
            let mut tab = first.clone();
            tab.tab_id = format!("extra-{n}");
            tab.focused = false;
            tab
        }));
    });
    (view, cx)
}

/// Changes the tabs of the focused space, as a new snapshot does, and draws.
fn change_tabs(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Vec<ClientShellTab>),
) {
    view.update(cx, |this, _| {
        let Some(snapshot) = this.terminal.live.snapshot.as_mut() else {
            panic!("snapshot");
        };
        let snapshot = std::sync::Arc::make_mut(snapshot);
        let space = snapshot.focused_workspace_id.clone();
        snapshot
            .tabs
            .retain(|tab| Some(&tab.workspace_id) == space.as_ref());
        change(&mut snapshot.tabs);
    });
    redraw(view, cx);
}

fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext, index: usize) {
    change_tabs(view, cx, |tabs| {
        for (n, tab) in tabs.iter_mut().enumerate() {
            tab.focused = n == index;
        }
    });
}

/// `name` is drawn whole between the strip's left edge and New tab.
fn assert_visible(cx: &mut VisualTestContext, name: &'static str) {
    let tab = bounds(cx, name);
    let (strip, new_tab) = (bounds(cx, "shell-tab-strip"), bounds(cx, "shell-new-tab"));
    assert!(
        tab.left() >= strip.left() - px(0.5) && tab.right() <= new_tab.left() + px(0.5),
        "{name} {tab:?} is outside {:?}..{:?}",
        strip.left(),
        new_tab.left()
    );
}

#[gpui::test]
fn issue_802_the_focused_tab_scrolls_into_view(cx: &mut TestAppContext) {
    let (view, cx) = many_tabs(cx);
    assert!(bounds(cx, "shell-tab-30").left() > bounds(cx, "shell-new-tab").right());
    focus(&view, cx, 30);
    assert_visible(cx, "shell-tab-30");
    // Another tab in front of the focused one moves it out again.
    change_tabs(&view, cx, |tabs| {
        let mut tab = tabs[0].clone();
        tab.tab_id = "opened-elsewhere".into();
        tabs.insert(0, tab);
    });
    assert_visible(cx, "shell-tab-31");
    // So does a narrower window.
    cx.simulate_resize(size(px(900.), px(1000.)));
    redraw(&view, cx);
    assert_visible(cx, "shell-tab-31");
    focus(&view, cx, 0);
    assert_eq!(
        bounds(cx, "shell-tab-0").left(),
        bounds(cx, "shell-tab-strip").left()
    );
}

#[gpui::test]
fn issue_802_a_swiped_strip_stays_where_the_finger_left_it(cx: &mut TestAppContext) {
    let (view, cx) = many_tabs(cx);
    let start = bounds(cx, "shell-tab-0");
    cx.simulate_event(gpui::ScrollEvent {
        position: start.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(-300.), px(0.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Started,
        source: gpui::ScrollSource::Touch,
    });
    redraw(&view, cx);
    let swiped = bounds(cx, "shell-tab-0").left();
    assert!(swiped < start.left(), "the swipe moved the strip");
    // The focus did not change: later frames and snapshots keep the place.
    redraw(&view, cx);
    focus(&view, cx, 0);
    assert_eq!(bounds(cx, "shell-tab-0").left(), swiped);
}

/// A Herdr 2 window that draws one document space of `count` unnamed tabs.
fn unnamed_tabs(cx: &mut TestAppContext, count: usize) -> &mut VisualTestContext {
    let host = Host::default();
    let live = (1..=count).map(|n| format!("t{n}")).collect::<Vec<_>>();
    host.set_live(&live.iter().map(String::as_str).collect::<Vec<_>>());
    let tabs = live
        .iter()
        .map(|terminal| {
            let id = format!("tb-{terminal}");
            json!({"id": id, "name": "", "root": {"id": id, "type": "row", "children": [
                {"id": format!("p-{terminal}"), "type": "block",
                 "content": {"terminal": terminal}}]}})
        })
        .collect::<Vec<_>>();
    host.doc()
        .set_silent(json!({"spaces": [{"id": "sp-short", "name": "Short", "tabs": tabs}]}));
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("short-tabs");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        this.terminal.core = Some(
            Session::start_doc(
                "short-tabs".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    wait(&view, cx, "the document's tabs", |this| {
        this.row_tabs().len() == count && this.row_tabs()[0].1 == "1"
    });
    redraw(&view, cx);
    cx
}

/// What a finger needs for the tab, and the tab's × beside it.
const TAPPABLE: Pixels = px(metric::TOUCH + CLOSE_WIDTH);

#[gpui::test]
fn issue_377_a_tab_named_1_is_wide_enough_to_tap(cx: &mut TestAppContext) {
    let cx = unnamed_tabs(cx, 1);
    let tab = bounds(cx, "shell-tab-0");
    assert_eq!(TAPPABLE, px(76.));
    assert!(tab.size.width >= TAPPABLE, "{tab:?}");
    assert_eq!(bounds(cx, "shell-new-tab").left(), tab.right());
}

#[gpui::test]
fn issue_377_many_short_tabs_scroll_instead_of_shrinking(cx: &mut TestAppContext) {
    let cx = unnamed_tabs(cx, 30);
    for name in ["shell-tab-0", "shell-tab-8", "shell-tab-29"] {
        let tab = bounds(cx, name);
        assert!(tab.size.width >= TAPPABLE, "{name} {tab:?}");
    }
    assert!(bounds(cx, "shell-tab-29").right() > bounds(cx, "shell-tab-strip").right());
}

#[test]
fn issue_377_the_hit_test_uses_the_drawn_minimum() {
    // Two one-letter tabs, 52 pt by their text, are drawn 76 pt wide each.
    let widths = [52., 52.];
    for (x, hit) in [
        (43., TabHit::Select(0)),
        (45., TabHit::Close(0)),
        (77., TabHit::Select(1)),
        (151., TabHit::Close(1)),
        (153., TabHit::NewTab),
    ] {
        assert_eq!(tab_hit(x, &widths, 600., 0.), Some(hit), "{x}");
    }
}
