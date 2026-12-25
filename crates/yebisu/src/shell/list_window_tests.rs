//! Issues 212 and 1240: the sidebar builds the rows on screen, not the list.
use super::*;
use crate::{
    app::Smoke,
    live::Live,
    settings::{sidebar_density::SidebarDensity, sidebar_view::SidebarView},
    shell::{
        rename::{RenameAnchor, RenameObject, tests as rename},
        style::metric,
    },
};
use gpui::{
    Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext,
    TouchPhase, VisualTestContext, point, size,
};
use sheprd_client::{
    ClientEvent,
    protocol::{ClientMessage, ClientShellSnapshot},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const HOST: &str = "long-list";

/// A snapshot of `spaces` spaces with a tab each and `agents` agents spread
/// over them, `agent-000` listed first.
fn snapshot(spaces: usize, agents: usize) -> ClientShellSnapshot {
    let mut value: serde_json::Value =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}"));
    let models = ["workspaces", "tabs", "panes", "agents"].map(|key| value[key][0].clone());
    for key in ["workspaces", "tabs", "panes", "agents"] {
        value[key] = serde_json::json!([]);
    }
    let mut push = |key: &str, model: usize, set: &[(&str, serde_json::Value)]| {
        let mut entry = models[model].clone();
        for (name, field) in set {
            entry[*name] = field.clone();
        }
        if let Some(list) = value[key].as_array_mut() {
            list.push(entry);
        }
    };
    for index in 0..spaces {
        let (space, tab) = (format!("w{index}"), format!("w{index}:t"));
        push(
            "workspaces",
            0,
            &[
                ("workspace_id", space.clone().into()),
                ("label", format!("space {index}").into()),
                ("number", (index + 1).into()),
                ("focused", (index == 0).into()),
            ],
        );
        push(
            "tabs",
            1,
            &[
                ("tab_id", tab.into()),
                ("workspace_id", space.into()),
                ("focused", (index == 0).into()),
            ],
        );
    }
    for index in 0..agents {
        let (space, tab) = (
            format!("w{}", index % spaces),
            format!("w{}:t", index % spaces),
        );
        let ids = [
            ("pane_id", serde_json::Value::from(pane(index))),
            ("tab_id", tab.into()),
            ("workspace_id", space.into()),
            ("focused", (index == 0).into()),
        ];
        push("panes", 2, &ids);
        let mut agent = ids.to_vec();
        agent.push(("state_change_seq", (agents - index).into()));
        push("agents", 3, &agent);
    }
    serde_json::from_value(value).unwrap_or_else(|e| panic!("snapshot: {e}"))
}

fn pane(index: usize) -> String {
    format!("p{index:03}")
}

/// A window of `width` by `height` whose sidebar lists one connected host.
fn window(
    cx: &mut TestAppContext,
    (width, height): (f32, f32),
    (spaces, agents): (usize, usize),
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(height)));
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.terminal.open = true;
        this.shell.sidebar.density = SidebarDensity::Dense;
        let mut live = Live::default();
        live.connected = true;
        live.apply(ClientEvent::Snapshot(Arc::new(snapshot(spaces, agents))));
        this.terminal.live = live;
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

fn space_row(index: usize) -> String {
    format!("sidebar-space-{HOST}-w{index}")
}

fn agent_row(index: usize) -> String {
    format!("sidebar-agent-{HOST}-{}", pane(index))
}

fn bounds(cx: &mut VisualTestContext, name: String) -> Option<gpui::Bounds<Pixels>> {
    // `debug_bounds` keeps its name; a test's few hundred may leak.
    cx.debug_bounds(Box::leak(name.into_boxed_str()))
}

/// The agent rows drawn, top to bottom.
fn agents_drawn(cx: &mut VisualTestContext, agents: usize) -> Vec<usize> {
    let mut drawn = (0..agents)
        .filter_map(|index| Some((f32::from(bounds(cx, agent_row(index))?.top()), index)))
        .collect::<Vec<_>>();
    drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
    drawn.into_iter().map(|(_, index)| index).collect()
}

fn over_list(cx: &mut VisualTestContext) -> Point<Pixels> {
    let Some(list) = cx.debug_bounds("shell-sidebar-list") else {
        panic!("the sidebar list");
    };
    list.center()
}

fn scroll(cx: &mut VisualTestContext, down: f32) {
    let position = over_list(cx);
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Touch,
    });
    cx.run_until_parked();
}

fn offset(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (f32, f32) {
    view.read_with(cx, |this, _| {
        let handle = &this.shell.rename.sidebar_scroll;
        (
            -f32::from(handle.offset().y),
            f32::from(handle.max_offset().y),
        )
    })
}

/// The rows built and the frames drawn while `act` runs.
fn built(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut VisualTestContext),
) -> (usize, usize) {
    let frames =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.find_handoff.frames);
    let (rows, before) = (BUILT.get(), frames(cx));
    act(cx);
    let frames = usize::try_from(frames(cx) - before).unwrap_or(usize::MAX);
    (BUILT.get() - rows, frames)
}

#[gpui::test]
fn issue_212_the_sidebar_builds_only_the_rows_in_sight(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, (1366., 1024.), (1, 1));
    let (client, receipts) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "the peer has no surface");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        let mut long = snapshot(25, 42);
        long.revision += 100;
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.apply(ClientEvent::Snapshot(Arc::new(long)));
        }
        this.poll_terminal(cx);
    });
    cx.run_until_parked();
    let drawn = (0..25)
        .filter(|index| bounds(cx, space_row(*index)).is_some())
        .count()
        + agents_drawn(cx, 42).len();
    assert!((1..=40).contains(&drawn), "{drawn} rows of 67");
    assert!(bounds(cx, space_row(0)).is_some());
    let end = offset(&view, cx).1;
    let list = over_list(cx);
    let content = view.read_with(cx, |this, _| {
        f32::from(this.shell.rename.sidebar_scroll.bounds().size.height) + end
    });
    // Rows out of sight count as tall as the ones drawn.
    let tall = |cx: &mut VisualTestContext, name: String| {
        bounds(cx, name).map_or(0., |row| f32::from(row.size.height))
    };
    let host = tall(cx, format!("sidebar-host-{HOST}"));
    let space = tall(cx, space_row(0));
    assert!(host > 0. && space > 0., "{host} {space}");
    let headings = 2. * metric::HEADING_ROW + metric::HEADING_GAP;
    assert_eq!(content, headings + host + 25. * space + 42. * 44.);
    scroll(cx, 10_000.);
    assert_eq!(offset(&view, cx), (end, end), "the end is reached");
    let shown = agents_drawn(cx, 42);
    let Some(last) = shown.last().copied() else {
        panic!("no agent at the end of the list");
    };
    assert!(bounds(cx, space_row(0)).is_none(), "the first row is gone");
    let Some(row) = bounds(cx, agent_row(last)) else {
        panic!("the last agent's row");
    };
    assert!(row.bottom() > list.y && row.size.height == px(44.));
    // It is the last of all of them, and a tap opens its pane.
    let listed = view.update(cx, |this, _| {
        let rows = this.sidebar_rows("").agents;
        rows.last().map(|line| line.row.identity.pane.clone())
    });
    assert_eq!(listed, Some(pane(last)));
    cx.simulate_click(row.center(), Modifiers::none());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = receipts
            .recv_timeout(left)
            .unwrap_or_else(|e| panic!("no request for {}: {e}", pane(last)));
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            assert!(request.contains(&pane(last)), "{request}");
            break;
        }
    }
}

#[gpui::test]
fn issue_1240_a_scroll_builds_no_more_rows_in_a_longer_list(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, (1099., 865.), (200, 40));
    let visible = view.read_with(cx, |this, _| {
        let list = this.shell.rename.sidebar_scroll.bounds();
        (f32::from(list.size.height) / 44.).ceil() as usize + 1
    });
    let mut last = 0.;
    for step in 0..50 {
        let (rows, frames) = built(&view, cx, |cx| scroll(cx, 40.));
        assert!(frames > 0, "step {step} draws");
        assert!(rows > 0, "the list is windowed");
        assert!(rows <= frames * (visible + 8), "{rows} in {frames} frames");
        let (at, _) = offset(&view, cx);
        assert!(at > last, "step {step} moves the list");
        last = at;
        // No hole: what is under the middle of the list is a row.
        let middle = over_list(cx).y;
        assert!(
            (0..200).any(|index| {
                bounds(cx, space_row(index))
                    .is_some_and(|row| row.top() <= middle && middle < row.bottom())
            }),
            "nothing drawn in the middle at step {step}"
        );
    }
    scroll(cx, 100_000.);
    let (at, end) = offset(&view, cx);
    assert_eq!(at, end);
    assert!(!agents_drawn(cx, 40).is_empty(), "the agents at the end");
    // The host's spaces are folded away under a scrolled list: it shows its
    // new end in the very next frame, not an empty column.
    view.update(cx, |this, cx| {
        this.shell.sidebar.toggle_host(HOST);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        agents_drawn(cx, 40).len() > 10,
        "rows after the list shrank"
    );
}

/// The Inbox has the same agents under its own headings, and as many.
#[gpui::test]
fn issue_1240_the_inbox_builds_only_the_rows_in_sight_too(cx: &mut TestAppContext) {
    const AGENTS: usize = 200;
    // One to a tab: a tab of several could stand for them.
    let (view, cx) = window(cx, (1099., 865.), (AGENTS, AGENTS));
    view.update(cx, |this, cx| {
        this.note_inbox_update();
        this.poll_inbox(cx);
        this.show_sidebar_view(SidebarView::Inbox, cx);
    });
    cx.run_until_parked();
    let mut seen = std::collections::BTreeSet::new();
    for step in 0..200 {
        let drawn = agents_drawn(cx, AGENTS);
        assert!((1..=40).contains(&drawn.len()), "{} rows", drawn.len());
        seen.extend(drawn);
        let (at, end) = offset(&view, cx);
        if at == end {
            break;
        }
        scroll(cx, 600.);
        assert!(offset(&view, cx).0 > at, "step {step} moves the list");
    }
    assert_eq!(seen.len(), AGENTS, "every agent came by");
}

/// A group whose row is out of sight still counts its spaces: none of the
/// others is set in for it.
#[gpui::test]
fn issue_1240_a_group_out_of_sight_sets_no_other_space_in(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, (1099., 865.), (200, 1));
    let _field = rename::install_fake(&view, cx);
    let row = |cx: &mut VisualTestContext, name: String| {
        bounds(cx, name.clone()).unwrap_or_else(|| panic!("{name}"))
    };
    let at = row(cx, space_row(0)).center();
    cx.simulate_event(gpui::LongPressEvent {
        phase: TouchPhase::Started,
        start_position: at,
        position: at,
    });
    cx.run_until_parked();
    let item = row(cx, "sidebar-long-press-group".into()).center();
    cx.simulate_click(item, Modifiers::none());
    view.update(cx, |this, _| this.shell.rename.session = None);
    rename::draw(&view, cx);
    let plain = row(cx, space_row(1)).left();
    assert!(row(cx, space_row(0)).left() > plain, "a member is set in");
    scroll(cx, 5_000.);
    assert!(bounds(cx, format!("sidebar-group-{HOST}-New group")).is_none());
    let lefts: Vec<_> = (1..200)
        .filter_map(|index| Some(bounds(cx, space_row(index))?.left()))
        .collect();
    assert!(lefts.len() > 10 && lefts.iter().all(|left| *left == plain));
}

/// The window grows (Stage Manager, a rotation): the first frame at the new
/// size has rows down to its bottom edge.
#[gpui::test]
fn issue_1240_a_grown_window_shows_rows_down_to_its_edge(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, (1099., 500.), (200, 40));
    cx.simulate_resize(size(px(1099.), px(1300.)));
    cx.run_until_parked();
    let bottom = view.read_with(cx, |this, _| {
        this.shell.rename.sidebar_scroll.bounds().bottom()
    });
    let lowest = (0..200)
        .filter_map(|index| Some(bounds(cx, space_row(index))?.bottom()))
        .fold(px(0.), Pixels::max);
    assert!(
        lowest >= bottom,
        "rows end at {lowest}, the list at {bottom}"
    );
}

/// A rename started elsewhere (the palette) of a row far out of sight: the
/// row is built, so its field has a place and the rename is not refused.
#[gpui::test]
fn issue_1240_a_row_out_of_sight_can_be_renamed(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, (1099., 865.), (200, 40));
    let _field = rename::install_fake(&view, cx);
    view.update(cx, |this, _| {
        this.terminal.live.methods = vec!["workspace.rename".into(), "pane.rename".into()];
    });
    let space = RenameObject::Space("w150".into());
    let agent = RenameObject::Pane(pane(30));
    for (object, anchor, row) in [
        (space, RenameAnchor::SpaceRow, space_row(150)),
        (agent, RenameAnchor::AgentRow, agent_row(30)),
    ] {
        assert!(bounds(cx, row.clone()).is_none(), "{row} is out of sight");
        rename::begin(&view, cx, object, anchor);
        assert_eq!(
            rename::phase(&view, cx),
            Some(rename::Phase::Presenting),
            "{row} has no place for its field"
        );
        assert!(bounds(cx, row).is_some());
        view.update(cx, |this, _| this.shell.rename.session = None);
        rename::draw(&view, cx);
    }
}

#[test]
fn a_kept_row_is_built_out_of_sight() {
    let view = ListView {
        scrolled: 5000.,
        height: 400.,
    };
    let mut list = ListWindow::new(view, 100. * 100.);
    let mut indexes = Vec::new();
    for index in 0..100 {
        list.row(100., index == 3, || {
            indexes.push(index);
            div().into_any_element()
        });
    }
    assert_eq!(indexes[0], 3, "the field of a rename stays: {indexes:?}");
    assert_eq!(indexes[1..], [48, 49, 50, 51, 52, 53, 54, 55]);
    // The kept row, eight in sight, and the space before, between and after.
    assert_eq!(list.finish().len(), 9 + 3);
}
